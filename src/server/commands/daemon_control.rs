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
        serialize_result(status, "server status")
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
        // Encoding runs under the read guard so the reply does not first
        // clone every scene and input. A failure here is local: the snapshot
        // never left this process.
        self.state
            .read(|snapshot| serde_json::to_value(snapshot))
            .await
            .map_err(|e| ObsctlError::Internal(format!("failed to serialize snapshot: {e}")))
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
        // A send that nothing is left to receive means the daemon will not act
        // on this, so the caller must not be told it worked. The supervisor is
        // already gone; that is not OBS being down.
        self.shutdown_tx
            .send(true)
            .map_err(|_| ObsctlError::Internal("shutdown channel closed".to_string()))?;
        message_reply(reply_action::SHUTDOWN, "shutdown initiated", None)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use tokio::sync::Mutex as AsyncMutex;

    use crate::config::model::Config;
    use crate::ipc::broadcast::BroadcastHub;
    use crate::ipc::client_registry::ClientRegistry;
    use crate::server::commands::{CommandExecutor, CommandExecutorConfig};
    use crate::server::shared::config_store::ConfigStore;
    use crate::server::shared::obs_link::ObsLink;
    use crate::server::shared::reconnect::reconnect_channel;
    use crate::server::state::StateStore;

    #[tokio::test]
    async fn a_closed_shutdown_channel_is_an_internal_fault() {
        let mut config = Config::default();
        config.server.allow_remote_shutdown = true;
        let hub = Arc::new(BroadcastHub::new());
        let (reconnect, _reconnect_rx) = reconnect_channel();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        drop(shutdown_rx);
        let executor = CommandExecutor::new(CommandExecutorConfig {
            state: StateStore::new(Arc::clone(&hub)),
            obs: ObsLink::default(),
            config: ConfigStore::new(Arc::new(AsyncMutex::new(config)), None),
            socket_path: PathBuf::from("/tmp/obsctl-shutdown-test.sock"),
            registry: ClientRegistry::new(),
            reconnect,
            shutdown_tx,
            hub,
        });

        let error = executor.cmd_shutdown_server().await.unwrap_err();
        assert_eq!(error.exit_code(), 1, "{error}");
        assert!(error.to_string().starts_with("internal error:"), "{error}");
        assert_eq!(
            crate::error::public_error_code(&error),
            crate::ipc::protocol::PublicErrorCode::ServerError,
            "{error}"
        );
    }
}
