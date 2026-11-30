//! The scene-profile catalog rules, as edits on the `Config` aggregate.
//!
//! Pure: each edit changes the in-memory config and reports what it did.
//! The daemon applies them through the config store's one read-modify-write
//! path, so the rules are tested here without any I/O.

use crate::config::model::{Config, SceneProfileConfig};
use crate::domain::scene_profiles::{MAX_SCENE_PROFILES, same_profile_name};
use crate::error::{ObsctlError, Result};

/// What a save did besides writing the profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SaveOutcome {
    /// The profile did not exist before.
    pub created: bool,
    /// An existing profile now answers to a different name.
    pub renamed: bool,
}

/// What a delete removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteOutcome {
    /// The stored spelling of the removed profile's name.
    pub deleted_name: String,
    /// The removed profile was the active one, so filtering is off now.
    pub deactivated: bool,
}

impl Config {
    /// The scene profile `target` names, matched the way the daemon matches
    /// profile names.
    pub fn find_scene_profile(&self, target: &str) -> Option<&SceneProfileConfig> {
        self.scene_profiles
            .iter()
            .find(|profile| same_profile_name(&profile.name, target))
    }

    /// Where the scene profile `target` names sits in `scene_profiles`.
    pub fn scene_profile_position(&self, target: &str) -> Option<usize> {
        self.scene_profiles
            .iter()
            .position(|profile| same_profile_name(&profile.name, target))
    }

    /// Switch on the profile `target` names, storing its own spelling, and
    /// hand back the profile.
    pub fn activate_scene_profile(&mut self, target: &str) -> Result<SceneProfileConfig> {
        // The stored spelling, not the caller's: the config file should keep
        // naming the profile the way it names it in the `scene_profiles` list.
        let profile = self
            .find_scene_profile(target)
            .cloned()
            .ok_or_else(|| scene_profile_not_found(target))?;
        self.active_scene_profile = Some(profile.name.clone());
        Ok(profile)
    }

    /// Switch scene-profile filtering off. Clearing when nothing is active is
    /// not an error: the caller asked for a state, and that state is reached.
    pub fn clear_scene_profile(&mut self) {
        self.active_scene_profile = None;
    }

    /// Create a scene profile, replace one that already exists, or rename the
    /// one `rename_from` names.
    ///
    /// A rename moves the entry where it stands, keeping its place in the list
    /// and its hold on `active_scene_profile`. Saving otherwise never changes
    /// which profile is active.
    pub fn save_scene_profile(
        &mut self,
        name: &str,
        hidden: Vec<String>,
        rename_from: Option<&str>,
    ) -> Result<SaveOutcome> {
        // The entry being replaced, when the caller named one, and the entry
        // the new name would land on. A rename is interesting only when those
        // are two different entries. A create past the cap is the one case
        // that would make the published snapshot larger than one IPC frame.
        let replacing = rename_from.and_then(|previous| self.scene_profile_position(previous));
        let by_name = self.scene_profile_position(name);
        if replacing.is_none()
            && by_name.is_none()
            && self.scene_profiles.len() >= MAX_SCENE_PROFILES
        {
            return Err(scene_profile_cap_reached());
        }
        let profile = SceneProfileConfig {
            name: name.to_string(),
            hidden,
        };

        let mut outcome = SaveOutcome::default();
        match (replacing, by_name) {
            // Renaming onto a name a *different* profile answers to would
            // destroy that profile: this save would overwrite it, and the
            // entry being renamed away from would go too. Two profiles
            // collapsing into one is not something a user can undo — the edit
            // writes no backup — so it is refused rather than done quietly.
            (Some(from), Some(other)) if from != other => {
                return Err(scene_profile_name_taken(name));
            }
            (Some(from), _) => {
                let previous = self.scene_profiles[from].name.clone();
                outcome.renamed = !same_profile_name(&previous, name);
                let was_active = self.is_active_scene_profile(&previous);
                self.scene_profiles[from] = profile;
                // `active_scene_profile` points by name, so renaming the
                // profile in effect has to move the pointer with it or the
                // config would name a profile that is no longer there.
                if was_active {
                    self.active_scene_profile = Some(name.to_string());
                }
            }
            // Not a rename: create, or replace whole a profile of the same
            // name — spelling included, since the name the caller just gave
            // is the one they meant even when it differs only in case.
            (None, Some(index)) => self.scene_profiles[index] = profile,
            (None, None) => {
                outcome.created = true;
                self.scene_profiles.push(profile);
            }
        }
        Ok(outcome)
    }

    /// Remove the scene profile `target` names. Deleting the active one also
    /// switches it off, so `active_scene_profile` never names a profile that
    /// is gone.
    pub fn delete_scene_profile(&mut self, target: &str) -> Result<DeleteOutcome> {
        let index = self
            .scene_profile_position(target)
            .ok_or_else(|| scene_profile_not_found(target))?;
        let removed = self.scene_profiles.remove(index);
        let deactivated = self.is_active_scene_profile(&removed.name);
        if deactivated {
            self.active_scene_profile = None;
        }
        Ok(DeleteOutcome {
            deleted_name: removed.name,
            deactivated,
        })
    }

