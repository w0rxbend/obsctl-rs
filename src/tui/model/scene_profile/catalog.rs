//! What the editor reads from the daemon's snapshot.

use crate::domain::scene_profiles::{count_scenes_hidden, same_profile_name};
use crate::snapshot::{ObsSnapshot, SceneProfileState, SceneState};

/// The scenes and scene profiles the editor works against, borrowed from the
/// latest snapshot. Empty before the first snapshot arrives.
#[derive(Debug, Clone, Copy, Default)]
pub struct SceneCatalog<'a> {
    /// Every scene OBS has, hidden ones included.
    pub scenes: &'a [SceneState],
    /// Every scene profile the daemon's config defines.
    pub profiles: &'a [SceneProfileState],
    /// The scene profile currently switched on, if any.
    pub active: Option<&'a str>,
    /// The scene OBS is showing right now.
    pub current_scene: Option<&'a str>,
}

impl<'a> SceneCatalog<'a> {
    pub fn from_snapshot(snapshot: Option<&'a ObsSnapshot>) -> Self {
        let Some(snapshot) = snapshot else {
            return Self::default();
        };
        Self {
            scenes: &snapshot.scenes,
            profiles: &snapshot.scene_profiles,
            active: snapshot.active_scene_profile.as_deref(),
            current_scene: snapshot.current_scene.as_deref(),
        }
    }

    /// Whether there is a scene list to check a profile's entries against.
    ///
    /// Empty means the TUI has not been told what scenes exist — no snapshot
    /// yet, or a daemon that has not finished talking to OBS. Nothing about a
    /// profile's entries can be judged in that state: every one of them would
    /// look like a name OBS does not have, which is a very different thing
    /// from a name OBS genuinely lost.
    pub fn scene_list_known(&self) -> bool {
        !self.scenes.is_empty()
    }

    /// Whether some scene answers to `name`.
    pub fn has_scene(&self, name: &str) -> bool {
        self.scenes
            .iter()
            .any(|scene| same_profile_name(&scene.name, name))
    }

    /// Index of the switched-on profile in [`profiles`](Self::profiles).
    pub fn active_index(&self) -> Option<usize> {
        let active = self.active?;
        self.profiles
            .iter()
            .position(|profile| same_profile_name(&profile.name, active))
    }

    /// How many of the snapshot's scenes `hidden` takes off the list.
    ///
    /// A profile's `hidden` list is config, and config outlives the scenes it
    /// names: a scene renamed in OBS leaves its old spelling behind, hiding
    /// nothing. This is the count that matches what the user will see
    /// disappear, which is the only number the picker may call "hidden".
    ///
    /// With no scene list to check against there is nothing to subtract, so
    /// the entries are counted as they stand: a profile listing two scenes
    /// reads "2 hidden" rather than "0 of 2 hidden", which would be the picker
    /// telling the user their profile had gone stale because the daemon has
    /// not finished connecting.
    pub fn scenes_matching(&self, hidden: &[String]) -> usize {
        if !self.scene_list_known() {
            return hidden.len();
        }
        // The daemon's rule, so the picker and `obsctl scene-profile` agree:
        // scenes, not entries — two spellings of one scene hide it once.
        count_scenes_hidden(self.scenes.iter().map(|scene| scene.name.as_str()), hidden)
    }
}
