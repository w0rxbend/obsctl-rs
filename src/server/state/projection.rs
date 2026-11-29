//! How the config shapes the snapshot: aliases, shortcuts, groups, hidden flags and
//! scene profiles, applied to what OBS reported. Synchronous and transport-free.

use time::OffsetDateTime;

use super::refresh_model::RefreshedObsState;
use crate::config::model::{AudioInputConfig, Config, SceneConfig};
use crate::domain::scene_profiles::SceneVisibility;
use crate::obs::state::{AudioState, ObsSnapshot, SceneProfileState, SceneState};

/// Everything the config contributes to a snapshot, resolved once.
///
/// The store used to take `&[SceneConfig]` and `&[AudioInputConfig]` side by
/// side in three signatures, which meant every caller re-derived "what does the
/// config say about this snapshot" for itself. Scene visibility is not a field
/// that can be read off a `SceneConfig` any more — it depends on which scene
/// profile is active — so it has to be resolved somewhere, once, and this is
/// that place. Building the projection is also the only moment a `Config` is
/// looked at on this path, so a caller cannot forget half of it.
#[derive(Debug, Clone, Default)]
pub struct ConfigProjection {
    pub scenes: Vec<SceneConfig>,
    pub audio_inputs: Vec<AudioInputConfig>,
    pub visibility: SceneVisibility,
    pub scene_profiles: Vec<SceneProfileState>,
    pub active_scene_profile: Option<String>,
}

impl ConfigProjection {
    /// The only place a `Config` becomes snapshot input.
    ///
    /// `active_scene_profile` is normalized to the spelling the matching
    /// profile is stored under, and to `None` when the config names a profile
    /// that is not defined (or has since been deleted). Publishing the raw
    /// field would have the snapshot advertise an active profile that is
    /// missing from the `scene_profiles` list beside it, and a client drawing
    /// an "active" marker from that would have nothing to mark.
    pub fn from_config(config: &Config) -> Self {
        Self {
            scenes: config.scenes.clone(),
            audio_inputs: config.audio.inputs.clone(),
            visibility: config.scene_visibility(),
            scene_profiles: config
                .scene_profiles
                .iter()
                .map(|profile| SceneProfileState {
                    name: profile.name.clone(),
                    hidden: profile.hidden.clone(),
                })
                .collect(),
            active_scene_profile: config.active_scene_profile().map(|p| p.name.clone()),
        }
    }

    /// Config entry for a scene OBS reported, matched by exact name.
    ///
    /// The rule is byte-for-byte equality with the name as OBS reports it: the
    /// config is written by hand against scene names copied out of OBS, and a
    /// looser match would silently attach one scene's aliases to another. Four
    /// call sites used to spell this scan out, so if the rule should ever move
    /// to `domain::names::normalized_name`, this is the single place to change.
    pub(crate) fn scene_config(&self, name: &str) -> Option<&SceneConfig> {
        self.scenes.iter().find(|c| c.name == name)
    }

    /// Config entry for an audio input OBS reported, matched by exact name.
    ///
    /// Same rule, and the same single point of change, as `scene_config`.
    pub(crate) fn audio_config(&self, name: &str) -> Option<&AudioInputConfig> {
        self.audio_inputs.iter().find(|c| c.name == name)
    }
}

/// Project a scene's config entry onto its snapshot state.
///
/// `None` means the config does not mention this scene, and must clear the
/// metadata rather than leave it: an alias the user deleted has to stop
/// resolving, and the alias tables the executor searches are built from this
/// snapshot. Both the full-refresh path (`build_snapshot`) and the reload path
/// (`merge_config`) go through here so they cannot disagree about that.
///
/// Only config-derived fields are touched. `active` belongs to OBS.
///
/// `hidden` comes from `visibility`, not from `cfg.hidden`, and this line is
/// the single point where hidden-ness enters a snapshot. Reading the per-scene
/// flag here instead would ignore the active scene profile, which is allowed to
/// both hide a scene the flag leaves visible and reveal one the flag hides.
pub(super) fn apply_scene_config(
    scene: &mut SceneState,
    cfg: Option<&SceneConfig>,
    visibility: &SceneVisibility,
) {
    scene.alias = cfg.and_then(|c| c.alias.clone());
    scene.shortcut = cfg.and_then(|c| c.shortcut.clone());
    scene.group = cfg.and_then(|c| c.group.clone());
    scene.hidden = visibility.is_hidden(&scene.name);
}

/// Project an audio input's config entry onto its snapshot state, with the
/// same rule as [`apply_scene_config`]. `muted`, the volumes, and `kind`
/// belong to OBS and are left alone.
pub(super) fn apply_audio_config(input: &mut AudioState, cfg: Option<&AudioInputConfig>) {
    input.alias = cfg.and_then(|c| c.alias.clone());
    input.shortcut = cfg.and_then(|c| c.shortcut.clone());
}

/// Build a full `ObsSnapshot` from a refresh plus the config metadata
/// (aliases, shortcuts, groups) that OBS itself knows nothing about.
pub fn build_snapshot(refreshed: &RefreshedObsState, projection: &ConfigProjection) -> ObsSnapshot {
    let current_scene = &refreshed.scenes.current;

    let scenes: Vec<SceneState> = refreshed
        .scenes
        .names
        .iter()
        .map(|name| {
            let mut scene = SceneState {
                name: name.clone(),
                active: name == current_scene,
                ..SceneState::default()
            };
            apply_scene_config(
                &mut scene,
                projection.scene_config(name),
                &projection.visibility,
            );
            scene
        })
        .collect();

    let audio_inputs: Vec<AudioState> = refreshed
        .inputs
        .iter()
        .map(|input| {
            let mut state = AudioState {
                name: input.name.clone(),
                kind: None,
                muted: input.muted,
                ..AudioState::default()
            };
            match input.volume_mul {
                Some(volume_mul) => state.set_level(volume_mul),
                None => state.clear_level(),
            }
            apply_audio_config(&mut state, projection.audio_config(&input.name));
            state
        })
        .collect();

    ObsSnapshot {
        connected: true,
        obs_studio_version: Some(refreshed.versions.studio.clone()),
        obs_websocket_version: Some(refreshed.versions.websocket.clone()),
        current_scene: Some(current_scene.clone()),
        scenes,
        audio_inputs,
        streaming: refreshed.outputs.streaming,
        recording: refreshed.outputs.recording,
        profiles: refreshed.profiles.names.clone(),
        current_profile: refreshed.profiles.current_or_none(),
        scene_collections: refreshed.collections.names.clone(),
        current_scene_collection: refreshed.collections.current_or_none(),
        scene_profiles: projection.scene_profiles.clone(),
        active_scene_profile: projection.active_scene_profile.clone(),
        updated_at: OffsetDateTime::now_utc(),
        ..ObsSnapshot::default()
    }
}
