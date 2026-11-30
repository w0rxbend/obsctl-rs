//! The daemon's config: the in-memory copy, the file it came from, and the
//! one way to change either.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::{Mutex, MutexGuard};
use tracing::warn;

use crate::config::store;
use crate::config::{
    loader::load_with_warnings,
    model::Config,
    schema::{ValidationWarning, validate},
    writer::write_atomic,
};
use crate::error::{ObsctlError, Result};
use crate::server::state::{ConfigProjection, StateStore};
use crate::support::fs::ExclusiveLock;

/// The config the daemon runs on and the file it is read from and written to.
///
/// Every command that rewrites the file is one read-modify-write: read the
/// file, change it, write it, and swap the in-memory copy. Two of those must
/// not interleave, so they hold the file lock throughout. The lock order is
/// file before config, never the other way round, and it is enforced here by
/// construction: reading a write base and installing a config both take the
/// [`FileLock`] token that only [`ConfigStore::lock_file`] hands out.
pub struct ConfigStore {
    config: Arc<Mutex<Config>>,
    path: Option<PathBuf>,
    /// Guards the file on disk, which Rust cannot hand out a reference to,
    /// hence `()`.
    file: Mutex<()>,
}

/// Proof that the caller holds the config file lock: the in-process mutex
/// and, when there is a config file, the cross-process lock beside it
/// (`config::store`), so another holder of that lock cannot interleave with a
/// daemon edit.
pub struct FileLock<'a> {
    _guard: MutexGuard<'a, ()>,
    _cross_process: Option<ExclusiveLock>,
}

/// The config a command about to rewrite the config file starts from, and why
/// it might not be the one on disk.
pub struct ConfigWriteBase {
    pub config: Config,
    /// `None` when the file was read. Otherwise why it was not, so the caller
    /// can say the write was built from a possibly-stale in-memory copy.
    pub error: Option<String>,
    /// Whether the reason was that there is no file there yet, as opposed to
    /// one that is there but unusable. `dump-config` treats the two the same;
    /// [`ConfigStore::edit`] does not, because only one of them means a write
    /// would destroy something.
    pub missing: bool,
}

impl ConfigStore {
    /// `config` is shared with the supervisor, which reads the connection and
    /// reconnect settings from it.
    pub fn new(config: Arc<Mutex<Config>>, path: Option<PathBuf>) -> Self {
        Self {
            config,
            path,
            file: Mutex::new(()),
        }
    }

    /// A copy of the config the daemon is running on.
    pub async fn current(&self) -> Config {
        self.config.lock().await.clone()
    }

    /// The config file, or `ConfigInvalid(missing_message)` when the daemon
    /// was started without one.
    pub fn require_path(&self, missing_message: &str) -> Result<&Path> {
        self.path
            .as_deref()
            .ok_or_else(|| ObsctlError::ConfigInvalid(missing_message.to_string()))
    }

