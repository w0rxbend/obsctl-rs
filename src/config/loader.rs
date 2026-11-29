use std::path::Path;

use crate::error::ObsctlError;
use crate::error::Result;
use rust_i18n::t;

use crate::support::fs::{self, DirTrust, DirTrustOk};

use super::socket::resolve_configured_socket_path;
use super::{model::Config, schema};

pub fn load(path: &Path) -> Result<Config> {
    load_with_warnings(path).map(|(config, _warnings)| config)
}

pub fn load_with_warnings(path: &Path) -> Result<(Config, Vec<schema::ValidationWarning>)> {
    let mut warnings = Vec::new();
    if let Some(parent) = path.parent() {
        if !parent.exists() {
            return Err(ObsctlError::ConfigNotFound(path.display().to_string()));
        }
        match fs::ensure_dir_trust(parent, DirTrust::NoForeignWrite) {
            Ok(DirTrustOk::Trusted) => {}
            Ok(DirTrustOk::GroupWritable) => {
                // `load` drops this list. The warn line is what daemon startup sees.
                fs::warn_if_group_writable(parent, DirTrustOk::GroupWritable);
                warnings.push(schema::ValidationWarning(
                    t!("fs.dir.group_writable", path = parent.display()).to_string(),
                ));
            }
            Err(error) => {
                return Err(ObsctlError::ConfigInvalid(
                    t!("fs.dir.config_parent_rejected", reason = error).to_string(),
                ));
            }
        }
    }

    fs::ensure_path_not_symlink(path).map_err(|_| {
        ObsctlError::ConfigInvalid("refusing to read symlinked config path".to_string())
    })?;

    let content = fs::read_file_no_follow(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ObsctlError::ConfigNotFound(path.display().to_string())
        } else {
            ObsctlError::Io(e)
        }
    })?;
    let config: Config =
        serde_yaml::from_str(&content).map_err(|e| ObsctlError::ConfigInvalid(e.to_string()))?;
    warnings.extend(schema::validate(&config)?);
    Ok((config, warnings))
}

pub fn load_or_default(path: &Path) -> Result<Config> {
    if path.exists() {
        load(path)
    } else {
        let config = Config::default();
        schema::validate(&config)?;
        Ok(config)
    }
}

/// A config plus the daemon socket path it names.
#[derive(Debug)]
pub struct LoadedRuntime {
    pub config: Config,
    pub socket_path: std::path::PathBuf,
}

