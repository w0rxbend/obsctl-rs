//! How a connection attempt, a connection and supervision itself end, and what
//! each end tells clients.

use crate::domain::errors::ObsctlError;
use crate::ipc::protocol::LogLevel;
use crate::obs::client::ObsClient;
use crate::server::state::ObsVersions;
use crate::server::supervisor::connection_scope::ConnectionScope;

/// Why the supervisor will not try OBS again.
///
/// Both endings are announced to clients and then written into
/// `ObsSnapshot::last_error`, next to the OBS error strings the connect path
/// already puts there — so which one happened, how loudly to say it, and what an
/// operator is left looking at afterwards all live together here rather than
/// being re-assembled at each of the two call sites.
pub(super) enum SupervisionEnd {
    /// The config says not to reconnect, so the first failure was the last.
    ReconnectDisabled,
    /// The backoff policy ran out of attempts.
    ReconnectExhausted,
}

impl SupervisionEnd {
    /// Configured behaviour is not a fault; running out of attempts is.
    pub(super) fn log_level(&self) -> LogLevel {
        match self {
            Self::ReconnectDisabled => LogLevel::Info,
            Self::ReconnectExhausted => LogLevel::Warn,
        }
    }

    /// What is said on the `logs` topic as supervision ends.
    pub(super) fn announcement(&self) -> &'static str {
        match self {
            Self::ReconnectDisabled => "OBS reconnect disabled; supervisor stopping",
            Self::ReconnectExhausted => "OBS reconnect exhausted; supervisor stopping",
        }
    }

    /// The operator diagnostic left in `ObsSnapshot::last_error`, which outlives
    /// the log line.
    pub(super) fn reason(&self) -> &'static str {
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
pub(super) enum ConnectOutcome {
    Connected(ConnectedSession),
    Failed(ObsctlError),
    ShutdownRequested,
}

pub(super) enum DisconnectReason {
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
    pub(super) fn report(&self) -> (LogLevel, &'static str, Option<&'static str>) {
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
pub(super) struct ConnectedSession {
    pub(super) client: ObsClient,
    pub(super) versions: ObsVersions,
    /// Resolves when the WebSocket task exits, which is how the supervisor
    /// learns OBS went away rather than the daemon deciding to let go.
    pub(super) disconnect_rx: tokio::sync::oneshot::Receiver<()>,
    /// The connection's background tasks; dropped when the connection ends.
    pub(super) scope: ConnectionScope,
}
