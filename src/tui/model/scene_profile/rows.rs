//! The rows the editor shows on each stage.

use super::catalog::SceneCatalog;
use super::editor::{SceneProfileEditor, SceneProfileStage};
use crate::domain::scene_profiles::same_profile_name;
use crate::obs::state::SceneProfileState;

/// One row of the scene-profile modal, as the widget draws it and the tests
/// read it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneProfileRow {
    /// Text of the row: a profile name on the picker stage, a scene name on
    /// the others. Empty for [`SceneProfileRowKind::NewProfile`], whose label
    /// is a translated string and therefore the widget's to supply.
    pub label: String,
    /// Whether the editor's cursor is on this row.
    pub selected: bool,
    pub kind: SceneProfileRowKind,
}

/// What a [`SceneProfileRow`] stands for, and everything the widget needs to
/// decide how to draw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneProfileRowKind {
    /// Row 0 of the picker: make a scene profile that does not exist yet.
    NewProfile,
    /// An existing scene profile.
    Profile {
        /// Whether this is the profile currently switched on.
        active: bool,
        /// How many of the names this profile lists are scenes OBS actually
        /// has — that is, how many rows the user will see disappear from the
        /// dashboard when it is switched on.
        hidden_count: usize,
        /// How many names the profile lists in total. Larger than
        /// `hidden_count` when the config still names a scene OBS has since
        /// renamed or deleted, so the row cannot promise to hide more than it
        /// can.
        listed_count: usize,
    },
    /// A scene on the toggle stage.
    Scene {
        /// Whether the profile being edited hides it — what `t` flips.
        hidden: bool,
        /// Whether it is the scene OBS is showing right now.
        current: bool,
    },
    /// A name the profile hides that no scene in the snapshot answers to,
    /// listed after the real scenes on the toggle stage.
    ///
    /// Renaming a scene in OBS leaves the old spelling behind in the config
    /// file, where it hides nothing. Such an entry has no scene to hang a
    /// [`SceneProfileRowKind::Scene`] row off, so without a row of its own it
    /// would be invisible in the editor and written straight back out by the
    /// next save — permanent dead config only a hand edit could clear. `t` on
    /// this row drops the entry.
    MissingScene,
}

impl SceneProfileEditor {
    /// Rows of the stage that is up. The widget draws these and the tests
    /// read them, so what the user sees and what a test asserts cannot come
    /// apart.
    pub fn rows(&self, catalog: &SceneCatalog) -> Vec<SceneProfileRow> {
        match self.stage {
            SceneProfileStage::Picker => self.picker_rows(catalog),
            // The naming stage is drawn over the scene list rather than
            // instead of it, so it shows the same rows.
            SceneProfileStage::Scenes | SceneProfileStage::Naming => self.scene_rows(catalog),
        }
    }

    fn picker_rows(&self, catalog: &SceneCatalog) -> Vec<SceneProfileRow> {
        let new_row = SceneProfileRow {
            label: String::new(),
            selected: self.picker_cursor == 0,
            kind: SceneProfileRowKind::NewProfile,
        };
        std::iter::once(new_row)
            .chain(catalog.profiles.iter().enumerate().map(|(i, profile)| {
                SceneProfileRow {
                    label: profile.name.clone(),
                    selected: self.picker_cursor == i + 1,
                    kind: SceneProfileRowKind::Profile {
                        active: catalog
                            .active
                            .is_some_and(|a| same_profile_name(a, &profile.name)),
                        hidden_count: catalog.scenes_matching(&profile.hidden),
                        listed_count: profile.hidden.len(),
                    },
                }
            }))
            .collect()
    }

    fn scene_rows(&self, catalog: &SceneCatalog) -> Vec<SceneProfileRow> {
        let scenes = catalog
            .scenes
            .iter()
            .enumerate()
            .map(|(i, scene)| SceneProfileRow {
                label: scene.name.clone(),
                selected: self.scene_cursor == i,
                kind: SceneProfileRowKind::Scene {
                    hidden: self.hides(&scene.name),
                    current: catalog.current_scene.is_some_and(|c| c == scene.name),
                },
            });
        // The entries naming nothing OBS has go last, so the rows a user
        // actually chooses between keep the positions they had.
        let offset = catalog.scenes.len();
        let stale = self
            .stale_hidden(catalog)
            .into_iter()
            .enumerate()
            .map(|(i, name)| SceneProfileRow {
                label: name.to_string(),
                selected: self.scene_cursor == offset + i,
                kind: SceneProfileRowKind::MissingScene,
            });
        scenes.chain(stale).collect()
    }

    /// The scene profile under the picker cursor, or `None` on row 0 — which
    /// stands for a profile that does not exist yet.
    pub fn selected_profile<'a>(
        &self,
        catalog: &SceneCatalog<'a>,
    ) -> Option<&'a SceneProfileState> {
        let index = self.picker_cursor.checked_sub(1)?;
        catalog.profiles.get(index)
    }

    /// The names the editor is holding that no scene in the snapshot answers
    /// to, in the order they get rows.
    ///
    /// `hidden` is a `BTreeSet`, so this is sorted and stays sorted from one
    /// snapshot to the next — the cursor keeps pointing at the entry it was
    /// on rather than sliding onto its neighbour.
    ///
    /// Empty while no scene list is known. Absence from a list that does not
    /// exist is not evidence of anything, and these rows are an invitation to
    /// press `t` and drop the entry — an invitation that, offered to a user
    /// whose daemon is still connecting, would talk them into deleting a
    /// perfectly good profile one entry at a time.
    pub(super) fn stale_hidden(&self, catalog: &SceneCatalog) -> Vec<&str> {
        if !catalog.scene_list_known() {
            return Vec::new();
        }
        self.hidden
            .iter()
            .filter(|hidden| !catalog.has_scene(hidden))
            .map(String::as_str)
            .collect()
    }

    /// How many rows the stage that is up has, which is what its cursor is
    /// clamped against.
    pub(super) fn row_count(&self, catalog: &SceneCatalog) -> usize {
        match self.stage {
            SceneProfileStage::Picker => 1 + catalog.profiles.len(),
            SceneProfileStage::Scenes | SceneProfileStage::Naming => {
                catalog.scenes.len() + self.stale_hidden(catalog).len()
            }
        }
    }
}
