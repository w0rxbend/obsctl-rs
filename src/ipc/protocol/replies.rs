//! Structured results some commands reply with.

use serde::{Deserialize, Serialize};

/// Reply to `dump-config`.
///
/// Every field below is part of the public wire contract: the key names, the
/// types, and the fact that `merge_base_error` and `reload_error` are emitted
/// as `null` rather than omitted when there is nothing to report. Clients read
/// them positionally out of the JSON object, so no `skip_serializing_if` and
/// no rename attributes here.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DumpConfigResult {
    pub message: String,
    pub merge_base_error: Option<String>,
    pub reload_failed: bool,
    pub warnings: Vec<String>,
    pub reload_error: Option<String>,
    pub scenes: usize,
    pub inputs: usize,
}

/// Reply to `scene-profile set`.
///
/// `hidden` is how many scenes really disappear given the scenes the daemon
/// currently knows about; `listed` is how many entries the profile names in
/// the config file. The two differ whenever a profile lists a scene OBS does
/// not have.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetSceneProfileResult {
    pub message: String,
    pub hidden: usize,
    pub listed: usize,
    pub warnings: Vec<String>,
}

/// Reply to `scene-profile save`.
///
/// `hidden`/`listed` mean what they mean in [`SetSceneProfileResult`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveSceneProfileResult {
    pub message: String,
    pub hidden: usize,
    pub listed: usize,
    pub created: bool,
    pub renamed: bool,
    pub active: bool,
    pub warnings: Vec<String>,
}

/// Reply to `scene-profile delete`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteSceneProfileResult {
    pub message: String,
    pub deactivated: bool,
}

/// One profile in a [`SceneProfileListing`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneProfileEntry {
    pub name: String,
    pub hidden: Vec<String>,
}

/// Reply to `scene-profile list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneProfileListing {
    pub active: Option<String>,
    pub profiles: Vec<SceneProfileEntry>,
}

/// Reply to every command whose answer is one line of text: `ping`,
/// `set-scene`, `mute`, `toggle-stream`, `reconnect-obs`, `shutdown-server`,
/// `clear-scene-profile`, ...
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageReply {
    pub message: String,
}

impl MessageReply {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Reply to `obs-status`. Unknown values are `null`, not omitted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObsStatusReply {
    pub connected: bool,
    pub current_scene: Option<String>,
    pub obs_studio_version: Option<String>,
    pub obs_websocket_version: Option<String>,
    pub last_error: Option<String>,
}

/// Reply to `validate-config`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidateConfigReply {
    pub valid: bool,
    pub warnings: Vec<String>,
}

/// Reply to `reload-config`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReloadConfigReply {
    pub message: String,
    pub warnings: Vec<String>,
}
