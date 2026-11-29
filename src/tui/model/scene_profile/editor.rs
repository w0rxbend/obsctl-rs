//! The editor's state and its picker, cursor, delete and toggle transitions.

use std::collections::BTreeSet;

use super::catalog::SceneCatalog;
use crate::domain::scene_profiles::same_profile_name;
use crate::tui::model::text_field::TextField;

/// Which of the editor's three questions the user is answering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneProfileStage {
    /// Which scene profile — an existing one, or a new one.
    Picker,
    /// Which scenes it hides.
    Scenes,
    /// What it is called.
    Naming,
}

/// Why a name typed into the editor was not accepted.
///
/// Checked here rather than left to the daemon because both answers are ones
/// the client already has: the naming rules are shared code, and the list of
/// existing profiles is in the snapshot. Finding out while still typing beats
/// finding out from a status line after the config file has been written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneProfileNameError {
    /// Blank, too long, or otherwise not a usable resource name — the one
    /// thing the daemon would refuse outright.
    Unusable,
    /// Another scene profile already answers to it. Saving would replace that
    /// profile with this one's hidden list, and there is no backup to undo it
    /// with, so the name is refused before anything is sent.
    Taken,
}

impl SceneProfileNameError {
    /// The `locales/en.yml` key naming this to the user.
    pub fn message_key(self) -> &'static str {
        match self {
            Self::Unusable => "tui.panels.scene_profiles.name_blank",
            Self::Taken => "tui.panels.scene_profiles.name_taken",
        }
    }
}

/// The scene-profile editor. `None` on `TuiModel::scene_profile` means the
/// modal is closed.
///
/// It carries its own two cursors rather than borrowing one of the dashboard's
/// `PanelCursors`, for the same reason the theme picker cursor does: the modal is
/// not a panel, and a cursor into the all-scenes list has no business sharing
/// bounds with a cursor into the visible-scenes list underneath it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneProfileEditor {
    pub(super) stage: SceneProfileStage,
    /// Row in the picker. Row 0 is "new scene profile"; row n+1 is
    /// `snapshot.scene_profiles[n]`.
    pub(super) picker_cursor: usize,
    /// Row in the all-scenes list on the [`SceneProfileStage::Scenes`] stage.
    pub(super) scene_cursor: usize,
    pub(super) name: TextField,
    /// Name to put back when `Esc` abandons a rename mid-edit.
    pub(super) name_before_edit: String,
    /// Scene names this profile hides, as OBS spells them.
    pub(super) hidden: BTreeSet<String>,
    /// The profile being edited, or `None` for one that does not exist yet.
    /// A save whose `name` differs from this is a rename, which the dispatch
    /// carries out as a save followed by a delete of the old name.
    pub(super) editing: Option<String>,
    /// The profile `d` has asked to delete and is waiting for a `y` on, or
    /// `None` when nothing is being confirmed.
    ///
    /// Deleting rewrites the config file and takes no backup, so there is
    /// nothing to undo it with — and `d` sits next to `a`, which is the key a
    /// user reaching for this modal presses most. One keystroke must not be
    /// able to destroy a profile someone hand-built, so the keypress arms this
    /// instead of sending anything, and the footer says whose life is on the
    /// line until it is confirmed or cancelled.
    pub(super) pending_delete: Option<String>,
}

impl Default for SceneProfileEditor {
    fn default() -> Self {
        Self {
            stage: SceneProfileStage::Picker,
            picker_cursor: 0,
            scene_cursor: 0,
            name: TextField::default(),
            name_before_edit: String::new(),
            hidden: BTreeSet::new(),
            editing: None,
            pending_delete: None,
        }
    }
}

impl SceneProfileEditor {
    /// Whether the profile being edited hides `scene`.
    ///
    /// Case-insensitive, because a `hidden:` entry the user typed into the
    /// config file need not match OBS's own spelling of the scene, and the
    /// daemon matches them that way too.
    pub fn hides(&self, scene: &str) -> bool {
        self.hidden
            .iter()
            .any(|hidden| same_profile_name(hidden, scene))
    }
}

/// What a save of the editor's profile sends to the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneProfileSave {
    pub name: String,
    pub hidden: Vec<String>,
    /// The profile the editor was opened on; a different `name` is a rename.
    pub editing: Option<String>,
}

