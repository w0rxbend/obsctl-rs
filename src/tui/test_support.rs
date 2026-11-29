//! Builders shared by the TUI's unit tests. Compiled only for tests.

use crate::obs::state::{AudioState, ObsSnapshot, SceneState};
use crate::tui::model::TuiModel;

pub(crate) fn scene(name: &str) -> SceneState {
    SceneState {
        name: name.to_string(),
        ..Default::default()
    }
}

/// A scene the config marks `hidden: true`.
pub(crate) fn hidden_scene(name: &str) -> SceneState {
    SceneState {
        hidden: true,
        ..scene(name)
    }
}

pub(crate) fn aliased_scene(name: &str, alias: Option<&str>) -> SceneState {
    SceneState {
        alias: alias.map(str::to_string),
        ..scene(name)
    }
}

pub(crate) fn audio(name: &str) -> AudioState {
    AudioState {
        name: name.to_string(),
        ..Default::default()
    }
}

pub(crate) fn audio_at(name: &str, percent: u8) -> AudioState {
    AudioState {
        volume_percent: Some(percent),
        ..audio(name)
    }
}

pub(crate) fn aliased_audio(name: &str, alias: Option<&str>) -> AudioState {
    AudioState {
        alias: alias.map(str::to_string),
        ..audio(name)
    }
}

/// A model whose snapshot lists `scenes` and nothing else.
pub(crate) fn model_with_scenes(scenes: Vec<SceneState>) -> TuiModel {
    let mut model = TuiModel::default();
    model.set_snapshot(ObsSnapshot {
        scenes,
        ..Default::default()
    });
    model
}

/// `count` scenes named `scene0`, `scene1`, ...
pub(crate) fn numbered_scenes(count: usize) -> Vec<SceneState> {
    (0..count).map(|i| scene(&format!("scene{i}"))).collect()
}

/// Owned strings from string literals.
pub(crate) fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}
