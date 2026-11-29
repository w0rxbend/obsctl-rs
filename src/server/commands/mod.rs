//! The daemon's command executor: one IPC command in, one reply out. This file
//! holds the executor and its dispatch match; each group of commands lives in
//! its own file.

pub mod args;
mod config_admin;
mod daemon_control;
pub mod lanes;
mod obs_control;
mod reply;
mod scene_profiles;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde_json::json;
use tokio::sync::mpsc;
use tracing::debug;

use crate::ipc::broadcast::BroadcastHub;
use crate::ipc::client_registry::ClientRegistry;
use crate::ipc::dispatch::CommandDispatch;
use crate::ipc::protocol::{
    CommandPayload, ErrorPayload, ServerCommand, ServerMessage, public_error_code,
};
use crate::server::commands::args::{parse_server_command, validate_payload};
use crate::server::log_relay::ServerLog;
use crate::server::shared::config_store::ConfigStore;
use crate::server::shared::obs_link::ObsLink;
use crate::server::shared::reconnect::ReconnectHandle;
use crate::server::state::StateStore;

impl CommandExecutor {
    pub fn new(cfg: CommandExecutorConfig) -> Self {
        Self {
            state: cfg.state,
            obs: cfg.obs,
            config: cfg.config,
            socket_path: cfg.socket_path,
            registry: cfg.registry,
            started_at: Instant::now(),
            reconnect: cfg.reconnect,
            shutdown_tx: cfg.shutdown_tx,
            log: ServerLog::new(cfg.hub, "obsctl_rs::server::command_executor"),
        }
    }

    /// Run one IPC connection's commands, one at a time, until that connection
    /// closes its lane.
    ///
    /// The loop is deliberately serial: it finishes a command and answers it
    /// before it looks at the next one, which is what makes `mute Mic` followed
    /// by `unmute Mic` from the same client happen in that order. It is *this*
    /// loop being shared by every connection that used to make one client's
    /// slow command everybody's wait; `server::command_lanes` now runs one of
    /// these per connection instead, over the same executor.
    pub async fn serve(&self, mut rx: mpsc::Receiver<CommandDispatch>) {
        while let Some(dispatch) = rx.recv().await {
            let response = self.handle(dispatch.id.clone(), dispatch.payload).await;
            let _ = dispatch.reply.send(response);
        }
    }

    async fn handle(&self, id: String, payload: CommandPayload) -> ServerMessage {
        debug!("Command id={id} name={}", payload.name);
        let result = async {
            let command = parse_server_command(&payload.name)?;
            validate_payload(command, &payload.args)?;

            match command {
                ServerCommand::Ping => Ok(json!({ "message": "pong" })),
                ServerCommand::GetServerStatus => self.cmd_server_status().await,
                ServerCommand::GetObsStatus => self.cmd_obs_status().await,
                ServerCommand::GetSnapshot => self.cmd_get_snapshot().await,
                ServerCommand::SetScene => self.cmd_set_scene(&payload.args).await,
                ServerCommand::SetProfile => self.cmd_set_profile(&payload.args).await,
                ServerCommand::SetSceneCollection => {
                    self.cmd_set_scene_collection(&payload.args).await
                }
                ServerCommand::Mute => self.cmd_set_mute(&payload.args, true).await,
                ServerCommand::Unmute => self.cmd_set_mute(&payload.args, false).await,
                ServerCommand::ToggleMute => self.cmd_toggle_mute(&payload.args).await,
                ServerCommand::SetVolume => self.cmd_set_volume(&payload.args).await,
                ServerCommand::ValidateConfig => self.cmd_validate_config().await,
                ServerCommand::ReloadConfig => self.cmd_reload_config().await,
                ServerCommand::ReconnectObs => self.cmd_reconnect_obs().await,
                ServerCommand::ShutdownServer => self.cmd_shutdown_server().await,
                ServerCommand::DumpConfig => self.cmd_dump_config().await,
                ServerCommand::ToggleStream => self.cmd_toggle_stream().await,
                ServerCommand::ToggleRecord => self.cmd_toggle_record().await,
                ServerCommand::SetSceneProfile => self.cmd_set_scene_profile(&payload.args).await,
                ServerCommand::ClearSceneProfile => self.cmd_clear_scene_profile().await,
                ServerCommand::SaveSceneProfile => self.cmd_save_scene_profile(&payload.args).await,
                ServerCommand::DeleteSceneProfile => {
                    self.cmd_delete_scene_profile(&payload.args).await
                }
                ServerCommand::ListSceneProfiles => self.cmd_list_scene_profiles().await,
            }
        }
        .await;

        match result {
            Ok(data) => ServerMessage::Response {
                id,
                ok: true,
                result: Some(data),
                error: None,
            },
            Err(e) => {
                let code = public_error_code(&e);
                ServerMessage::Response {
                    id,
                    ok: false,
                    result: None,
                    error: Some(ErrorPayload::new(code, e.to_string())),
                }
            }
        }
    }
}

pub struct CommandExecutorConfig {
    pub state: StateStore,
    pub obs: ObsLink,
    pub config: ConfigStore,
    pub socket_path: PathBuf,
    pub registry: ClientRegistry,
    pub reconnect: ReconnectHandle,
    pub shutdown_tx: tokio::sync::watch::Sender<bool>,
    pub hub: Arc<BroadcastHub>,
}

pub struct CommandExecutor {
    state: StateStore,
    obs: ObsLink,
    config: ConfigStore,
    socket_path: PathBuf,
    registry: ClientRegistry,
    started_at: Instant,
    reconnect: ReconnectHandle,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    log: ServerLog,
}