    /// Whether `name` is the profile `active_scene_profile` points at.
    pub fn is_active_scene_profile(&self, name: &str) -> bool {
        self.active_scene_profile
            .as_deref()
            .is_some_and(|active| same_profile_name(active, name))
    }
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

/// Adding a profile past the scene-profile cap.
///
/// `CommandParseError` rather than a new variant: the save payload is how a
/// client asks for the extra profile, and that error already maps to a public
/// code. Loading a file that is already over the cap warns instead, so an
/// existing config still starts.
fn scene_profile_cap_reached() -> ObsctlError {
    ObsctlError::CommandParseError(
        rust_i18n::t!(
            "config.scene_profiles.cap_reached",
            max = MAX_SCENE_PROFILES.to_string()
        )
        .into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::scene_profiles::MAX_SCENE_PROFILES;
    use crate::error::ObsctlError;

    fn config_with(profiles: &[&str], active: Option<&str>) -> Config {
        Config {
            scene_profiles: profiles
                .iter()
                .map(|name| SceneProfileConfig {
                    name: name.to_string(),
                    hidden: vec![format!("{name} BG")],
                })
                .collect(),
            active_scene_profile: active.map(str::to_string),
            ..Config::default()
        }
    }

    fn names(config: &Config) -> Vec<&str> {
        config
            .scene_profiles
            .iter()
            .map(|profile| profile.name.as_str())
            .collect()
    }

    #[test]
    fn activating_stores_the_configured_spelling() {
        let mut config = config_with(&["Streaming"], None);
        let profile = config.activate_scene_profile("STREAMING").unwrap();
        assert_eq!(profile.name, "Streaming");
        assert_eq!(config.active_scene_profile.as_deref(), Some("Streaming"));
    }

    #[test]
    fn activating_an_unknown_profile_is_refused() {
        let mut config = config_with(&["Streaming"], None);
        let err = config.activate_scene_profile("night").unwrap_err();
        assert_eq!(
            err.to_string(),
            "config invalid: scene profile not found: night"
        );
        assert_eq!(config.active_scene_profile, None);
    }

    #[test]
    fn saving_a_new_name_creates_and_an_existing_one_replaces() {
        let mut config = config_with(&["a"], None);
        let created = config.save_scene_profile("b", vec![], None).unwrap();
        assert_eq!(
            created,
            SaveOutcome {
                created: true,
                renamed: false
            }
        );
        let replaced = config
            .save_scene_profile("A", vec!["x".into()], None)
            .unwrap();
        assert_eq!(replaced, SaveOutcome::default());
        assert_eq!(names(&config), ["A", "b"]);
        assert_eq!(config.scene_profiles[0].hidden, ["x"]);
    }

    #[test]
    fn renaming_the_active_profile_moves_it_in_place_and_keeps_it_active() {
        let mut config = config_with(&["a", "b", "c"], Some("b"));
        let outcome = config
            .save_scene_profile("night", vec![], Some("b"))
            .unwrap();
        assert_eq!(
            outcome,
            SaveOutcome {
                created: false,
                renamed: true
            }
        );
        assert_eq!(names(&config), ["a", "night", "c"]);
        assert_eq!(config.active_scene_profile.as_deref(), Some("night"));
    }

    #[test]
    fn renaming_onto_another_profile_is_refused_and_changes_nothing() {
        let mut config = config_with(&["a", "b"], None);
        let before = config.clone();
        let err = config
            .save_scene_profile("b", vec![], Some("a"))
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "config invalid: scene profile already exists: b"
        );
        assert_eq!(names(&config), names(&before));
    }

    #[test]
    fn deleting_the_active_profile_switches_filtering_off() {
        let mut config = config_with(&["a", "b"], Some("B"));
        let outcome = config.delete_scene_profile("b").unwrap();
        assert_eq!(
            outcome,
            DeleteOutcome {
                deleted_name: "b".into(),
                deactivated: true
            }
        );
        assert_eq!(config.active_scene_profile, None);
        assert!(config.delete_scene_profile("b").is_err());
    }

    #[test]
    fn creating_past_the_profile_cap_is_a_command_parse_error() {
        let names: Vec<String> = (0..MAX_SCENE_PROFILES)
            .map(|index| format!("p{index}"))
            .collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut config = config_with(&refs, None);
        let err = config
            .save_scene_profile("extra", vec![], None)
            .unwrap_err();
        assert!(matches!(err, ObsctlError::CommandParseError(_)), "{err}");
        assert!(err.to_string().contains(&MAX_SCENE_PROFILES.to_string()));
        assert_eq!(config.scene_profiles.len(), MAX_SCENE_PROFILES);
    }

    #[test]
    fn replacing_or_renaming_at_the_profile_cap_still_succeeds() {
        let names: Vec<String> = (0..MAX_SCENE_PROFILES)
            .map(|index| format!("p{index}"))
            .collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut config = config_with(&refs, Some("p0"));
        config
            .save_scene_profile("p0", vec!["x".into()], None)
            .unwrap();
        let renamed = config
            .save_scene_profile("renamed", vec![], Some("p0"))
            .unwrap();
        assert!(renamed.renamed);
        assert_eq!(config.scene_profiles.len(), MAX_SCENE_PROFILES);
        assert_eq!(config.active_scene_profile.as_deref(), Some("renamed"));
    }
}
