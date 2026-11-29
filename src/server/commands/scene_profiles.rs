//! The scene-profile commands, and the rules for naming and counting profiles.

use serde_json::{Value, json};
use tracing::info;

use super::CommandExecutor;
use super::reply::serialize_result;
use crate::config::model::{Config, SceneProfileConfig};
use crate::config::schema::ValidationWarning;
use crate::domain::errors::ObsctlError;
use crate::domain::names::normalized_name;
use crate::domain::result::Result;
use crate::domain::scene_profiles::{ActiveSceneProfile, SceneVisibility};
use crate::ipc::protocol::{
    DeleteSceneProfileResult, RENAME_FROM, SaveSceneProfileResult, SceneProfileEntry,
    SceneProfileListing, SetSceneProfileResult,
};
use crate::obs::state::ObsSnapshot;
use crate::server::commands::args::{optional_string, required_string, required_string_array};

impl CommandExecutor {
    /// Apply a scene-profile edit through the config store's one
    /// read-modify-write path, and log what validation warned about.
    async fn edit_config_file<F>(&self, edit: F) -> Result<(Config, Vec<ValidationWarning>)>
    where
        F: FnOnce(&mut Config) -> Result<()>,
    {
        let (edited, warnings) = self
            .config
            .edit(
                &self.state,
                "scene profiles require a config file path",
                edit,
            )
            .await?;
        self.log_config_warnings(&warnings, "after scene profile change");
        Ok((edited, warnings))
    }

