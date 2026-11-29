use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::{Mutex, mpsc, watch};
use tracing::{info, warn};

use crate::config::model::{Config, ReconnectConfig};
use crate::domain::errors::ObsctlError;
use crate::domain::result::Result;
use crate::ipc::{broadcast::BroadcastHub, protocol::LogLevel};
use crate::obs::{
    client::{ObsClient, ObsSession},
    connection::{ObsConnectionParams, connect},
    events::ObsEvent,
};
use crate::server::connection_scope::ConnectionScope;
use crate::server::log_relay::ServerLog;
use crate::server::snapshot_refresh::{SnapshotRefresher, spawn_event_pump, spawn_refresh_worker};
use crate::server::state::{ObsVersions, StateStore};
use crate::server::stats_poller::spawn_stats_poller;
use crate::server::supervisor::connection_params::connection_params;
use crate::server::supervisor::reconnect_policy::ReconnectPolicy;

pub struct ObsSupervisor {
    config: Arc<Mutex<Config>>,
    state: StateStore,
    obs_handle: Arc<Mutex<Option<ObsClient>>>,
    reconnecting: Arc<AtomicBool>,
    reconnect_rx: mpsc::Receiver<()>,
    shutdown: watch::Receiver<bool>,
    hub: Arc<BroadcastHub>,
    log: ServerLog,
}

/// Everything the supervisor needs to be handed at startup.
///
/// A struct rather than seven positional parameters, matching
/// `CommandExecutorConfig` next to it in the daemon's wiring: the daemon
/// constructs both one after the other, and reading two adjacent call sites
/// written in two different styles is harder than it needs to be. It also
/// means each value is named where it is passed.
pub struct ObsSupervisorConfig {
    pub config: Arc<Mutex<Config>>,
    pub state: StateStore,
    pub obs_handle: Arc<Mutex<Option<ObsClient>>>,
    pub reconnecting: Arc<AtomicBool>,
    pub reconnect_rx: mpsc::Receiver<()>,
    pub shutdown: watch::Receiver<bool>,
    pub hub: Arc<BroadcastHub>,
}

impl ObsSupervisor {
    pub fn new(cfg: ObsSupervisorConfig) -> Self {
        Self {
            config: cfg.config,
            state: cfg.state,
            obs_handle: cfg.obs_handle,
            reconnecting: cfg.reconnecting,
            reconnect_rx: cfg.reconnect_rx,
            shutdown: cfg.shutdown,
            log: ServerLog::new(Arc::clone(&cfg.hub), "obsctl_rs::server::obs_supervisor"),
            hub: cfg.hub,
        }
    }

    pub async fn run(mut self) {
        let mut reconnect_cfg = {
            let cfg = self.config.lock().await;
            cfg.reconnect.clone()
        };
        let mut policy = ReconnectPolicy::new(reconnect_cfg.clone());

        loop {
            match self.connect_once(&mut reconnect_cfg, &mut policy).await {
                ConnectOutcome::Connected(session) => match self.serve(session).await {
                    DisconnectReason::Shutdown => return,
                    // The connection was thrown away on purpose, not lost, so
                    // there is nothing to back off from: go straight round.
                    DisconnectReason::ReconnectRequested => continue,
                    DisconnectReason::ObsDisconnected => {}
                },
                ConnectOutcome::Failed(error) => self.record_connect_failure(&error).await,
                // The attempt was abandoned rather than failed, so there is
                // nothing to report and nothing to retry.
                ConnectOutcome::ShutdownRequested => {
                    self.reconnecting.store(false, Ordering::Relaxed);
                    return;
                }
            }

            if self.wait_before_retry(&mut policy).await.is_break() {
                return;
            }
        }
    }

