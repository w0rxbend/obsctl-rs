//! The timestamped copy taken before a config rewrite.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rust_i18n::t;

use crate::error::ObsctlError;
use crate::error::Result;
use crate::support::fs::{self, DirTrust, Overwrite};

/// Newest `dump-config` backups kept for one config file.
const BACKUPS_KEPT: usize = 10;

const BACKUP_NAME_ATTEMPTS: u32 = 100;

/// Copy `config_path` to a new backup file.
///
/// Returns `Ok(None)` when the config file is missing. A path is returned only
/// after that file has been written. The name is `<stem>.<unix-millis>.bak.yml`,
/// or `<stem>.<unix-millis>-<n>.bak.yml` when the first name is taken.
/// The newest 10 names for that stem are kept.
pub fn write_backup(config_path: &Path) -> Result<Option<PathBuf>> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0);
    write_backup_at(config_path, millis)
}

fn write_backup_at(config_path: &Path, millis: u64) -> Result<Option<PathBuf>> {
    if !config_file_present(config_path)? {
        return Ok(None);
    }
    let parent = config_path.parent().unwrap_or(Path::new("."));
    trust_backup_dir(parent)?;
    let source = fs::read_file_no_follow(config_path).map_err(ObsctlError::Io)?;
    let stem = file_stem(config_path);
    let written = write_unique_backup(parent, stem, millis, source.as_bytes())?;
    prune_backups(parent, stem, &written)?;
    Ok(Some(written))
}

fn config_file_present(config_path: &Path) -> Result<bool> {
    fs::ensure_path_not_symlink(config_path).map_err(|_| {
        ObsctlError::ConfigInvalid(t!("config.backup.symlinked_config").to_string())
    })?;
    match std::fs::symlink_metadata(config_path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(ObsctlError::Io(error)),
    }
}

fn trust_backup_dir(parent: &Path) -> Result<()> {
    let outcome = fs::ensure_dir_trust(parent, DirTrust::NoForeignWrite).map_err(|error| {
        ObsctlError::ConfigInvalid(t!("fs.dir.backup_parent_rejected", reason = error).to_string())
    })?;
    fs::warn_if_group_writable(parent, outcome);
    Ok(())
}

fn file_stem(config_path: &Path) -> &str {
    config_path
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or("config")
}

