//! Structured results some commands reply with.

use serde::{Deserialize, Serialize};

/// Stable `action` strings on success replies.
///
/// The CLI looks up `cli.reply.<action>`. `message` stays the English sentence
/// so a client that does not know `action` still has something to print.
pub mod reply_action {
    macro_rules! actions {
        ($($name:ident => $value:literal),* $(,)?) => {
            $(pub const $name: &str = $value;)*
            pub const ALL: &[&str] = &[$($value),*];
        };
    }

    actions! {
        PING => "ping",
        SCENE_SET => "scene_set",
        PROFILE_SET => "profile_set",
        SCENE_COLLECTION_SET => "scene_collection_set",
        MUTED => "muted",
        UNMUTED => "unmuted",
        MUTE_TOGGLED => "mute_toggled",
        VOLUME_SET => "volume_set",
        STREAMING_STARTED => "streaming_started",
        STREAMING_STOPPED => "streaming_stopped",
        STREAMING_TOGGLED => "streaming_toggled",
        RECORDING_STARTED => "recording_started",
        RECORDING_STOPPED => "recording_stopped",
        RECORDING_TOGGLED => "recording_toggled",
        SCENE_PROFILE_CLEARED => "scene_profile_cleared",
        SCENE_PROFILE_SET => "scene_profile_set",
        SCENE_PROFILE_SAVED => "scene_profile_saved",
        SCENE_PROFILE_DELETED => "scene_profile_deleted",
        RECONNECT => "reconnect",
        SHUTDOWN => "shutdown",
        CONFIG_DUMPED => "config_dumped",
        CONFIG_RELOADED => "config_reloaded",
        THEME_SET => "theme_set",
    }
}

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
    /// See [`reply_action`].
    pub action: String,
    /// No subject. Always `null` on this reply.
    pub target: Option<String>,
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
    /// See [`reply_action`].
    pub action: String,
    /// The profile that was switched on.
    pub target: Option<String>,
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
    /// See [`reply_action`].
    pub action: String,
    /// The profile that was written.
    pub target: Option<String>,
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
    /// See [`reply_action`].
    pub action: String,
    /// The profile that was removed.
    pub target: Option<String>,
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
    /// See [`reply_action`].
    pub action: String,
    /// Name the action applied to, or `null` when the reply has no subject.
    pub target: Option<String>,
    /// `set_volume` only. Omitted on every other reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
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
    /// See [`reply_action`].
    pub action: String,
    /// No subject. Always `null` on this reply.
    pub target: Option<String>,
    pub warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::{MessageReply, reply_action};
    use serde_json::json;

    #[test]
    fn message_reply_emits_action_and_null_target() {
        let value = serde_json::to_value(MessageReply {
            message: "pong".to_string(),
            action: reply_action::PING.to_string(),
            target: None,
            percent: None,
        })
        .unwrap();
        assert_eq!(
            value,
            json!({
                "message": "pong",
                "action": "ping",
                "target": null,
            })
        );
    }

    #[test]
    fn volume_reply_keeps_percent_on_the_wire() {
        let value = serde_json::to_value(MessageReply {
            message: "volume set to 70%: Mic".to_string(),
            action: reply_action::VOLUME_SET.to_string(),
            target: Some("Mic".to_string()),
            percent: Some(70),
        })
        .unwrap();
        assert_eq!(
            value,
            json!({
                "message": "volume set to 70%: Mic",
                "action": "volume_set",
                "target": "Mic",
                "percent": 70,
            })
        );
    }

    fn reply_keys(yaml: &str) -> Vec<String> {
        let value: serde_yaml::Value = serde_yaml::from_str(yaml).unwrap();
        value["cli"]["reply"]
            .as_mapping()
            .expect("cli.reply")
            .keys()
            .map(|key| key.as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn locale_files_name_every_reply_action() {
        let en = reply_keys(include_str!("../../../locales/en.yml"));
        let uk = reply_keys(include_str!("../../../contrib/locales/uk.yml"));
        for action in reply_action::ALL {
            assert!(en.iter().any(|key| key == action), "en missing {action}");
            assert!(uk.iter().any(|key| key == action), "uk missing {action}");
        }
    }
}
