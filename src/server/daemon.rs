use std::path::PathBuf;
use std::sync::Arc;

use rust_i18n::t;
use tracing::error;

use crate::config::loader;
use crate::error::{ObsctlError, Result};
use crate::ipc::{
    socket_path,
    unix_server::{AcceptLoopEnd, IpcServer},
};
use crate::runtime::shutdown;
use crate::server::{
    log_relay::{ServerLog, targets},
    options::ServerOptions,
    wiring::{DaemonInputs, DaemonServices},
};

/// Start the daemon and block until shutdown.
///
/// Returns the process exit code. `0` means the daemon was asked to stop.
/// A startup failure returns [`ObsctlError::exit_code`] for that failure
/// (config errors are `2`; see the README Exit Codes table).
pub async fn run(options: ServerOptions) -> i32 {
    // Load config. A missing directory is a startup failure: the old
    // `/tmp/obsctl_config.yml` fallback was a shared path the daemon later
    // rewrote.
    let config_path = match resolve_daemon_config_path(
        options.config_path.clone(),
        crate::platform::paths::config_path(),
    ) {
        Ok(path) => path,
        Err(error) => {
            let message = t!("server.config.no_directory");
            return startup_failure(message, error);
        }
    };

    let rt = match loader::load_runtime(&config_path) {
        Ok(rt) => rt,
        // The loader's error already says which class of failure this is. It
        // is passed through, not re-wrapped as ConfigInvalid, so an unreadable
        // file exits as an I/O failure (1) rather than a config error (2).
        Err(e) => return startup_failure(format!("Failed to load config: {e}"), e),
    };
    let (config, socket_path) = (rt.config, rt.socket_path);

    // Held until after `shut_down`, which unlinks the socket. Dropping it
    // earlier lets a second daemon bind during the shutdown window.
    let instance_lock = match socket_path::prepare(&socket_path).await {
        Ok(lock) => lock,
        Err(error) => {
            let message = error.to_string();
            return startup_failure(&message, ObsctlError::IpcConnectionFailed(message.clone()));
        }
    };

    let DaemonServices {
        hub,
        registry,
        shutdown_tx,
        shutdown_rx,
        lanes,
        supervisor,
        ..
    } = DaemonServices::build(DaemonInputs {
        config,
        config_path: Some(config_path),
        socket_path: socket_path.clone(),
        seed: None,
    })
    .await;

    // Bind IPC server
    let ipc_server = match IpcServer::bind_with_registry(&socket_path, Arc::clone(&hub), registry) {
        Ok(s) => s,
        Err(e) => {
            return startup_failure(
                format!(
                    "Failed to bind IPC socket at {}: {e}",
                    socket_path.display()
                ),
                ObsctlError::IpcConnectionFailed(e.to_string()),
            );
        }
    };
    let log = ServerLog::new(Arc::clone(&hub), targets::DAEMON);
    log.info(format!("IPC server listening at {}", socket_path.display()));

    // Install OS signal handlers
    shutdown::install_signal_handler(shutdown_tx.clone());

    // Spawn tasks
    let supervisor_handle = tokio::spawn(supervisor.run());

    // Run accept loop until shutdown
    let AcceptLoopEnd {
        result: accept_result,
        mut sessions,
    } = ipc_server.run(Arc::clone(&lanes), shutdown_rx).await;
    log.info("IPC accept loop stopped");
    if accept_result.is_err() {
        // Nobody asked for this stop, so nothing has told the sessions and the
        // supervisor; without this they would sit out the whole grace period.
        let _ = shutdown_tx.send(true);
    }

    // Nothing opens a lane once the accept loop has stopped, so from here the
    // set of lanes to wait for is fixed. Sessions close on the shutdown signal,
    // and each one that goes drops the sender its lane is waiting on, so they
    // are joined first. The wait is spawned only because the tidy-up below
    // puts one deadline on both it and the supervisor.
    let lanes_handle = tokio::spawn(async move {
        while sessions.join_next().await.is_some() {}
        lanes.drain().await;
    });

    // Whether every step of the shutdown managed to finish does not change
    // the exit code: an incomplete tidy-up is something to read about in the
    // log, not a failed exit that would have systemd restart the service.
    let _completed = shut_down(&log, &instance_lock, lanes_handle, supervisor_handle).await;
    // An accept loop that failed, though, means the daemon stopped serving
    // without being asked to: exit non-zero so `Restart=on-failure` fires.
    match accept_result {
        Ok(()) => 0,
        Err(error) => {
            error!("IPC server stopped accepting connections: {error}");
            ObsctlError::IpcConnectionFailed(error.to_string()).exit_code()
        }
    }
}