    /// Start a read-modify-write of the config file.
    ///
    /// The in-process mutex is taken first, so at most one task per daemon
    /// waits on the cross-process lock, and it waits on a blocking thread.
    pub async fn lock_file(&self) -> Result<FileLock<'_>> {
        let guard = self.file.lock().await;
        let cross_process = match self.path.clone() {
            Some(path) => Some(
                tokio::task::spawn_blocking(move || store::lock_config_file(&path))
                    .await
                    .map_err(|error| ObsctlError::Io(std::io::Error::other(error)))??,
            ),
            None => None,
        };
        Ok(FileLock {
            _guard: guard,
            _cross_process: cross_process,
        })
    }

    /// Choose the config that a command rewriting the config file should build
    /// on: the file, not the in-memory copy. See [`config_write_base`].
    pub async fn write_base(&self, _file: &FileLock<'_>, path: &Path) -> ConfigWriteBase {
        let in_memory = self.current().await;
        config_write_base(path, &in_memory)
    }

    /// Make `config` the one the daemon runs on, and re-project it into the
    /// snapshot so aliases, hidden flags and scene profiles reach clients;
    /// `merge_config` broadcasts the result.
    pub async fn install(&self, _file: &FileLock<'_>, config: Config, state: &StateStore) {
        let projection = ConfigProjection::from_config(&config);
        *self.config.lock().await = config;
        state.merge_config(&projection).await;
    }

    /// Read the config file again and install it.
    pub async fn reload(&self, state: &StateStore) -> Result<Vec<ValidationWarning>> {
        let path = self.require_path("no config path configured for reload")?;
        // The same lock a dump takes: a reload reads the file, so it must not
        // read it while a dump is part-way through replacing it.
        let file = self.lock_file().await?;
        let (new_config, warnings) = load_with_warnings(path)?;
        self.install(&file, new_config, state).await;
        Ok(warnings)
    }

    /// Read the config file, apply `edit`, validate the result, write it back,
    /// and make the daemon and every subscriber agree with what is now on disk.
    ///
    /// The ordering is the whole point. Nothing is applied in memory until the
    /// file has been written, so a rejected edit or a failed write leaves the
    /// daemon holding exactly what the file still says instead of the two
    /// disagreeing until the next reload.
    ///
    /// There is deliberately no `.bak` copy. Backups belong to `dump-config`,
    /// which rewrites the whole file from what OBS reports; an edit changes a
    /// section or two, and writing a backup for each one would litter the
    /// config directory as fast as the user presses save. That is also why a
    /// file that cannot be read is refused below instead of being written
    /// over: with no backup, there would be nothing to restore from.
    ///
    /// Like `dump-config`, this rewrites the file from the parsed model, so
    /// comments and key ordering in a hand-written config do not survive it.
    pub async fn edit<F, T>(
        &self,
        state: &StateStore,
        missing_path_message: &str,
        edit: F,
    ) -> Result<Edited<T>>
    where
        F: FnOnce(&mut Config) -> Result<T>,
    {
        // Checked first: with nowhere to write, the edit cannot be made
        // durable, and applying it in memory only would be a change the user
        // loses at the next restart without being told.
        let path = self.require_path(missing_path_message)?;
        let file = self.lock_file().await?;
        let base = self.write_base(&file, path).await;
        // A config file that exists but cannot be read or parsed is not
        // something to build a write on. `dump-config` can fall back to the
        // daemon's in-memory copy because it takes a backup first and its
        // whole job is to produce a working file out of what OBS reports; an
        // edit takes no backup, so the same fallback here would replace a
        // file — every hand edit made since the daemon started included —
        // with a copy that predates them, and report success. Refusing leaves
        // the file untouched and tells the user what to fix. A file that is
        // merely *absent* is a different matter: writing it from memory
        // recreates what the daemon is already running on.
        if let Some(error) = base.error.filter(|_| !base.missing) {
            return Err(ObsctlError::ConfigInvalid(format!(
                "refusing to overwrite {}, which cannot be read: {error}",
                path.display()
            )));
        }

        let before = base.config;
        let mut edited = before.clone();
        let outcome = edit(&mut edited)?;

        let warnings = validate(&edited)?;
        // An edit that landed on the config the file already holds has
        // nothing to write. Activating the profile that is already active and
        // clearing when nothing is active are both legitimate requests — the
        // caller asked for a state and that state is already reached — but
        // rewriting the file for them re-serializes it, moves its
        // modification time, and wakes anything watching it for a change that
        // did not happen. The install below still runs: only the file is
        // compared here, so the swap and the broadcast are what bring memory
        // back in line with disk after a hand edit.
        if config_file_would_change(&before, &edited) {
            write_atomic(&edited, path)?;
        }

        self.install(&file, edited.clone(), state).await;
        Ok(Edited {
            config: edited,
            warnings,
            outcome,
        })
    }
}

