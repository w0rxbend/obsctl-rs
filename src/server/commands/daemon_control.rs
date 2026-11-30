//! Commands about the daemon itself: status, snapshot, reconnect, shutdown.

use serde_json::Value;

use super::CommandExecutor;
use super::reply::{message_reply, serialize_result};
use crate::error::ObsctlError;
use crate::error::Result;
use crate::ipc::protocol::{ObsStatusReply, reply_action};
use crate::snapshot::ServerStatus;

impl CommandExecutor {
    pub(super) async fn cmd_server_status(&self) -> Result<Value> {
        let (obs_connected, last_error) = self
            .state
            .read(|snapshot| (snapshot.connected, snapshot.last_error.clone()))
            .await;
        let status = ServerStatus {
            pid: std::process::id(),
            uptime_seconds: self.started_at.elapsed().as_secs(),
            socket_path: self.socket_path.clone(),
            client_count: self.registry.count(),
            obs_connected,
            reconnecting: self.obs.is_reconnecting(),
            last_error,
        };
        // Not an OBS request at all. The variant is reused deliberately, for
        // the reason spelled out in `cmd_shutdown_server`: a truthful new one
        // would be a change to the public IPC contract.
        serde_json::to_value(status).map_err(|e| {
            ObsctlError::ObsRequestFailed(format!("failed to serialize server status: {e}"))
        })
    }

    pub(super) async fn cmd_obs_status(&self) -> Result<Value> {
        let reply = self
            .state
            .read(|snapshot| ObsStatusReply {
                connected: snapshot.connected,
                current_scene: snapshot.current_scene.clone(),
                obs_studio_version: snapshot.obs_studio_version.clone(),
                obs_websocket_version: snapshot.obs_websocket_version.clone(),
                last_error: snapshot.last_error.clone(),
            })
            .await;
        serialize_result(reply, "obs status")
    }

    pub(super) async fn cmd_get_snapshot(&self) -> Result<Value> {
        // Reusing `ObsRequestFailed` for a local failure, as in
        // `cmd_server_status` above. Encoding runs under the read guard so
        // the reply does not first clone every scene and input.
        self.state
            .read(|snapshot| serde_json::to_value(snapshot))
            .await
            .map_err(|e| {
                ObsctlError::ObsRequestFailed(format!("failed to serialize snapshot: {e}"))
            })
    }

    /// Ask the supervisor to drop the current OBS connection and dial again.
    ///
    /// The request travels over a channel whose receiving end lives inside
    /// `ObsSupervisor::run`. When that function returns, the receiver is
    /// dropped and nothing will ever act on another request — which is not
    /// hypothetical: with `reconnect.enabled: false` in the config the
    /// supervisor stops after its first failed connect, and the daemon cannot
    /// reach OBS again for the rest of its life. Reporting the failed send as
    /// success meant every later `obsctl reconnect` printed a confirmation,
    /// exited 0, and did nothing at all.
    pub(super) async fn cmd_reconnect_obs(&self) -> Result<Value> {
        self.reconnect.request()?;
        message_reply(reply_action::RECONNECT, "reconnect triggered", None)
    }

    pub(super) async fn cmd_shutdown_server(&self) -> Result<Value> {
        let config = self.config.current().await;
        if !config.server.allow_remote_shutdown {
            return Err(ObsctlError::ShutdownDisabled);
        }
        drop(config);
        self.log.info("Shutdown requested via IPC");
        // Same reasoning as `cmd_reconnect_obs`: a send that nothing is left to
        // receive means the daemon will not act on this, so the caller must not
        // be told it worked. `ObsUnavailable` is reused rather than inventing an
        // error code, because a new one would be a change to the public IPC
        // contract (error code, exit code, README table, CLI mapping) for a
        // case that only arises while the daemon is already on its way down.
        self.shutdown_tx
            .send(true)
            .map_err(|_| ObsctlError::ObsUnavailable)?;
        message_reply(reply_action::SHUTDOWN, "shutdown initiated", None)
    }
}