    /// Read the current connection settings and try to open one connection.
    ///
    /// This is also where a config reload takes effect. The `reconnect`
    /// settings are re-read on every pass and the backoff policy rebuilt when
    /// they have changed, so editing them and running `reload-config` changes
    /// the next attempt rather than waiting for the daemon to be restarted.
    async fn connect_once(
        &mut self,
        reconnect_cfg: &mut ReconnectConfig,
        policy: &mut ReconnectPolicy,
    ) -> ConnectOutcome {
        let (params, latest_reconnect_cfg) = {
            let cfg = self.config.lock().await;
            (connection_params(&cfg.connection), cfg.reconnect.clone())
        };

        // Raised before the attempt, not after it. Connecting takes up to
        // `connect_timeout_ms` (3s by default) plus an auth round-trip, and for
        // all of that time `server-status` used to report
        // `reconnecting: false, obs_connected: false` — the same thing it
        // reports once the supervisor has given up for good.
        self.reconnecting.store(true, Ordering::Relaxed);
        let attempt = match params {
            Ok(params) => self.attempt_connect_or_shutdown(&params).await,
            Err(error) => Some(Err(error)),
        };

        // Done whether the attempt succeeded or not: a reload that fixes the
        // backoff settings should apply to the retry that follows a failure,
        // which is exactly the case where it matters most.
        if latest_reconnect_cfg != *reconnect_cfg {
            *reconnect_cfg = latest_reconnect_cfg;
            *policy = ReconnectPolicy::new(reconnect_cfg.clone());
        }

        let session = match attempt {
            Some(Ok(session)) => session,
            Some(Err(error)) => return ConnectOutcome::Failed(error),
            None => return ConnectOutcome::ShutdownRequested,
        };
        let studio = &session.versions.studio;
        let websocket = &session.versions.websocket;
        self.log
            .info(format!("OBS connected: studio={studio} ws={websocket}"));
        policy.reset();
        self.reconnecting.store(false, Ordering::Relaxed);
        ConnectOutcome::Connected(session)
    }

    /// Try to connect, but give up the moment the daemon is asked to stop.
    ///
    /// `None` means the attempt was abandoned because shutdown was signalled;
    /// dropping the connect future is what cancels it. Without this race a
    /// connection attempt is uninterruptible for as long as it takes, and an
    /// attempt can take a while: `connect_timeout_ms` for the socket and the
    /// same again for the obs-websocket handshake. SIGTERM, SIGINT and the IPC
    /// `shutdown_server` command all arrive through this same watch channel,
    /// so all three used to be ignored until the attempt finished on its own.
    ///
    /// The receiver is cloned rather than borrowed so the attempt can keep
    /// using `&self` while the wait needs `&mut`; a clone starts out having
    /// seen exactly what the original has seen, so a shutdown that is already
    /// pending still wins the race.
    async fn attempt_connect_or_shutdown(
        &self,
        params: &ObsConnectionParams,
    ) -> Option<Result<ConnectedSession>> {
        let mut shutdown = self.shutdown.clone();
        tokio::select! {
            attempt = self.attempt_connect(params) => Some(attempt),
            // Also fires if every sender is gone, which means the daemon that
            // owns this supervisor is already on its way out.
            _ = shutdown.wait_for(|requested| *requested) => None,
        }
    }

    /// Record an attempt that never produced a connection, so that clients see
    /// why rather than only seeing `connected: false`.
    async fn record_connect_failure(&self, error: &ObsctlError) {
        warn!("OBS connection failed: {error}");
        self.log.warn(format!("OBS unavailable: {error}"));
        self.state.mark_disconnected(Some(error.to_string())).await;
    }

    /// Run one OBS connection for as long as it lasts, and report what ended
    /// it.
    ///
    /// Publishing the snapshot, handing the client to the command executor,
    /// waiting, and taking the client away again are one function because the
    /// taking-away has to happen on every way out. Spread across branches of
    /// the loop, it was one edit away from leaving `obs_handle` holding a
    /// client whose socket had already closed — which the executor would then
    /// keep handing to `scene`, `mute` and `vol`.
    async fn serve(&mut self, session: ConnectedSession) -> DisconnectReason {
        let ConnectedSession {
            client,
            versions,
            disconnect_rx,
            scope,
        } = session;

        if let Err(e) = self.publish_initial_snapshot(&client, &versions).await {
            self.log
                .warn(format!("Initial OBS snapshot fetch failed: {e}"));
            // The fetch is what normally marks the snapshot connected, and it
            // did not run. The client below is installed either way, so leaving
            // the snapshot saying "disconnected" would have `obs-status` and
            // the TUI contradicting `scene`/`mute`/`vol`, which succeed against
            // exactly that client.
            self.state
                .mark_connected(
                    &versions,
                    Some(format!("initial snapshot fetch failed: {e}")),
                )
                .await;
        }

        *self.obs_handle.lock().await = Some(client);
        let reason = self.wait_for_disconnect(disconnect_rx).await;
        *self.obs_handle.lock().await = None;
        // Stops this connection's pump, refresh worker and stats poller, and
        // with them the last client clones keeping the old WebSocket open.
        drop(scope);

        let (level, message, last_error) = reason.report();
        self.log.log(level, message);
        self.state
            .mark_disconnected(last_error.map(str::to_string))
            .await;
        reason
    }

