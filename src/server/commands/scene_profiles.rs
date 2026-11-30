//! The scene-profile commands: decode the arguments, apply the catalog edit
//! on `Config` (see `config::scene_profile_edits`), and build the reply.

use serde_json::Value;
use tracing::info;

use super::CommandExecutor;
use super::reply::message_reply;
use super::reply::serialize_result;
use crate::config::model::{Config, SceneProfileConfig};
use crate::config::scene_profile_edits::DeleteOutcome;
use crate::domain::scene_profiles::count_scenes_hidden;
use crate::error::Result;
use crate::ipc::protocol::{
    DeleteSceneProfileResult, RENAME_FROM, SaveSceneProfileResult, SceneProfileEntry,
    SceneProfileListing, SetSceneProfileResult, reply_action,
};
use crate::server::commands::args::{optional_string, required_string, required_string_array};
use crate::server::shared::config_store::Edited;
use crate::snapshot::ObsSnapshot;

impl CommandExecutor {
    /// Apply a scene-profile edit through the config store's one
    /// read-modify-write path, and log what validation warned about.
    async fn edit_config_file<F, T>(&self, edit: F) -> Result<Edited<T>>
    where
        F: FnOnce(&mut Config) -> Result<T>,
    {
        let edited = self
            .config
            .edit(
                &self.state,
                "scene profiles require a config file path",
                edit,
            )
            .await?;
        self.log_config_warnings(&edited.warnings, "after scene profile change");
        Ok(edited)
    }

    /// Switch a scene profile on. The per-scene `hidden` flags stop deciding
    /// anything until it is switched off again.
    pub(super) async fn cmd_set_scene_profile(&self, args: &Value) -> Result<Value> {
        let target = required_string(args, "target")?;

        let Edited {
            warnings,
            outcome:
                SceneProfileConfig {
                    name,
                    hidden: listed,
                },
            ..
        } = self
            .edit_config_file(|config| config.activate_scene_profile(&target))
            .await?;

        // The scenes that will really disappear, not the entries the file
        // lists — see [`scenes_hidden_by`].
        let hidden = self
            .state
            .read(|snapshot| scenes_hidden_by(snapshot, &listed))
            .await;
        info!("Scene profile set to: {name}");
        let message = format!("scene profile set: {name}");

        serialize_result(
            SetSceneProfileResult {
                message,
                action: reply_action::SCENE_PROFILE_SET.to_string(),
                target: Some(name),
                hidden,
                listed: listed.len(),
                warnings: Self::warning_messages(&warnings),
            },
            "scene profile set result",
        )
    }

    /// Switch off whatever scene profile is active, handing the per-scene
    /// `hidden` flags back their say. Clearing when nothing is active is not
    /// an error — the caller asked for a state, and that state is reached.
    pub(super) async fn cmd_clear_scene_profile(&self) -> Result<Value> {
        self.edit_config_file(|config| {
            config.clear_scene_profile();
            Ok(())
        })
        .await?;

        info!("Scene profile cleared");
        message_reply(
            reply_action::SCENE_PROFILE_CLEARED,
            "scene profile cleared",
            None,
        )
    }

    /// Create a scene profile, replace one that already exists, or rename one.
    ///
    /// `rename_from` is what makes the third of those possible in a single
    /// command. Without it a client renaming a profile had to save under the
    /// new name and then delete the old one, which rewrote the config file
    /// twice and — because deleting the active profile switches it off, which
    /// is the right thing for a delete the user actually asked for — silently
    /// stopped hiding any scenes whenever the profile being renamed was the
    /// one in effect. With it the entry is moved where it stands, keeping its
    /// place in the list and, below, its hold on `active_scene_profile`.
    ///
    /// Saving otherwise never changes which profile is active: the TUI's
    /// editor lets a user work on a profile they are not currently using, and
    /// having the save switch the scene list out from under them would be a
    /// surprise.
    pub(super) async fn cmd_save_scene_profile(&self, args: &Value) -> Result<Value> {
        let name = required_string(args, "target")?;
        let hidden = required_string_array(args, "hidden")?;
        let rename_from = optional_string(args, RENAME_FROM)?;

        let Edited {
            config,
            warnings,
            outcome,
        } = self
            .edit_config_file(|config| {
                config.save_scene_profile(&name, hidden.clone(), rename_from.as_deref())
            })
            .await?;

        // Whether the profile just written is the one in effect. A save never
        // switches a profile on, but it can very much change what a profile
        // that is *already* on hides — the projection above re-resolved the
        // scene list from it before this line ran — so a client that told the
        // user "the active profile is unchanged" while the dashboard visibly
        // lost rows would be describing the wrong event. Answered from the
        // config the edit produced rather than from the caller's idea of what
        // was active, which the same edit may have just moved (a rename of the
        // active profile carries `active_scene_profile` with it).
        let active = config.is_active_scene_profile(&name);
        // The scenes that will really disappear, not the entries the file
        // lists — see [`scenes_hidden_by`].
        let effective = self
            .state
            .read(|snapshot| scenes_hidden_by(snapshot, &hidden))
            .await;

        info!("Scene profile saved: {name}");
        let message = format!("scene profile saved: {name}");
        serialize_result(
            SaveSceneProfileResult {
                message,
                action: reply_action::SCENE_PROFILE_SAVED.to_string(),
                target: Some(name),
                hidden: effective,
                listed: hidden.len(),
                created: outcome.created,
                renamed: outcome.renamed,
                active,
                warnings: Self::warning_messages(&warnings),
            },
            "scene profile save result",
        )
    }

