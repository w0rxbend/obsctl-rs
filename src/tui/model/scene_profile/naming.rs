//! The naming stage: typing, accepting and abandoning a profile name.

use super::catalog::SceneCatalog;
use super::editor::{SceneProfileEditor, SceneProfileNameError, SceneProfileStage};
use crate::domain::names::checked_name;
use crate::domain::scene_profiles::same_profile_name;
use crate::tui::model::text_field::TextField;

impl SceneProfileEditor {
    /// `n` on the scene stage: start editing the name, remembering the one to
    /// put back if the edit is abandoned.
    pub fn begin_naming(&mut self) {
        if self.stage == SceneProfileStage::Scenes {
            self.name_before_edit = self.name.value.clone();
            self.stage = SceneProfileStage::Naming;
        }
    }

    /// Accept the typed name and go back to the scene list, or say why it was
    /// not accepted — in which case the editor stays on the naming stage with
    /// the name still there to be corrected. Off the naming stage there is
    /// no typed name to judge, so it does nothing.
    pub fn commit_name(&mut self, catalog: &SceneCatalog) -> Result<(), SceneProfileNameError> {
        if self.stage != SceneProfileStage::Naming {
            return Ok(());
        }
        let Ok(name) = checked_name(&self.name.value) else {
            return Err(SceneProfileNameError::Unusable);
        };

        // Compared the way the daemon compares profile names, and against the
        // profile this editor was opened on rather than against the name in
        // the field, so re-confirming a profile's own name is not mistaken
        // for a collision with itself.
        let taken = catalog.profiles.iter().any(|profile| {
            same_profile_name(&profile.name, &name)
                && !self
                    .editing
                    .as_deref()
                    .is_some_and(|opened_on| same_profile_name(opened_on, &profile.name))
        });
        if taken {
            return Err(SceneProfileNameError::Taken);
        }

        self.name = TextField { value: name };
        self.stage = SceneProfileStage::Scenes;
        Ok(())
    }

    /// Esc on the naming stage: put the previous name back and return to the
    /// scene list.
    pub fn cancel_name(&mut self) {
        if self.stage == SceneProfileStage::Naming {
            self.name = TextField {
                value: self.name_before_edit.clone(),
            };
            self.stage = SceneProfileStage::Scenes;
        }
    }

    /// Type into the name field. Inert on any other stage, so a stray key
    /// cannot rename a profile the user is only looking at.
    pub fn edit_name(&mut self, edit: impl FnOnce(&mut TextField)) {
        if self.stage == SceneProfileStage::Naming {
            edit(&mut self.name);
        }
    }
}
