//! The one way to read-modify-write the config file: under an exclusive
//! advisory lock on `<config>.lock`. The daemon is the only writer; the lock
//! still keeps two of its edits, or this helper and a daemon edit, from
//! interleaving.

use std::path::{Path, PathBuf};

use crate::config::loader;
use crate::config::model::Config;
use crate::config::writer;
use crate::error::{ObsctlError, Result};
use crate::support::fs::{self, ExclusiveLock};

/// The sidecar file the config lock is taken on.
pub fn lock_path(config_path: &Path) -> PathBuf {
    let mut name = config_path.as_os_str().to_owned();
    name.push(".lock");
    PathBuf::from(name)
}

/// Block until this process holds the config file's cross-process lock.
pub fn lock_config_file(config_path: &Path) -> Result<ExclusiveLock> {
    Ok(fs::lock_exclusive(&lock_path(config_path))?)
}

/// Which step of [`edit_config_file`] failed.
#[derive(Debug)]
pub enum EditError {
    /// The config could not be read or parsed; nothing was written.
    Read(ObsctlError),
    /// The lock could not be taken or the result could not be written.
    Write(ObsctlError),
}

/// Read the config at `path` (defaults when the file is missing), apply
/// `edit`, and write it back, all under the config lock. Returns the config
/// as written.
pub fn edit_config_file(
    path: &Path,
    edit: impl FnOnce(&mut Config),
) -> std::result::Result<Config, EditError> {
    let _lock = lock_config_file(path).map_err(EditError::Write)?;
    let mut config = loader::load_or_default(path).map_err(EditError::Read)?;
    edit(&mut config);
    writer::write_atomic(&config, path).map_err(EditError::Write)?;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_lives_beside_the_config() {
        assert_eq!(
            lock_path(Path::new("/home/u/.config/obsctl/config.yml")),
            PathBuf::from("/home/u/.config/obsctl/config.yml.lock")
        );
    }

    /// Two writers editing different fields at the same time: each one's
    /// change survives, because each read-modify-write runs whole under the
    /// lock rather than interleaving with the other.
    #[test]
    fn concurrent_edits_of_different_fields_both_survive() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        writer::write_atomic(&Config::default(), &path).unwrap();

        let writers: Vec<_> = (0..8)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || {
                    edit_config_file(&path, |config| {
                        if i % 2 == 0 {
                            config.ui.theme = "nord".to_string();
                        } else {
                            config.connection.port = 4460;
                        }
                    })
                    .unwrap();
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }

        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.ui.theme, "nord");
        assert_eq!(config.connection.port, 4460);
    }
}
