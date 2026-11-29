//! The timestamped copy taken before a config rewrite.

use std::ffi::OsStr;
use std::path::Path;

use rust_i18n::t;

use crate::error::ObsctlError;
use crate::error::Result;
use crate::support::fs::{self, DirTrust};

/// Write a timestamped backup of the config file.
///
/// Returns the backup path.
pub fn write_backup(config_path: &Path) -> Result<std::path::PathBuf> {
    if !config_path.exists() {
        return Ok(config_path.with_extension("yml.bak"));
    }

    fs::ensure_path_not_symlink(config_path).map_err(|_| {
        ObsctlError::ConfigInvalid("refusing to back up symlinked config path".to_string())
    })?;
    let parent = config_path.parent().unwrap_or(Path::new("."));
    let outcome = fs::ensure_dir_trust(parent, DirTrust::NoForeignWrite).map_err(|error| {
        ObsctlError::ConfigInvalid(t!("fs.dir.backup_parent_rejected", reason = error).to_string())
    })?;
    fs::warn_if_group_writable(parent, outcome);

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let stem = config_path
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or("config");
    let backup_name = format!("{stem}.{ts}.bak.yml");
    let backup_path = config_path
        .parent()
        .unwrap_or(Path::new("."))
        .join(backup_name);

    fs::ensure_path_not_symlink(&backup_path).map_err(|_| {
        ObsctlError::ConfigInvalid("refusing to write symlinked backup path".to_string())
    })?;

    let source = fs::read_file_no_follow(config_path).map_err(ObsctlError::Io)?;
    fs::AtomicWrite::private("obsctl-backup")
        .write_bytes(&backup_path, source.as_bytes())
        .map_err(ObsctlError::Io)?;
    Ok(backup_path)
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

        let backup = write_backup(&config_path).unwrap();
        assert!(backup.exists());
        let name = backup.file_name().unwrap().to_string_lossy();
        assert!(name.contains(".bak.yml"), "backup name: {name}");
    }

    #[test]
    fn backup_replicates_contents() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.yml");
        std::fs::write(&config_path, "version: 1\n").unwrap();

        let backup = write_backup(&config_path).unwrap();
        let payload = std::fs::read_to_string(&backup).unwrap();
        assert_eq!(payload, "version: 1\n");
    }

    #[test]
    fn backup_skips_when_no_config_exists() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("missing.yml");
        let backup = write_backup(&config_path).unwrap();
        assert!(!backup.exists());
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
    fn backup_sets_private_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.yml");
        std::fs::write(&config_path, "version: 1\n").unwrap();

        let backup = write_backup(&config_path).unwrap();
        let metadata = std::fs::metadata(&backup).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    }
}