    /// Sit out the backoff before the next connection attempt.
    ///
    /// [`ControlFlow::Break`] means supervision is over for good, and is the
    /// one place `run` learns that: the config says not to reconnect, or the
    /// policy has run out of attempts, or the daemon is shutting down. The wait
    /// itself ends early when someone asks for a reconnect, so `obsctl
    /// reconnect` does not have to wait out a ten-second backoff.
    async fn wait_before_retry(&mut self, policy: &mut ReconnectPolicy) -> ControlFlow<()> {
        if !policy.enabled() {
            return self
                .stop_supervising(SupervisionEnd::ReconnectDisabled)
                .await;
        }

        loop {
            let Some(delay) = policy.next_delay() else {
                return self
                    .stop_supervising(SupervisionEnd::ReconnectExhausted)
                    .await;
            };
            info!("Reconnecting in {delay:?}");
            tokio::select! {
                _ = tokio::time::sleep(delay) => break,
                // `Some` only: a closed channel resolves at once, every time,
                // and is not anybody asking for a reconnect.
                Some(()) = self.reconnect_rx.recv() => {
                    self.log.info("OBS reconnect requested immediately");
                    break;
                }
                // A shutdown signal that is not yet `true` (the initial value
                // being observed) is not a reason to stop, so the wait starts
                // over — which draws a fresh, longer delay from the policy.
                _ = self.shutdown.changed() => {
                    if *self.shutdown.borrow() {
                        // Deliberately no reason written to the snapshot: the
                        // daemon is stopping, so there is nothing an operator
                        // could act on, and `serve`'s shutdown branch already
                        // covers the case where a connection was live.
                        self.reconnecting.store(false, Ordering::Relaxed);
                        return ControlFlow::Break(());
                    }
                }
            }
        }

        if *self.shutdown.borrow() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    async fn attempt_connect(&self, params: &ObsConnectionParams) -> Result<ConnectedSession> {
        let (event_tx, event_rx) = tokio::sync::mpsc::channel::<ObsEvent>(64);
        let ObsSession {
            client,
            obs_studio_version,
            obs_websocket_version,
            disconnect: disconnect_rx,
        } = connect(params, event_tx).await?;
        let versions = ObsVersions {
            studio: obs_studio_version,
            websocket: obs_websocket_version,
        };

        let mut scope = ConnectionScope::default();
        spawn_stats_poller(&mut scope, client.clone(), self.state.clone());

        let refresh_tx = spawn_refresh_worker(
            &mut scope,
            self.snapshot_refresher(&client, &versions),
            Arc::clone(&self.hub),
        );
        spawn_event_pump(
            &mut scope,
            event_rx,
            self.state.clone(),
            Arc::clone(&self.hub),
            refresh_tx,
        );

        Ok(ConnectedSession {
            client,
            versions,
            disconnect_rx,
            scope,
        })
    }

    fn snapshot_refresher(&self, client: &ObsClient, versions: &ObsVersions) -> SnapshotRefresher {
        SnapshotRefresher::new(
            Arc::clone(&self.config),
            self.state.clone(),
            client.clone(),
            versions.clone(),
        )
    }

    /// Publish the snapshot a freshly opened connection is supposed to start
    /// life with.
    async fn publish_initial_snapshot(
        &self,
        client: &ObsClient,
        versions: &ObsVersions,
    ) -> Result<()> {
        self.snapshot_refresher(client, versions)
            .refresh_until_current(&self.log)
            .await
    }

    async fn wait_for_disconnect(
        &mut self,
        mut disconnect: tokio::sync::oneshot::Receiver<()>,
    ) -> DisconnectReason {
        loop {
            tokio::select! {
                _ = &mut disconnect => {
                    return DisconnectReason::ObsDisconnected;
                }
                _ = self.shutdown.changed() => {
                    if *self.shutdown.borrow() {
                        return DisconnectReason::Shutdown;
                    }
                }
                Some(()) = self.reconnect_rx.recv() => {
                    return DisconnectReason::ReconnectRequested;
                }
            }
        }
    }

    /// Leave a reason behind in the snapshot before supervision ends for good.
    ///
    /// Once `run` returns, nothing in the daemon will ever try OBS again, and
    /// `reconnect` has nobody to ask. Without this the only trace was a log
    /// line, which is gone by the time anyone looks: `obs-status`,
    /// `server-status.last_error` and the TUI's connection widget all read the
    /// snapshot, and it would still be showing whatever the last failed connect
    /// attempt happened to say. Writing the terminal reason there costs nothing
    /// on the wire — `last_error` is a field the snapshot already has.
    ///
    /// [`ControlFlow::Break`] is returned so each of the two endings in
    /// `wait_before_retry` is a single line.
    async fn stop_supervising(&self, end: SupervisionEnd) -> ControlFlow<()> {
        self.reconnecting.store(false, Ordering::Relaxed);
        self.log.log(end.log_level(), end.announcement());
        self.state
            .mark_disconnected(Some(end.reason().to_string()))
            .await;
        ControlFlow::Break(())
    }
}

/// Why the supervisor will not try OBS again.
///
/// Both endings are announced to clients and then written into
/// `ObsSnapshot::last_error`, next to the OBS error strings the connect path
/// already puts there — so which one happened, how loudly to say it, and what an
/// operator is left looking at afterwards all live together here rather than
/// being re-assembled at each of the two call sites.
enum SupervisionEnd {
    /// The config says not to reconnect, so the first failure was the last.
    ReconnectDisabled,
    /// The backoff policy ran out of attempts.
    ReconnectExhausted,
}

impl SupervisionEnd {
    /// Configured behaviour is not a fault; running out of attempts is.
    fn log_level(&self) -> LogLevel {
        match self {
            Self::ReconnectDisabled => LogLevel::Info,
            Self::ReconnectExhausted => LogLevel::Warn,
        }
    }

