//! The daemon commands: their wire names, argument shapes and the `COMMANDS` table.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandPayload {
    pub name: String,
    #[serde(flatten)]
    pub args: Value,
}

impl CommandPayload {
    /// A command that takes no arguments.
    pub fn simple(command: ServerCommand) -> Self {
        Self {
            name: command.name().to_string(),
            args: Value::Null,
        }
    }

    /// A command that names one scene, profile, collection, or audio input.
    ///
    /// `target` is passed through as given; callers are responsible for
    /// trimming and validating it first (see `support::validation`).
    pub fn with_target(command: ServerCommand, target: &str) -> Self {
        Self {
            name: command.name().to_string(),
            args: serde_json::json!({ "target": target }),
        }
    }

    /// `set_ui_theme`. The daemon writes `ui.theme`; clients do not.
    pub fn set_ui_theme(theme: &str) -> Self {
        Self {
            name: ServerCommand::SetUiTheme.name().to_string(),
            args: serde_json::json!({ "theme": theme }),
        }
    }

    /// `set_volume`, which is the only command taking a second argument.
    pub fn set_volume(target: &str, percent: u8) -> Self {
        Self {
            name: ServerCommand::SetVolume.name().to_string(),
            args: serde_json::json!({ "target": target, "percent": percent }),
        }
    }

    /// `save_scene_profile`, the only command carrying a list.
    ///
    /// `hidden` names the scenes the profile hides, spelled as OBS spells
    /// them. The argument mechanism needed nothing new for this: `args` is an
    /// untyped JSON object flattened into the command, so an array value is
    /// already legal — only a constructor for it was missing.
    ///
    /// `rename_from` names the profile this save is replacing, when the caller
    /// opened an editor on an existing profile. It makes a rename **one**
    /// command: the daemon moves the entry in place instead of the caller
    /// having to save under the new name and then delete the old one, which
    /// was two file writes with a window in between where the profile existed
    /// twice, and which lost the active-profile pointer whenever the rename
    /// happened to be about the profile in effect. Left out for a profile
    /// being created, which is not replacing anything.
    pub fn save_scene_profile(name: &str, hidden: &[String], rename_from: Option<&str>) -> Self {
        let mut args = serde_json::json!({ "target": name, "hidden": hidden });
        if let Some(previous) = rename_from
            && let Some(object) = args.as_object_mut()
        {
            object.insert(
                RENAME_FROM.to_string(),
                serde_json::Value::String(previous.to_string()),
            );
        }
        Self {
            name: ServerCommand::SaveSceneProfile.name().to_string(),
            args,
        }
    }
}

/// The one optional argument in the whole command vocabulary. Named here so
/// the constructor above, the spec row below and the daemon's reader cannot
/// spell it three different ways.
pub const RENAME_FROM: &str = "rename_from";

/// The commands the daemon accepts.
///
/// This enum and [`COMMANDS`] are the canonical vocabulary of the IPC
/// contract. The daemon parses incoming names through it, and the CLI and TUI
/// build their payloads from it, so each command is spelled out in exactly one
/// place — a typo in a client is a compile error rather than a runtime
/// `unknown command`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ServerCommand {
    Ping,
    GetServerStatus,
    GetObsStatus,
    GetSnapshot,
    SetScene,
    SetProfile,
    SetSceneCollection,
    Mute,
    Unmute,
    ToggleMute,
    SetVolume,
    ValidateConfig,
    ReloadConfig,
    ReconnectObs,
    ShutdownServer,
    DumpConfig,
    ToggleStream,
    ToggleRecord,
    SetSceneProfile,
    ClearSceneProfile,
    SaveSceneProfile,
    DeleteSceneProfile,
    ListSceneProfiles,
    SetUiTheme,
}

/// One row of the command vocabulary: the wire name, the argument keys the
/// payload must carry, and the ones it may carry. A payload is rejected for
/// any key outside the two lists, so between them they are the whole shape of
/// the command. Both empty means the command accepts no arguments at all.
pub struct CommandSpec {
    pub command: ServerCommand,
    pub name: &'static str,
    pub args: &'static [&'static str],
    pub optional: &'static [&'static str],
}

const TARGET: &[&str] = &["target"];

const NONE: &[&str] = &[];

const RENAME: &[&str] = &[RENAME_FROM];

/// Every command, in the order they appear in `ServerCommand`. Adding a
/// command means adding a row here and a handler arm in the executor; the
/// exhaustiveness guard in this module's tests catches a forgotten row.
pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        command: ServerCommand::Ping,
        name: "ping",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::GetServerStatus,
        name: "get_server_status",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::GetObsStatus,
        name: "get_obs_status",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::GetSnapshot,
        name: "get_snapshot",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::SetScene,
        name: "set_scene",
        args: TARGET,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::SetProfile,
        name: "set_profile",
        args: TARGET,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::SetSceneCollection,
        name: "set_scene_collection",
        args: TARGET,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::Mute,
        name: "mute",
        args: TARGET,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::Unmute,
        name: "unmute",
        args: TARGET,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::ToggleMute,
        name: "toggle_mute",
        args: TARGET,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::SetVolume,
        name: "set_volume",
        args: &["target", "percent"],
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::ValidateConfig,
        name: "validate_config",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::ReloadConfig,
        name: "reload_config",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::ReconnectObs,
        name: "reconnect_obs",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::ShutdownServer,
        name: "shutdown_server",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::DumpConfig,
        name: "dump_config",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::ToggleStream,
        name: "toggle_stream",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::ToggleRecord,
        name: "toggle_record",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::SetSceneProfile,
        name: "set_scene_profile",
        args: TARGET,
        optional: NONE,
    },
    // Switching a scene profile off is its own command rather than
    // `set_scene_profile` with an empty target: a blank target is rejected as a
    // malformed payload, and a reserved sentinel name ("none", "off") would
    // collide with a scene profile a user is entitled to create.
    CommandSpec {
        command: ServerCommand::ClearSceneProfile,
        name: "clear_scene_profile",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::SaveSceneProfile,
        name: "save_scene_profile",
        args: &["target", "hidden"],
        optional: RENAME,
    },
    CommandSpec {
        command: ServerCommand::DeleteSceneProfile,
        name: "delete_scene_profile",
        args: TARGET,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::ListSceneProfiles,
        name: "list_scene_profiles",
        args: NONE,
        optional: NONE,
    },
    CommandSpec {
        command: ServerCommand::SetUiTheme,
        name: "set_ui_theme",
        args: &["theme"],
        optional: NONE,
    },
];

impl ServerCommand {
    fn spec(self) -> &'static CommandSpec {
        COMMANDS
            .iter()
            .find(|spec| spec.command == self)
            .expect("every ServerCommand variant has a row in COMMANDS")
    }

    pub fn name(self) -> &'static str {
        self.spec().name
    }

    /// The argument keys a payload for this command must carry.
    pub fn required_args(self) -> &'static [&'static str] {
        self.spec().args
    }

    /// The argument keys a payload for this command may carry but need not.
    /// Anything outside `required_args` and this list is rejected.
    pub fn optional_args(self) -> &'static [&'static str] {
        self.spec().optional
    }

    pub fn parse(name: &str) -> Option<Self> {
        COMMANDS
            .iter()
            .find(|spec| spec.name == name)
            .map(|spec| spec.command)
    }
}

impl std::fmt::Display for ServerCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}
