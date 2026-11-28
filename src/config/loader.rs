use std::path::Path;

use crate::domain::errors::ObsctlError;
use crate::domain::result::Result;
use crate::platform::socket_path::resolve_server_socket_path;
use crate::support::fs;

use super::{model::Config, schema};

pub fn load(path: &Path) -> Result<Config> {
    load_with_warnings(path).map(|(config, _warnings)| config)
}

pub fn load_with_warnings(path: &Path) -> Result<(Config, Vec<schema::ValidationWarning>)> {
    if let Some(parent) = path.parent() {
        if !parent.exists() {
            return Err(ObsctlError::ConfigNotFound(path.display().to_string()));
        }
        fs::ensure_private_dir(parent).map_err(|_| {
            ObsctlError::ConfigInvalid("config path parent directory is not private".to_string())
        })?;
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
    let warnings = schema::validate(&config)?;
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

/// Resolve the daemon socket path from the `server.socket_path` config field.
///
/// The `server.socket_path` prefix on the error message is the config field
/// name as the user wrote it, so a rejected path points at the line to fix.
/// That prefix is asserted by tests here and in `cli::router`; keep it.
pub(crate) fn resolve_configured_socket_path(
    configured: Option<&str>,
) -> Result<std::path::PathBuf> {
    resolve_server_socket_path(configured)
        .map_err(|error| ObsctlError::ConfigInvalid(format!("server.socket_path {error}")))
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
    fn resolve_configured_socket_path_prefixes_the_config_field_name() {
        let err = resolve_configured_socket_path(Some("relative.sock"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("server.socket_path"));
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