    /// Switch a scene profile on. The per-scene `hidden` flags stop deciding
    /// anything until it is switched off again.
    pub(super) async fn cmd_set_scene_profile(&self, args: &Value) -> Result<Value> {
        let target = required_string(args, "target")?;

        let mut name = String::new();
        let mut listed = Vec::new();
        let (_, warnings) = self
            .edit_config_file(|config| {
                // The stored spelling, not the caller's: the config file
                // should keep naming the profile the way it names it in the
                // `scene_profiles` list above.
                let profile = find_scene_profile(config, &target)
                    .ok_or_else(|| scene_profile_not_found(&target))?;
                name = profile.name.clone();
                listed = profile.hidden.clone();
                config.active_scene_profile = Some(name.clone());
                Ok(())
            })
            .await?;

        // The scenes that will really disappear, not the entries the file
        // lists — see [`scenes_hidden_by`].
        let hidden = scenes_hidden_by(&self.state.snapshot().await, &listed);
        info!("Scene profile set to: {name}");

        serialize_result(
            SetSceneProfileResult {
                message: format!("scene profile set: {name}"),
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
            config.active_scene_profile = None;
            Ok(())
        })
        .await?;

        info!("Scene profile cleared");
        Ok(json!({ "message": "scene profile cleared" }))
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

        let mut created = false;
        let mut renamed = false;
        let (config, warnings) = self
            .edit_config_file(|config| {
                let profile = SceneProfileConfig {
                    name: name.clone(),
                    hidden: hidden.clone(),
                };
                // The entry being replaced, when the caller named one, and the
                // entry the new name would land on. A rename is interesting
                // only when those are two different entries.
                let replacing = rename_from
                    .as_deref()
                    .and_then(|previous| scene_profile_position(config, previous));
                let by_name = scene_profile_position(config, &name);

                match (replacing, by_name) {
                    // Renaming onto a name a *different* profile answers to
                    // would destroy that profile: this save would overwrite
                    // it, and the entry being renamed away from would go too.
                    // Two profiles collapsing into one is not something a user
                    // can undo — `edit_config_file` writes no backup — so it
                    // is refused rather than done quietly.
                    (Some(from), Some(other)) if from != other => {
                        return Err(scene_profile_name_taken(&name));
                    }
                    (Some(from), _) => {
                        let previous = config.scene_profiles[from].name.clone();
                        renamed = !same_scene_profile_name(&previous, &name);
                        let was_active = config
                            .active_scene_profile
                            .as_deref()
                            .is_some_and(|active| same_scene_profile_name(active, &previous));
                        config.scene_profiles[from] = profile;
                        // `active_scene_profile` points by name, so renaming
                        // the profile in effect has to move the pointer with
                        // it or the config would name a profile that is no
                        // longer there.
                        if was_active {
                            config.active_scene_profile = Some(name.clone());
                        }
                    }
                    // Not a rename: create, or replace whole a profile of the
                    // same name — spelling included, since the name the caller
                    // just gave is the one they meant even when it differs
                    // from the stored one only in case.
                    (None, Some(index)) => config.scene_profiles[index] = profile,
                    (None, None) => {
                        created = true;
                        config.scene_profiles.push(profile);
                    }
                }
                Ok(())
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
        let active = config
            .active_scene_profile
            .as_deref()
            .is_some_and(|active| same_scene_profile_name(active, &name));
        // The scenes that will really disappear, not the entries the file
        // lists — see [`scenes_hidden_by`].
        let effective = scenes_hidden_by(&self.state.snapshot().await, &hidden);

        info!("Scene profile saved: {name}");
        serialize_result(
            SaveSceneProfileResult {
                message: format!("scene profile saved: {name}"),
                hidden: effective,
                listed: hidden.len(),
                created,
                renamed,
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

        let mut deleted_name = String::new();
        let mut deactivated = false;
        self.edit_config_file(|config| {
            let index = scene_profile_position(config, &target)
                .ok_or_else(|| scene_profile_not_found(&target))?;
            let removed = config.scene_profiles.remove(index);
            deleted_name = removed.name.clone();

            let was_active = config
                .active_scene_profile
                .as_deref()
                .is_some_and(|active| same_scene_profile_name(active, &removed.name));
            if was_active {
                config.active_scene_profile = None;
                deactivated = true;
            }
            Ok(())
        })
        .await?;

        info!("Scene profile deleted: {deleted_name}");
        serialize_result(
            DeleteSceneProfileResult {
                message: format!("scene profile deleted: {deleted_name}"),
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
    let visibility =
        SceneVisibility::resolve(std::iter::empty(), ActiveSceneProfile::Named(hidden));
    snapshot
        .scenes
        .iter()
        .filter(|scene| visibility.is_hidden(&scene.name))
        .count()
}

/// Whether two spellings name the same scene profile.
///
/// Case- and whitespace-insensitive, the same rule
/// [`Config::active_scene_profile`] matches by, so `obsctl scene-profile
/// STREAMING` finds the profile the user wrote as `streaming`. A name that is
/// not usable at all matches nothing, including another unusable one.
fn same_scene_profile_name(left: &str, right: &str) -> bool {
    match (normalized_name(left), normalized_name(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// The scene profile in `config` that `target` names.
fn find_scene_profile<'a>(config: &'a Config, target: &str) -> Option<&'a SceneProfileConfig> {
    config
        .scene_profiles
        .iter()
        .find(|profile| same_scene_profile_name(&profile.name, target))
}

/// Where the scene profile `target` names sits in `config.scene_profiles`.
fn scene_profile_position(config: &Config, target: &str) -> Option<usize> {
    config
        .scene_profiles
        .iter()
        .position(|profile| same_scene_profile_name(&profile.name, target))
}

/// A scene profile the config does not define.
///
/// `ConfigInvalid` rather than a new error variant: the config file is the
/// only place scene profiles exist, so "there is no such profile" is a
/// statement about the config. A truthful new variant would mean a new public
/// error code, a new CLI exit code and a new README row for a case the
/// existing taxonomy already describes.
fn scene_profile_not_found(target: &str) -> ObsctlError {
    ObsctlError::ConfigInvalid(format!("scene profile not found: {target}"))
}

/// A rename that would land on a name another scene profile already answers
/// to. `ConfigInvalid` for the same reason as above: it is a statement about
/// what the config file already contains.
fn scene_profile_name_taken(name: &str) -> ObsctlError {
    ObsctlError::ConfigInvalid(format!("scene profile already exists: {name}"))
}

#[cfg(test)]
mod tests {

    // --- the daemon's hidden count, pinned beside the TUI's (T-012) ---
    //
    // The daemon counts *scenes* a profile hides; the TUI picker counts
    // *entries* that match a scene (`tui::model::scenes_matching`). The two
    // disagree when one scene is listed under two spellings.

    use super::scenes_hidden_by;
    use crate::obs::state::{ObsSnapshot, SceneState};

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