pub fn load_runtime(path: &Path) -> Result<LoadedRuntime> {
    let config = load_or_default(path)?;
    let socket_path = resolve_configured_socket_path(config.server.socket_path.as_deref())?;
    Ok(LoadedRuntime {
        config,
        socket_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const MINIMAL_CONFIG: &str = "\
version: 1
connection:
  host: 127.0.0.1
  port: 4455
  password_env: \"\"
  connect_timeout_ms: 3000
  request_timeout_ms: 2500
";

    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    #[test]
    fn load_validates_schema() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(
            &path,
            "version: 1\n\
             connection:\n\
             host: 127.0.0.1\n\
             port: 4455\n\
             password_env: \"\"\n\
             connect_timeout_ms: 0\n\
             request_timeout_ms: 2500\n",
        )
        .unwrap();
        assert!(load(&path).is_err());
    }

    #[test]
    fn rejects_port_out_of_u16_range() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(
            &path,
            "version: 1\n\
             connection:\n\
             host: 127.0.0.1\n\
             port: 70000\n\
             password_env: \"\"\n\
             connect_timeout_ms: 3000\n\
             request_timeout_ms: 2500\n",
        )
        .unwrap();
        assert!(load(&path).is_err());
    }

    #[test]
    fn load_or_default_uses_default_when_missing() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("missing.yml");
        let config = load_or_default(&path).unwrap();
        assert_eq!(config.connection.host, "127.0.0.1");
        assert_eq!(config.connection.port, 4455);
    }

    #[test]
    fn load_runtime_uses_defaults_when_missing() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("missing.yml");
        let rt = load_runtime(&path).unwrap();
        assert!(rt.socket_path.ends_with("obsctl.sock"));
        assert_eq!(
            rt.config.ui.refresh_interval_ms,
            Config::default().ui.refresh_interval_ms
        );
    }

    /// Crystal's daemon options must survive a Rust load/save cycle even
    /// though they do not affect the Rust daemon's lifecycle.
    #[test]
    fn load_preserves_crystal_server_keys() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(
            &path,
            "version: 1\n\
             server:\n\
             \x20 pid_file: /run/obsctl.pid\n\
             \x20 start_embedded_if_missing: false\n\
             \x20 allow_remote_shutdown: true\n",
        )
        .unwrap();

        let config = load(&path).unwrap();
        assert!(config.server.allow_remote_shutdown);
        assert_eq!(config.server.pid_file.as_deref(), Some("/run/obsctl.pid"));
        assert!(!config.server.start_embedded_if_missing);
    }

    #[test]
    fn load_runtime_rejects_invalid_socket_path() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(&path, "version: 1\nserver:\n  socket_path: relative.sock\n").unwrap();
        let err = load_runtime(&path).unwrap_err().to_string();
        assert!(err.contains("server.socket_path"));
    }

    #[test]
    fn load_with_warnings_propagates_schema_warnings() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(
            &path,
            "version: 1\nconnection:\n  host: 127.0.0.1\n  port: 4455\n  password: hunter2\n  password_env: \"\"\n  connect_timeout_ms: 3000\n  request_timeout_ms: 2500\n",
        )
        .unwrap();

        let (_config, warnings) = load_with_warnings(&path).unwrap();
        assert!(
            !warnings.is_empty() && warnings.iter().any(|w| w.0.contains("plaintext password")),
            "expected plaintext password warning"
        );
    }

    #[test]
    fn load_rejects_zero_refresh_interval() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(
            &path,
            "version: 1\n\
             connection:\n\
             host: 127.0.0.1\n\
             port: 4455\n\
             connect_timeout_ms: 3000\n\
             request_timeout_ms: 2500\n\
             ui:\n\
             refresh_interval_ms: 0\n",
        )
        .unwrap();
        assert!(load(&path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_config_path() {
        let dir = TempDir::new().unwrap();
        let real = dir.path().join("real-config.yml");
        let link = dir.path().join("config-link.yml");
        std::fs::write(&real, "version: 1\n").unwrap();
        symlink(&real, &link).unwrap();

        let err = load(&link).unwrap_err();
        assert!(err.to_string().contains("symlinked config path"));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_config_with_unsafe_parent() {
        let dir = TempDir::new().unwrap();
        let unsafe_parent = dir.path().join("unsafe-parent");
        std::fs::create_dir(&unsafe_parent).unwrap();
        crate::test_support::fs::set_permissions_for_test(&unsafe_parent, 0o777);
        let config_path = unsafe_parent.join("config.yml");
        std::fs::write(
            &config_path,
            "version: 1\n\
             connection:\n\
             host: 127.0.0.1\n\
             port: 4455\n\
             password_env: \"\"\n\
             connect_timeout_ms: 3000\n\
             request_timeout_ms: 2500\n",
        )
        .unwrap();

        let err = load(&config_path).unwrap_err();
        assert!(err.to_string().contains("parent directory is not private"));
    }

    #[cfg(unix)]
    #[test]
    fn load_warns_when_config_directory_is_group_writable() {
        let dir = TempDir::new().unwrap();
        crate::test_support::fs::set_permissions_for_test(dir.path(), 0o775);
        let path = dir.path().join("config.yml");
        std::fs::write(&path, MINIMAL_CONFIG).unwrap();

        let (_config, warnings) = load_with_warnings(&path).unwrap();
        assert!(
            warnings
                .iter()
                .any(|warning| warning.0.contains("group-writable")),
            "a 0775 config directory must warn, not fail: {warnings:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn load_accepts_config_directory_mode_0755_without_a_warning() {
        let dir = TempDir::new().unwrap();
        crate::test_support::fs::set_permissions_for_test(dir.path(), 0o755);
        let path = dir.path().join("config.yml");
        std::fs::write(&path, MINIMAL_CONFIG).unwrap();

        let (_config, warnings) = load_with_warnings(&path).unwrap();
        assert!(
            warnings
                .iter()
                .all(|warning| !warning.0.contains("group-writable")),
            "0755 is not group-writable: {warnings:?}"
        );
    }

    #[test]
    fn rejects_unknown_top_level_key() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(
            &path,
            "version: 1\nconnection:\n  host: 127.0.0.1\nunknown_field: true\n",
        )
        .unwrap();
        let result = load(&path);
        assert!(result.is_err(), "unknown top-level key should be rejected");
    }

    #[test]
    fn legacy_connection_reconnect_is_migrated() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yml");
        let yaml = r#"
version: 1
connection:
  host: "127.0.0.1"
  port: 4455
  password_env: ""
  connect_timeout_ms: 3000
  request_timeout_ms: 2500
  reconnect:
    enabled: true
    endless: false
    initial_delay_ms: 1000
    max_delay_ms: 5000
    multiplier: 2.0
    jitter_ms: 100
"#;
        std::fs::write(&path, yaml).unwrap();
        let config = load(&path).expect("should load with legacy reconnect");
        assert!(!config.reconnect.endless);
        assert_eq!(config.reconnect.initial_delay_ms, 1000);
        assert_eq!(config.reconnect.max_delay_ms, 5000);
        assert!((config.reconnect.multiplier - 2.0).abs() < 1e-9);
    }
}
