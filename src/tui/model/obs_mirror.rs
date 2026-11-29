//! The daemon's view of OBS as the TUI holds it, plus what is derived from it.

use crate::obs::state::{ObsSnapshot, SceneState};

use super::resource_index::ResourceIndex;

/// The last snapshot and its derived caches, which change only together.
///
/// The caches used to be fields beside a public snapshot, kept current by a
/// public `clamp_cursors` that every writer had to remember. Assigning the
/// snapshot directly left `focused_scene()` describing the previous one, so
/// acting on it could fire `set_scene` for a scene OBS no longer has. Every
/// write here goes through [`set`](Self::set), [`clear`](Self::clear) or
/// [`update`](Self::update), and each re-derives; there is no other way in.
#[derive(Debug, Clone, Default)]
pub(crate) struct ObsMirror {
    snapshot: Option<ObsSnapshot>,
    /// Visible (non-hidden) scenes, in snapshot order.
    visible_scenes: Vec<SceneState>,
    /// The resource names the log pane highlights.
    resource_index: ResourceIndex,
}

impl ObsMirror {
    pub(crate) fn snapshot(&self) -> Option<&ObsSnapshot> {
        self.snapshot.as_ref()
    }

    pub(crate) fn visible_scenes(&self) -> &[SceneState] {
        &self.visible_scenes
    }

    pub(crate) fn resource_index(&self) -> &ResourceIndex {
        &self.resource_index
    }

    pub(crate) fn set(&mut self, snapshot: ObsSnapshot) {
        self.snapshot = Some(snapshot);
        self.rederive();
    }

    pub(crate) fn clear(&mut self) {
        self.snapshot = None;
        self.rederive();
    }

    /// Change the snapshot in place and re-derive. Returns `false`, changing
    /// nothing, when no snapshot has arrived yet.
    pub(crate) fn update(&mut self, edit: impl FnOnce(&mut ObsSnapshot)) -> bool {
        let Some(snapshot) = self.snapshot.as_mut() else {
            return false;
        };
        edit(snapshot);
        self.rederive();
        true
    }

    fn rederive(&mut self) {
        self.visible_scenes = self
            .snapshot
            .as_ref()
            .map(|s| s.scenes.iter().filter(|sc| !sc.hidden).cloned().collect())
            .unwrap_or_default();
        self.resource_index = ResourceIndex::from_snapshot(self.snapshot.as_ref());
    }
}