    /// What is said on the `logs` topic as supervision ends.
    fn announcement(&self) -> &'static str {
        match self {
            Self::ReconnectDisabled => "OBS reconnect disabled; supervisor stopping",
            Self::ReconnectExhausted => "OBS reconnect exhausted; supervisor stopping",
        }
    }

    /// The operator diagnostic left in `ObsSnapshot::last_error`, which outlives
    /// the log line.
    fn reason(&self) -> &'static str {
        match self {
            Self::ReconnectDisabled => {
                "OBS reconnect disabled in config; supervisor stopped (restart the server to retry)"
            }
            Self::ReconnectExhausted => {
                "OBS reconnect attempts exhausted; supervisor stopped (restart the server to retry)"
            }
        }
    }
}

/// How one pass through the connect step ended.
///
/// A shutdown that interrupts an attempt is deliberately not an error: nothing
/// went wrong with OBS, so there is no failure to report to clients and no
/// backoff to sit out — the supervisor simply stops.
enum ConnectOutcome {
    Connected(ConnectedSession),
    Failed(ObsctlError),
    ShutdownRequested,
}

enum DisconnectReason {
    Shutdown,
    ReconnectRequested,
    ObsDisconnected,
}

impl DisconnectReason {
    /// How `serve` should report this ending: at what level, in what words, and
    /// with which `last_error` (if any) left behind in the snapshot.
    ///
    /// A planned shutdown gets `None`: the daemon is going away on purpose, so
    /// there is nothing for an operator to read about later.
    fn report(&self) -> (LogLevel, &'static str, Option<&'static str>) {
        match self {
            Self::Shutdown => (LogLevel::Info, "OBS disconnected during shutdown", None),
            Self::ReconnectRequested => (
                LogLevel::Warn,
                "OBS disconnected: reconnect requested",
                Some("reconnect requested"),
            ),
            Self::ObsDisconnected => (
                LogLevel::Warn,
                "OBS WebSocket closed",
                Some("OBS disconnected"),
            ),
        }
    }
}

/// One live OBS connection, everything the supervisor needs to work with it.
///
/// This used to be a four-element tuple whose middle two members were bare
/// `String`s — the OBS Studio version and the obs-websocket version — which
/// were then carried as two adjacent `&str` parameters through two more
/// functions before being put back together into the [`ObsVersions`] struct
/// that already existed. Two adjacent strings of the same type in a positional
/// list can be swapped without the compiler noticing; naming them once, in the
/// type that already models them, removes that possibility for the whole path.
struct ConnectedSession {
    client: ObsClient,
    versions: ObsVersions,
    /// Resolves when the WebSocket task exits, which is how the supervisor
    /// learns OBS went away rather than the daemon deciding to let go.
    disconnect_rx: tokio::sync::oneshot::Receiver<()>,
    /// The connection's background tasks; dropped when the connection ends.
    scope: ConnectionScope,
}