impl SceneProfileEditor {
    /// Open on the picker, with the cursor on the profile the user is most
    /// likely to be here about.
    ///
    /// Row 0 makes a *new* profile, so opening there left every key the footer
    /// advertises — `a` activate, `d` delete, Enter edit — with no profile to
    /// act on, and each of them did nothing at all. Starting on the switched-on
    /// profile (or, when none is switched on, on the first one defined) means
    /// the advertised keys work on the row the editor opens on; row 0 is one
    /// `k` away.
    pub fn open(catalog: &SceneCatalog) -> Self {
        // Row n of the profile list is picker row n + 1; row 0 is the only row
        // left to open on when the config defines no profiles at all.
        let row = match (catalog.active_index(), catalog.profiles.is_empty()) {
            (Some(index), _) => index + 1,
            (None, false) => 1,
            (None, true) => 0,
        };
        let mut editor = Self::default();
        editor.cursor_to(row, catalog);
        editor
    }

    pub fn stage(&self) -> SceneProfileStage {
        self.stage
    }

    /// The name typed so far.
    pub fn name(&self) -> &str {
        &self.name.value
    }

    /// The profile being edited, or `None` for one that does not exist yet.
    pub fn editing(&self) -> Option<&str> {
        self.editing.as_deref()
    }

    /// Scene names this profile hides, as OBS spells them.
    pub fn hidden(&self) -> &BTreeSet<String> {
        &self.hidden
    }

    /// What a save would send, or `None` while the profile has no name yet —
    /// every profile made from row 0 that was `Esc`aped out of naming.
    pub fn save_request(&self) -> Option<SceneProfileSave> {
        if self.name.value.trim().is_empty() {
            return None;
        }
        Some(SceneProfileSave {
            name: self.name.value.clone(),
            hidden: self.hidden.iter().cloned().collect(),
            editing: self.editing.clone(),
        })
    }

    /// The profile a delete is waiting to be confirmed for, or `None` when no
    /// delete has been asked for. The widget reads this to draw the prompt and
    /// the key handler reads it to know that the picker's keys mean something
    /// else for one keystroke.
    pub fn pending_delete(&self) -> Option<&str> {
        self.pending_delete.as_deref()
    }

    /// `d` on the picker: arm the delete for the profile under the cursor and
    /// answer with its name, or `None` when the cursor is on the row that
    /// names no profile.
    ///
    /// Nothing is sent here. The delete leaves the config file with one fewer
    /// profile and no backup to restore it from, so it waits for a second,
    /// deliberate keystroke.
    pub fn request_delete(&mut self, catalog: &SceneCatalog) -> Option<String> {
        let name = self.selected_profile(catalog)?.name.clone();
        self.pending_delete = Some(name.clone());
        Some(name)
    }

    /// `y` on the confirmation: hand the name back and disarm, so the caller
    /// can send the delete.
    ///
    /// The name is the one that was armed rather than whatever the cursor is
    /// on now. A snapshot landing between the `d` and the `y` can move the
    /// rows, and the profile the user read in the prompt is the only one they
    /// agreed to lose.
    pub fn confirm_delete(&mut self) -> Option<String> {
        self.pending_delete.take()
    }

    /// Disarm a delete without sending it: `n`, `Esc`, or anything that moves
    /// the cursor off the row the prompt named.
    pub fn cancel_delete(&mut self) {
        self.pending_delete = None;
    }

    /// The cursor of whichever stage is up.
    pub(crate) fn cursor(&self) -> usize {
        match self.stage {
            SceneProfileStage::Picker => self.picker_cursor,
            SceneProfileStage::Scenes | SceneProfileStage::Naming => self.scene_cursor,
        }
    }

    /// Put the cursor of whichever stage is up on `index`, clamped to that
    /// stage's list. The one place either cursor is assigned.
    pub(crate) fn cursor_to(&mut self, index: usize, catalog: &SceneCatalog) {
        let clamped = index.min(self.row_count(catalog).saturating_sub(1));
        // Moving the cursor answers a pending delete with "no". The prompt
        // names one profile, and once the cursor has left its row the prompt
        // would be asking about a profile that is no longer the one the user
        // is looking at.
        self.pending_delete = None;
        match self.stage {
            SceneProfileStage::Picker => self.picker_cursor = clamped,
            SceneProfileStage::Scenes | SceneProfileStage::Naming => self.scene_cursor = clamped,
        }
    }