/// Report a failure that stops the daemon before it has started, and give back
/// the process exit code for it.
///
/// `message` is what the operator reads. `classification` says which kind of
/// local failure this is, and nothing else: splitting the two is what lets the
/// exit code come from `ObsctlError::exit_code` — the table `CLAUDE.md` calls
/// normative for local failures, and the one the README's Exit Codes table
/// documents — rather than from bare numbers written out here by hand, where
/// nothing would tie them to that table or notice them drifting away from it.
fn startup_failure(message: impl AsRef<str>, classification: ObsctlError) -> i32 {
    error!("{}", message.as_ref());
    classification.exit_code()
}

/// How long the daemon's background tasks get to finish once the accept loop
/// has stopped.
///
/// It is one budget shared by both tasks rather than five seconds each, so how
/// long a shutdown can take does not grow with the number of tasks.
///
/// Five seconds is less than `reconnect.max_delay_ms`, which defaults to ten:
/// a supervisor parked in its longest backoff sleep can be waiting longer than
/// this. It normally wakes anyway, because that sleep races the shutdown
/// signal, but the two numbers are not arranged so that it must — which is why
/// running out of this budget is reported rather than passed over in silence.
const TASK_SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Stop the daemon's background work and remove the socket file, reporting
/// whether every step actually finished.
///
/// The answer matters because the last thing the daemon says about itself is
/// built from it. The old code awaited nothing, discarded the timeout result,
/// and then announced "shutdown complete" unconditionally — so a command still
/// waiting on OBS and a supervisor that never stopped both produced exactly the
/// same closing line as a clean stop.
async fn shut_down(
    log: &ServerLog,
    instance_lock: &socket_path::InstanceLock,
    lanes_handle: tokio::task::JoinHandle<()>,
    supervisor_handle: tokio::task::JoinHandle<()>,
) -> bool {
    let deadline = tokio::time::Instant::now() + TASK_SHUTDOWN_GRACE;

    // The command lanes are drained first, and awaited rather than abandoned.
    // A lane's receiver closes by itself once its connection has gone and
    // dropped the sender, so waiting here is not waiting to be told to stop —
    // it is giving the commands already in flight time to finish their OBS
    // requests and answer. Dropping the handle instead cut them off
    // mid-request, and the client that sent one got "command handler dropped"
    // instead of a result.
    let lanes_stopped = join_by(
        log,
        deadline,
        "IPC sessions and command lanes",
        lanes_handle,
    )
    .await;
    let supervisor_stopped = join_by(log, deadline, "OBS supervisor", supervisor_handle).await;

    let socket_removed = match socket_path::cleanup(instance_lock) {
        Ok(()) => true,
        Err(err) => {
            log.warn(format!(
                "Failed to remove IPC socket file {}: {err}",
                instance_lock.socket_path().display()
            ));
            false
        }
    };

    let completed = lanes_stopped && supervisor_stopped && socket_removed;
    if completed {
        log.info("obsctl server shutdown complete");
    } else {
        log.warn("obsctl server shutdown finished with steps incomplete");
    }
    completed
}

/// Wait for one background task to finish before `deadline`, reporting whether
/// it did and naming it if it did not.
///
/// The name is the point: "a task did not stop in time" is not something the
/// next person to read the log can act on, and the two tasks fail for entirely
/// different reasons.
async fn join_by(
    log: &ServerLog,
    deadline: tokio::time::Instant,
    task: &str,
    handle: tokio::task::JoinHandle<()>,
) -> bool {
    match tokio::time::timeout_at(deadline, handle).await {
        Ok(Ok(())) => true,
        Ok(Err(err)) => {
            log.warn(format!("The {task} task ended abnormally: {err}"));
            false
        }
        Err(_) => {
            log.warn(format!(
                "The {task} did not stop within {TASK_SHUTDOWN_GRACE:?}"
            ));
            false
        }
    }
}

/// The config file the daemon will load.
///
/// `discovered` is the platform path (`OBSCTL_CONFIG`, then the user config
/// directory). When both are absent there is no safe place to write, so this
/// fails instead of inventing `/tmp/obsctl_config.yml`.
fn resolve_daemon_config_path(
    explicit: Option<PathBuf>,
    discovered: Option<PathBuf>,
) -> Result<PathBuf> {
    explicit
        .or(discovered)
        .ok_or_else(|| ObsctlError::ConfigInvalid(t!("server.config.no_directory").to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_shared_tmp_when_no_config_directory_resolves() {
        let error = resolve_daemon_config_path(None, None).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        let message = error.to_string();
        assert!(
            message.contains(&rust_i18n::t!("server.config.no_directory").to_string()),
            "{message}"
        );
        assert!(!message.contains("/tmp"), "{message}");
    }
}