    /// Remove a scene profile.
    ///
    /// Deleting the active one also switches it off. Leaving
    /// `active_scene_profile` pointing at a profile that no longer exists
    /// would make every later validation report a warning about a mistake the
    /// user never made.
    pub(super) async fn cmd_delete_scene_profile(&self, args: &Value) -> Result<Value> {
        let target = required_string(args, "target")?;

        let DeleteOutcome {
            deleted_name,
            deactivated,
        } = self
            .edit_config_file(|config| config.delete_scene_profile(&target))
            .await?
            .outcome;

        info!("Scene profile deleted: {deleted_name}");
        let message = format!("scene profile deleted: {deleted_name}");
        serialize_result(
            DeleteSceneProfileResult {
                message,
                action: reply_action::SCENE_PROFILE_DELETED.to_string(),
                target: Some(deleted_name),
                deactivated,
            },
            "scene profile delete result",
        )
    }

    /// What scene profiles the daemon is holding, and which one is on.
    ///
    /// Answered from memory. Unlike the four commands above this one changes
    /// nothing, so it neither reads the file nor takes the file lock — a
    /// listing must not queue behind a save that is part-way through writing.
    pub(super) async fn cmd_list_scene_profiles(&self) -> Result<Value> {
        let config = self.config.current().await;
        let active = config.active_scene_profile().map(|p| p.name.clone());
        let profiles: Vec<SceneProfileEntry> = config
            .scene_profiles
            .iter()
            .map(|profile| SceneProfileEntry {
                name: profile.name.clone(),
                hidden: profile.hidden.clone(),
            })
            .collect();
        drop(config);

        serialize_result(
            SceneProfileListing { active, profiles },
            "scene profile listing",
        )
    }
}

pub(super) fn scenes_hidden_by(snapshot: &ObsSnapshot, hidden: &[String]) -> usize {
    if snapshot.scenes.is_empty() {
        return hidden.len();
    }
    count_scenes_hidden(
        snapshot.scenes.iter().map(|scene| scene.name.as_str()),
        hidden,
    )
}

#[cfg(test)]
mod tests {

    // --- the daemon's hidden count (the TUI picker uses the same rule) ---

    use super::scenes_hidden_by;
    use crate::snapshot::{ObsSnapshot, SceneState};

    fn snapshot_with_scenes(names: &[&str]) -> ObsSnapshot {
        ObsSnapshot {
            scenes: names
                .iter()
                .map(|name| SceneState {
                    name: name.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..ObsSnapshot::default()
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn daemon_counts_a_scene_listed_under_two_spellings_once() {
        let snapshot = snapshot_with_scenes(&["Main", "Live"]);
        assert_eq!(scenes_hidden_by(&snapshot, &names(&["Main", "main"])), 1);
    }

    #[test]
    fn daemon_matches_a_case_variant_spelling() {
        let snapshot = snapshot_with_scenes(&["Main", "Live"]);
        assert_eq!(scenes_hidden_by(&snapshot, &names(&["MAIN"])), 1);
    }

    #[test]
    fn daemon_falls_back_to_the_list_length_without_a_scene_list() {
        let snapshot = snapshot_with_scenes(&[]);
        assert_eq!(scenes_hidden_by(&snapshot, &names(&["Main", "main"])), 2);
    }
}
