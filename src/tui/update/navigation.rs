//! Acting on the focused row.

use super::effects::{DaemonWork, Dispatched, daemon, done};
use crate::ipc::protocol::ServerCommand;
use crate::tui::model::{FocusPanel, TuiModel};

/// Enter (or a click) on the focused row: switch to that scene, profile, or
/// collection, or toggle mute for that audio input. Nothing to send when the
/// focused panel is empty.
pub(super) fn activate_focused(model: &TuiModel) -> Dispatched {
    let target = match model.focus {
        FocusPanel::Scenes => model
            .focused_scene()
            .map(|s| (ServerCommand::SetScene, s.name.clone())),
        FocusPanel::Profiles => model
            .focused_profile()
            .map(|p| (ServerCommand::SetProfile, p.to_string())),
        FocusPanel::Collections => model
            .focused_scene_collection()
            .map(|c| (ServerCommand::SetSceneCollection, c.to_string())),
        FocusPanel::Audio => model
            .focused_audio()
            .map(|a| (ServerCommand::ToggleMute, a.name.clone())),
    };
    match target {
        Some((command, target)) => daemon(DaemonWork::Targeted(command, target)),
        None => done(),
    }
}
