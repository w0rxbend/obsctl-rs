use std::path::{Path, PathBuf};
use std::sync::Arc;

use tracing::error;

use crate::config::loader;
use crate::domain::errors::ObsctlError;
use crate::ipc::{
    socket_path,
    unix_server::{AcceptLoopEnd, IpcServer},
};
use crate::runtime::shutdown;
use crate::server::{
    log_relay::ServerLog,
    options::ServerOptions,
    wiring::{DaemonInputs, DaemonServices},
};

/// Start the daemon and block until shutdown.
/// Returns the process exit code (0 = success, 1 = startup failure).
pub async fn run(options: ServerOptions) -> i32 {
    // Load config
    let config_path = options
        .config_path
        .clone()
        .or_else(crate::platform::paths::config_path)
        .unwrap_or_else(fallback_config_path);

    let rt = match loader::load_runtime(&config_path) {
        Ok(rt) => rt,
        // The loader's error already says which class of failure this is; it
        // used to be re-wrapped as ConfigInvalid, so an unreadable file exited
        // as a config error (2) instead of an I/O failure (1).
        Err(e) => return startup_failure(format!("Failed to load config: {e}"), e),
    };
    let (config, socket_path) = (rt.config, rt.socket_path);

    if let Err(error) = socket_path::prepare(&socket_path).await {
        let message = error.to_string();
        return startup_failure(&message, ObsctlError::IpcConnectionFailed(message.clone()));
    }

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
    let log = ServerLog::new(Arc::clone(&hub), "obsctl_rs::server::daemon");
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
    let _completed = shut_down(&log, &socket_path, lanes_handle, supervisor_handle).await;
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
/// documents — rather than from the bare `2` and `3` that used to be written
/// out here by hand, where nothing tied them to that table or would have
/// noticed them drifting away from it.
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
    socket_path: &Path,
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

    let socket_removed = match socket_path::cleanup(socket_path) {
        Ok(()) => true,
        Err(err) => {
            log.warn(format!(
                "Failed to remove IPC socket file {}: {err}",
                socket_path.display()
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

fn fallback_config_path() -> PathBuf {
    crate::platform::paths::default_config_path()
        .unwrap_or_else(|| PathBuf::from("/tmp/obsctl_config.yml"))
}
