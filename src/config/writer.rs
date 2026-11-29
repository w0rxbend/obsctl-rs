use std::path::Path;

use rust_i18n::t;

use crate::error::ObsctlError;
use crate::error::Result;
use crate::support::fs::{self, DirTrust};

use super::model::Config;

pub fn write_atomic(config: &Config, path: &Path) -> Result<()> {
    // `AtomicWrite` re-checks the parent directory, but it
    // reports failures as `Io` (exit code 1); checking here first keeps an
    // unsafe config directory classified as `ConfigInvalid` (exit code 2).
    let outcome = fs::ensure_parent_dir(path, DirTrust::NoForeignWrite).map_err(|error| {
        ObsctlError::ConfigInvalid(t!("fs.dir.config_parent_rejected", reason = error).to_string())
    })?;
    if let Some(parent) = path.parent() {
        fs::warn_if_group_writable(parent, outcome);
    }

    let content =
        serde_yaml::to_string(config).map_err(|e| ObsctlError::ConfigInvalid(e.to_string()))?;

    fs::AtomicWrite::private("obsctl-config")
        .write_bytes(path, content.as_bytes())
        .map_err(ObsctlError::Io)?;
    Ok(())
}

pub fn write_default(path: &Path) -> Result<()> {
    write_atomic(&Config::default(), path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_atomic_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let config = crate::config::model::Config::default();
        write_atomic(&config, &path).unwrap();
        assert!(path.exists());
        assert!(!path.with_extension("yml.tmp").exists());
    }
}