/// What a successful [`ConfigStore::edit`] leaves: the config now in force,
/// what validation warned about, and what the edit itself reported.
pub struct Edited<T> {
    pub config: Config,
    pub warnings: Vec<ValidationWarning>,
    pub outcome: T,
}

/// Choose the config that a command rewriting the config file should build on.
///
/// The file, not the daemon's in-memory copy. The daemon loads the config at
/// startup and on `reload-config`; a user who hand-edits the file and then runs
/// `dump-config` — which the README's quick start puts one line apart — would
/// otherwise have their edits overwritten by a copy that predates them. Saving
/// a scene profile has the same hazard for the same reason.
///
/// A file that cannot be read or does not parse falls back to the in-memory
/// copy rather than failing. A dump's job is to record what OBS has, and
/// refusing to do it because the file on disk is currently broken would take
/// away the command most likely to produce a working one. The caller reports
/// the fallback.
fn config_write_base(path: &Path, in_memory: &Config) -> ConfigWriteBase {
    match load_with_warnings(path) {
        Ok((config, _)) => ConfigWriteBase {
            config,
            error: None,
            missing: false,
        },
        Err(error) => {
            warn!(
                "Writing onto the in-memory config; {} is unusable: {error}",
                path.display()
            );
            ConfigWriteBase {
                config: in_memory.clone(),
                missing: matches!(error, ObsctlError::ConfigNotFound(_)),
                error: Some(error.to_string()),
            }
        }
    }
}

/// Whether writing `after` would leave a config file different from the one
/// `before` was read out of.
///
/// The comparison is made on the YAML the writer would produce rather than on
/// the two models, for two reasons. `Config` holds the connection secrets and
/// deliberately derives neither `Debug` nor `PartialEq`, so there is no field
/// comparison to make; and the rendered text is the thing a write would
/// actually replace, which is exactly the question being asked.
///
/// A model that will not serialize answers `true`: the write then runs and
/// fails with the real error, instead of this helper swallowing the edit and
/// reporting success.
fn config_file_would_change(before: &Config, after: &Config) -> bool {
    match (serde_yaml::to_string(before), serde_yaml::to_string(after)) {
        (Ok(before), Ok(after)) => before != after,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use crate::config::model::{Config, SceneConfig};

    /// `dump-config` must merge onto the file, not onto the copy the daemon
    /// loaded at startup — otherwise a hand-edit made since then is silently
    /// overwritten by the dump.
    #[test]
    fn config_write_base_prefers_the_file_over_the_in_memory_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");

        // What the user just wrote by hand.
        let on_disk = Config {
            scenes: vec![SceneConfig {
                name: "Main".to_string(),
                alias: Some("edited-by-hand".to_string()),
                ..SceneConfig::default()
            }],
            ..Config::default()
        };
        crate::config::writer::write_atomic(&on_disk, &path).unwrap();

        // What the daemon still holds from startup.
        let in_memory = Config::default();

        let base = super::config_write_base(&path, &in_memory);
        assert!(base.error.is_none(), "the file was readable");
        assert_eq!(
            base.config.scenes.first().and_then(|s| s.alias.as_deref()),
            Some("edited-by-hand"),
            "the dump must build on what is on disk"
        );
    }

    /// A config file that is missing or unparseable does not fail the dump:
    /// recording what OBS has is exactly what someone with a broken config
    /// needs. The caller is told which copy was used.
    #[test]
    fn config_write_base_falls_back_to_memory_when_the_file_is_unusable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("not-valid.yml");
        std::fs::write(&path, "this: [is not: valid yaml").unwrap();

        let in_memory = Config {
            scenes: vec![SceneConfig {
                name: "FromMemory".to_string(),
                ..SceneConfig::default()
            }],
            ..Config::default()
        };

        let base = super::config_write_base(&path, &in_memory);
        assert!(base.error.is_some(), "the fallback must be reported");
        assert_eq!(
            base.config.scenes.first().map(|s| s.name.as_str()),
            Some("FromMemory")
        );
    }
}