fn write_unique_backup(parent: &Path, stem: &str, millis: u64, bytes: &[u8]) -> Result<PathBuf> {
    let write = fs::AtomicWrite {
        tmp_prefix: "obsctl-backup",
        mode: 0o600,
        overwrite: Overwrite::Refuse,
    };
    for counter in 0..BACKUP_NAME_ATTEMPTS {
        let backup_path = parent.join(backup_file_name(stem, millis, counter));
        fs::ensure_path_not_symlink(&backup_path).map_err(|_| {
            ObsctlError::ConfigInvalid(t!("config.backup.symlinked_backup").to_string())
        })?;
        match write.write_bytes(&backup_path, bytes) {
            Ok(()) => return Ok(backup_path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(ObsctlError::Io(error)),
        }
    }
    Err(ObsctlError::Io(io::Error::new(
        io::ErrorKind::AlreadyExists,
        t!("config.backup.name_exhausted").to_string(),
    )))
}

fn backup_file_name(stem: &str, millis: u64, counter: u32) -> String {
    if counter == 0 {
        format!("{stem}.{millis}.bak.yml")
    } else {
        format!("{stem}.{millis}-{counter}.bak.yml")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct BackupStamp {
    millis: u64,
    counter: u32,
}

struct BackupEntry {
    stamp: BackupStamp,
    path: PathBuf,
}

fn prune_backups(parent: &Path, stem: &str, retain: &Path) -> Result<()> {
    let mut found = backup_entries(parent, stem)?;
    found.sort_by_key(|entry| std::cmp::Reverse(entry.stamp));
    // A backwards clock gives the file just written an older stamp. Keep that
    // path even when the stamp is not among the newest.
    if let Some(index) = found.iter().position(|entry| entry.path == retain) {
        let kept = found.remove(index);
        found.insert(0, kept);
    }
    for entry in found.into_iter().skip(BACKUPS_KEPT) {
        fs::remove_with_type_guard(&entry.path, |metadata| metadata.is_file(), "backup file")
            .map_err(ObsctlError::Io)?;
    }
    Ok(())
}

fn backup_entries(parent: &Path, stem: &str) -> Result<Vec<BackupEntry>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(parent).map_err(ObsctlError::Io)? {
        let entry = entry.map_err(ObsctlError::Io)?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some(stamp) = backup_stamp(stem, name) else {
            continue;
        };
        found.push(BackupEntry {
            stamp,
            path: entry.path(),
        });
    }
    Ok(found)
}

fn backup_stamp(stem: &str, name: &str) -> Option<BackupStamp> {
    let rest = name.strip_prefix(stem)?.strip_prefix('.')?;
    let rest = rest.strip_suffix(".bak.yml")?;
    let (millis_text, counter) = match rest.rsplit_once('-') {
        Some((millis_text, counter_text)) => {
            let counter = counter_text.parse::<u32>().ok()?;
            if counter == 0 || millis_text.is_empty() {
                return None;
            }
            (millis_text, counter)
        }
        None => (rest, 0),
    };
    if millis_text.is_empty() || !millis_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(BackupStamp {
        millis: millis_text.parse().ok()?,
        counter,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    #[test]
    fn backup_creates_timestamped_file() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.yml");
        std::fs::write(&config_path, "version: 1\n").unwrap();

        let backup = write_backup(&config_path).unwrap().expect("backup");
        assert!(backup.exists());
        let name = backup.file_name().unwrap().to_string_lossy();
        assert!(name.contains(".bak.yml"), "backup name: {name}");
    }

    #[test]
    fn backup_replicates_contents() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.yml");
        std::fs::write(&config_path, "version: 1\n").unwrap();

        let backup = write_backup(&config_path).unwrap().expect("backup");
        let payload = std::fs::read_to_string(&backup).unwrap();
        assert_eq!(payload, "version: 1\n");
    }

    #[test]
    fn backup_skips_when_no_config_exists() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("missing.yml");
        assert!(write_backup(&config_path).unwrap().is_none());
    }

    #[test]
    fn backup_same_millisecond_keeps_both_copies() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.yml");
        std::fs::write(&config_path, "first\n").unwrap();
        let first = write_backup_at(&config_path, 1_700_000_000_000)
            .unwrap()
            .expect("first backup");

        std::fs::write(&config_path, "second\n").unwrap();
        let second = write_backup_at(&config_path, 1_700_000_000_000)
            .unwrap()
            .expect("second backup");

        assert_ne!(first, second);
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "first\n");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "second\n");
        let second_name = second.file_name().unwrap().to_string_lossy();
        assert!(
            second_name.ends_with("1700000000000-1.bak.yml"),
            "collision suffix missing: {second_name}"
        );
    }

    #[test]
    fn backup_keeps_ten_newest_and_leaves_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.yml");
        std::fs::write(&config_path, "version: 1\n").unwrap();
        let notes = dir.path().join("config.notes.bak.yml");
        std::fs::write(&notes, "keep\n").unwrap();

        let mut written = Vec::new();
        for millis in 1_700_000_000_000..1_700_000_000_012 {
            written.push(
                write_backup_at(&config_path, millis)
                    .unwrap()
                    .expect("backup"),
            );
        }

        let survivors = written.iter().filter(|path| path.exists()).count();
        assert_eq!(survivors, 10, "dump-config keeps 10 backups");
        assert!(!written[0].exists(), "oldest backup must be pruned");
        assert!(!written[1].exists(), "second-oldest backup must be pruned");
        assert!(written[11].exists());
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "keep\n");
    }

    #[cfg(unix)]
    #[test]
    fn backup_rejects_symlinked_config_path() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real-config.yml");
        let link = dir.path().join("link-config.yml");
        std::fs::write(&real, "version: 1\n").unwrap();
        symlink(&real, &link).unwrap();

        let err = write_backup(&link).unwrap_err();
        assert!(
            err.to_string()
                .contains("refusing to back up symlinked config path")
        );
    }

    #[cfg(unix)]
    #[test]
    fn backup_rejects_broken_config_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("missing.yml");
        symlink(dir.path().join("absent.yml"), &link).unwrap();

        let err = write_backup(&link).unwrap_err();
        assert!(
            err.to_string()
                .contains("refusing to back up symlinked config path"),
            "{err}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn backup_rejects_symlinked_destination() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.yml");
        std::fs::write(&config_path, "version: 1\n").unwrap();
        let real = dir.path().join("real.bak.yml");
        std::fs::write(&real, "untouched\n").unwrap();
        let link = dir.path().join("config.1700000000000.bak.yml");
        symlink(&real, &link).unwrap();

        let err = write_backup_at(&config_path, 1_700_000_000_000).unwrap_err();
        assert!(
            err.to_string()
                .contains("refusing to write symlinked backup path"),
            "{err}"
        );
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "untouched\n");
    }

    #[cfg(unix)]
    #[test]
    fn backup_sets_private_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.yml");
        std::fs::write(&config_path, "version: 1\n").unwrap();

        let backup = write_backup(&config_path).unwrap().expect("backup");
        let metadata = std::fs::metadata(&backup).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    }
}