    /// Re-clamp after the catalog changed under the open editor.
    ///
    /// The cursors are otherwise only moved by transitions, which is fine
    /// while the editor is the only thing changing — but the daemon keeps
    /// pushing snapshots while the modal is open, and one that drops a scene
    /// (or a profile edited from the CLI) leaves the cursor past the end of
    /// the shortened list. No row would be highlighted and `t` would do
    /// nothing until the user pressed `j`.
    pub(crate) fn reclamp(&mut self, catalog: &SceneCatalog) {
        self.cursor_to(self.cursor(), catalog);
    }

    /// Move the cursor of the current stage up by `rows`, the typed count
    /// prefix for `k`.
    pub fn nav_up(&mut self, rows: usize, catalog: &SceneCatalog) {
        self.cursor_to(self.cursor().saturating_sub(rows), catalog);
    }

    /// Move the cursor of the current stage down by `rows`, the typed count
    /// prefix for `j`.
    pub fn nav_down(&mut self, rows: usize, catalog: &SceneCatalog) {
        self.cursor_to(self.cursor().saturating_add(rows), catalog);
    }

    /// Enter on the picker: row 0 starts a new scene profile, row n edits the
    /// one it names.
    pub fn confirm_picker(&mut self, catalog: &SceneCatalog) {
        if self.stage != SceneProfileStage::Picker {
            return;
        }
        let chosen = match self.picker_cursor {
            0 => None,
            _ => match self.selected_profile(catalog) {
                Some(profile) => Some(profile.clone()),
                // The picker is drawn from the snapshot, so a row that is no
                // longer there means a new snapshot landed between the draw
                // and the keypress. Doing nothing beats editing whichever
                // profile happens to have slid into that row.
                None => return,
            },
        };

        let (hidden, name, editing, stage) = match chosen {
            Some(profile) => (
                profile.hidden.iter().cloned().collect(),
                profile.name.clone(),
                Some(profile.name),
                SceneProfileStage::Scenes,
            ),
            // A new profile starts from what the user is already looking at,
            // so saving one straight away cannot silently reveal every scene
            // the config hides today.
            None => (
                catalog
                    .scenes
                    .iter()
                    .filter(|scene| scene.hidden)
                    .map(|scene| scene.name.clone())
                    .collect(),
                String::new(),
                None,
                SceneProfileStage::Naming,
            ),
        };

        self.hidden = hidden;
        self.name_before_edit = name.clone();
        self.name = TextField { value: name };
        self.editing = editing;
        self.stage = stage;
        self.cursor_to(0, catalog);
    }

    /// `t` on the scene stage: hide the scene under the cursor, or reveal it
    /// if this profile already hides it.
    pub fn toggle_hidden(&mut self, catalog: &SceneCatalog) {
        if self.stage != SceneProfileStage::Scenes {
            return;
        }
        let cursor = self.scene_cursor;
        // Past the last scene are the rows for names the profile hides that
        // OBS has nothing to match — toggling one of those is the only way to
        // get the entry out of the config file.
        let name = match catalog.scenes.get(cursor) {
            Some(scene) => scene.name.clone(),
            None => match cursor
                .checked_sub(catalog.scenes.len())
                .and_then(|stale| self.stale_hidden(catalog).get(stale).copied())
            {
                Some(name) => name.to_string(),
                None => return,
            },
        };

        // Removal goes by the stored spelling, which came from the config
        // file and need not match OBS's, so a toggle cannot leave the same
        // scene listed twice under two casings.
        match self
            .hidden
            .iter()
            .find(|hidden| same_profile_name(hidden, &name))
            .cloned()
        {
            Some(stored) => {
                self.hidden.remove(&stored);
            }
            None => {
                self.hidden.insert(name);
            }
        }
        // Dropping the last entry that named a scene OBS no longer has takes
        // its row with it, and the cursor may have been the row that went.
        self.reclamp(catalog);
    }

    /// Esc on the scene stage: back to the picker, keeping the editor open.
    pub fn back(&mut self, catalog: &SceneCatalog) {
        if self.stage != SceneProfileStage::Scenes {
            return;
        }
        self.stage = SceneProfileStage::Picker;
        self.cursor_to(self.picker_cursor, catalog);
    }
}
