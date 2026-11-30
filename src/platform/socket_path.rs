//! Where the daemon's IPC socket lives and which paths are acceptable for
//! it: location policy shared by the config loader, the CLI and the IPC
//! client and server. Creating, probing and removing the socket file stays
//! in `ipc::socket_path`.

use std::io;
use std::path::{Path, PathBuf};

use crate::support;
use crate::support::validation::read_env_path_token;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketPathValidationError {
    Token(crate::support::validation::ValidationError),
    LeadingTrailingWhitespace,
    UnsafePath(String),
    NoSafeLocation,
}

impl std::fmt::Display for SocketPathValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Token(error) => write!(f, "must be a valid path token ({error})"),
            Self::LeadingTrailingWhitespace => {
                write!(f, "must not have leading or trailing whitespace")
            }
            Self::UnsafePath(error) => {
                write!(
                    f,
                    "socket path must be an absolute, non-symlink, private filesystem path: {error}"
                )
            }
            Self::NoSafeLocation => {
                write!(f, "{}", rust_i18n::t!("platform.socket.no_safe_location"))
            }
        }
    }
}

pub fn default_socket_path() -> Result<PathBuf, SocketPathValidationError> {
    if let Some(runtime_dir) = read_env_path_token("XDG_RUNTIME_DIR") {
        let runtime_dir = Path::new(&runtime_dir);
        if is_valid_runtime_dir(runtime_dir) {
            return Ok(runtime_dir.join("obsctl").join("obsctl.sock"));
        }
    }
    user_state_socket_path().ok_or(SocketPathValidationError::NoSafeLocation)
}

/// `$XDG_STATE_HOME/obsctl/obsctl.sock`, or `$HOME/.local/state/obsctl/obsctl.sock`
/// when the state variable is unset. Neither path is used when the directory
/// it would be created under is missing an owner-only, non-group-writable
/// ancestor: a shared directory such as `/tmp` is not a socket location.
fn user_state_socket_path() -> Option<PathBuf> {
    if std::env::var_os("XDG_STATE_HOME").is_some() {
        let root = read_env_path_token("XDG_STATE_HOME")?;
        return safe_state_socket(Path::new(&root));
    }
    let home = read_env_path_token("HOME")?;
    safe_state_socket(&PathBuf::from(home).join(".local").join("state"))
}

fn safe_state_socket(state_root: &Path) -> Option<PathBuf> {
    if !state_root.is_absolute() || support::fs::has_path_traversal(state_root) {
        return None;
    }
    if !place_is_safe_to_create(state_root) {
        return None;
    }
    Some(state_root.join("obsctl").join("obsctl.sock"))
}

/// The nearest existing ancestor must be a directory this user owns that
/// nobody else can write. Group write is refused here, not warned: the socket
/// directory is created underneath that ancestor.
fn place_is_safe_to_create(path: &Path) -> bool {
    let mut current = path;
    loop {
        match std::fs::symlink_metadata(current) {
            Ok(_) => {
                return matches!(
                    support::fs::ensure_dir_trust(current, support::fs::DirTrust::NoForeignWrite),
                    Ok(support::fs::DirTrustOk::Trusted)
                );
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => match current.parent() {
                Some(parent) if parent != current => current = parent,
                _ => return false,
            },
            Err(_) => return false,
        }
    }
}

/// A relative socket path is refused rather than resolved, because what it
/// would resolve against — the process's working directory — is not something
/// the daemon controls or the config author can see.
pub(crate) fn require_absolute(path: &Path) -> io::Result<()> {
    if path.is_absolute() {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "socket path must be absolute",
    ))
}

pub fn validate_socket_path(path: &Path) -> io::Result<()> {
    require_absolute(path)?;

    if support::fs::has_path_traversal(path) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "socket path contains traversal components",
        ));
    }

    if path.file_name().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "socket path must include a filename",
        ));
    }

    if support::fs::has_symlink(path) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "socket path is symbolic link",
        ));
    }

    if let Some(parent) = path.parent() {
        if parent.exists() {
            support::fs::ensure_private_dir(parent)?;
        }
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "socket path has no parent",
        ))
    }
}

pub fn parse_server_socket_path(
    raw_socket_path: &str,
) -> Result<PathBuf, SocketPathValidationError> {
    let socket_path = crate::support::validation::trim_and_validate_path_token(raw_socket_path)
        .map_err(SocketPathValidationError::Token)?;

    if socket_path != raw_socket_path {
        return Err(SocketPathValidationError::LeadingTrailingWhitespace);
    }

    let socket_path = PathBuf::from(socket_path);
    if let Err(error) = validate_socket_path(&socket_path) {
        return Err(SocketPathValidationError::UnsafePath(error.to_string()));
    }

    Ok(socket_path)
}

pub fn parse_optional_server_socket_path(
    raw_socket_path: Option<&str>,
) -> Result<Option<PathBuf>, SocketPathValidationError> {
    raw_socket_path.map(parse_server_socket_path).transpose()
}

pub fn resolve_server_socket_path(
    raw_socket_path: Option<&str>,
) -> Result<PathBuf, SocketPathValidationError> {
    match parse_optional_server_socket_path(raw_socket_path)? {
        Some(path) => Ok(path),
        None => default_socket_path(),
    }
}

fn is_valid_runtime_dir(path: &Path) -> bool {
    if !path.is_absolute() || crate::support::fs::has_path_traversal(path) {
        return false;
    }

    support::fs::ensure_private_dir(path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use tempfile::TempDir;
    fn with_xdg_runtime_dir<R>(value: Option<&Path>, f: impl FnOnce() -> R) -> R {
        with_xdg_runtime_dir_os(value.map(|path| path.as_os_str().to_os_string()), f)
    }
    fn with_xdg_runtime_dir_os<R>(value: Option<std::ffi::OsString>, f: impl FnOnce() -> R) -> R {
        crate::test_support::env::with_env_var_os("XDG_RUNTIME_DIR", value, f)
    }

    #[cfg(unix)]
    #[test]
    fn default_socket_path_uses_valid_runtime_dir() {
        let runtime = TempDir::new().unwrap();
        std::fs::set_permissions(runtime.path(), std::fs::Permissions::from_mode(0o700)).unwrap();

        let expected = runtime.path().join("obsctl").join("obsctl.sock");
        with_xdg_runtime_dir(Some(runtime.path()), || {
            let path = super::default_socket_path().unwrap();
            assert_eq!(path, expected);
        });
    }

    #[cfg(unix)]
    #[test]
    fn default_socket_path_uses_home_state_when_runtime_dir_is_not_owner_only() {
        let runtime = TempDir::new().unwrap();
        crate::test_support::fs::set_permissions_for_test(runtime.path(), 0o755);
        assert_home_state_socket(Some(runtime.path().as_os_str()));
    }

    #[cfg(unix)]
    #[test]
    fn default_socket_path_uses_home_state_when_runtime_dir_is_unsafe() {
        let runtime = TempDir::new().unwrap();
        crate::test_support::fs::set_permissions_for_test(runtime.path(), 0o777);
        assert_home_state_socket(Some(runtime.path().as_os_str()));
    }

    #[cfg(unix)]
    #[test]
    fn default_socket_path_uses_home_state_when_runtime_dir_is_empty_or_missing() {
        assert_home_state_socket(None);
        assert_home_state_socket(Some(std::ffi::OsStr::new("")));
    }

    #[cfg(unix)]
    #[test]
    fn default_socket_path_uses_home_state_when_runtime_dir_env_is_excessive() {
        let value = format!(
            "/{}",
            "a".repeat(crate::support::validation::MAX_PATH_TOKEN_LENGTH)
        );
        assert_home_state_socket(Some(std::ffi::OsStr::new(&value)));
    }

    #[cfg(unix)]
    #[test]
    fn default_socket_path_uses_home_state_when_runtime_dir_traverses() {
        assert_home_state_socket(Some(std::ffi::OsStr::new("/tmp/../tmp/obsctl")));
    }

    #[cfg(unix)]
    #[test]
    fn default_socket_path_uses_home_state_when_runtime_dir_is_not_unicode() {
        use std::os::unix::ffi::OsStringExt;

        let mut bytes = b"/tmp/".to_vec();
        bytes.push(0xff);
        bytes.extend_from_slice(b"obs");
        let value = std::ffi::OsString::from_vec(bytes);
        assert_home_state_socket(Some(&value));
    }

    #[cfg(unix)]
    fn assert_home_state_socket(runtime: Option<&std::ffi::OsStr>) {
        let home = TempDir::new().unwrap();
        std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let expected = home
            .path()
            .join(".local")
            .join("state")
            .join("obsctl")
            .join("obsctl.sock");
        with_location_env(runtime, None, Some(home.path().as_os_str()), || {
            assert_eq!(super::default_socket_path().unwrap(), expected);
        });
    }

    /// `XDG_RUNTIME_DIR`, `XDG_STATE_HOME` and `HOME` together.
    fn with_location_env<R>(
        runtime: Option<&std::ffi::OsStr>,
        state: Option<&std::ffi::OsStr>,
        home: Option<&std::ffi::OsStr>,
        f: impl FnOnce() -> R,
    ) -> R {
        let vars = [
            ("XDG_RUNTIME_DIR", runtime.map(std::ffi::OsString::from)),
            ("XDG_STATE_HOME", state.map(std::ffi::OsString::from)),
            ("HOME", home.map(std::ffi::OsString::from)),
        ];
        crate::test_support::env::with_env_vars(&vars, f)
    }

    #[test]
    fn default_socket_path_errors_when_runtime_and_home_are_unset() {
        with_location_env(None, None, None, || {
            let error = super::default_socket_path().unwrap_err();
            assert_eq!(error, SocketPathValidationError::NoSafeLocation);
            let message = error.to_string();
            assert_eq!(
                message,
                rust_i18n::t!("platform.socket.no_safe_location").to_string()
            );
            assert!(!message.contains("/tmp"), "{message}");
        });
    }

    #[cfg(unix)]
    #[test]
    fn default_socket_path_uses_state_home_when_it_is_private() {
        let state = TempDir::new().unwrap();
        std::fs::set_permissions(state.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let expected = state.path().join("obsctl").join("obsctl.sock");
        with_location_env(None, Some(state.path().as_os_str()), None, || {
            assert_eq!(super::default_socket_path().unwrap(), expected);
        });
    }

    #[cfg(unix)]
    #[test]
    fn default_socket_path_rejects_world_writable_state_home() {
        let state = TempDir::new().unwrap();
        crate::test_support::fs::set_permissions_for_test(state.path(), 0o777);
        with_location_env(None, Some(state.path().as_os_str()), None, || {
            let error = super::default_socket_path().unwrap_err();
            assert_eq!(error, SocketPathValidationError::NoSafeLocation);
            assert!(!error.to_string().contains("/tmp"));
        });
    }

    #[cfg(unix)]
    #[test]
    fn default_socket_path_does_not_replace_a_bad_state_home_with_home() {
        let home = TempDir::new().unwrap();
        std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        with_location_env(
            None,
            Some(std::ffi::OsStr::new("/tmp/../tmp/obsctl")),
            Some(home.path().as_os_str()),
            || {
                assert_eq!(
                    super::default_socket_path().unwrap_err(),
                    SocketPathValidationError::NoSafeLocation
                );
            },
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_world_writable_socket_parent() {
        let dir = TempDir::new().unwrap();
        let parent = dir.path().join("parent");
        std::fs::create_dir(&parent).unwrap();
        crate::test_support::fs::set_permissions_for_test(&parent, 0o777);
        assert!(super::validate_socket_path(&parent.join("obsctl.sock")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn accepts_writable_private_runtime_dir() {
        let dir = TempDir::new().unwrap();
        let mode = 0o700;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        assert!(super::is_valid_runtime_dir(dir.path()));
    }

    #[test]
    fn rejects_relative_socket_path() {
        assert!(super::validate_socket_path(Path::new("relative.sock")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_runtime_dir_symbolic_links() {
        use std::os::unix::fs::symlink;
        let dir = TempDir::new().unwrap();
        let link = dir.path().join("runtime-link");
        let target = dir.path().join("target");
        std::fs::create_dir(&target).unwrap();
        symlink(&target, &link).unwrap();
        assert!(!super::is_valid_runtime_dir(&link));
    }

    #[test]
    fn rejects_non_absolute_runtime_dir() {
        assert!(!super::is_valid_runtime_dir(Path::new("relative/path")));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_world_writable_runtime_dir() {
        let dir = TempDir::new().unwrap();
        crate::test_support::fs::set_permissions_for_test(dir.path(), 0o777);
        assert!(!super::is_valid_runtime_dir(dir.path()));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_socket_path_with_symlink_parent() {
        use std::os::unix::fs::symlink;
        let dir = TempDir::new().unwrap();
        let real_parent = dir.path().join("real-parent");
        std::fs::create_dir(&real_parent).unwrap();

        let link_parent = dir.path().join("link-parent");
        symlink(&real_parent, &link_parent).unwrap();
        let socket_path = link_parent.join("obsctl.sock");

        assert!(super::validate_socket_path(&socket_path).is_err());
    }

    #[test]
    fn rejects_file_as_runtime_dir() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(!super::is_valid_runtime_dir(file.path()));
    }

    #[test]
    fn parse_optional_server_socket_path_returns_none_for_absent_value() {
        assert_eq!(super::parse_optional_server_socket_path(None), Ok(None));
    }

    #[test]
    fn resolve_server_socket_path_returns_default_for_absent_value() {
        // Both calls read `XDG_RUNTIME_DIR`, and sibling tests in this module
        // set and unset it around their own bodies. Without the lock the two
        // reads can straddle one of those changes and disagree — which is a
        // flake in the test, not a fault in the code under test.
        let _lock = crate::test_support::env::test_env_lock()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        let resolved = super::resolve_server_socket_path(None).unwrap();
        assert_eq!(resolved, super::default_socket_path().unwrap());
    }

    #[test]
    fn parse_optional_server_socket_path_parses_present_value() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("obsctl.sock");
        let parsed = super::parse_optional_server_socket_path(path.to_str()).unwrap();
        assert_eq!(parsed, Some(path));
    }

    #[test]
    fn parse_optional_server_socket_path_rejects_invalid_present_value() {
        assert!(super::parse_optional_server_socket_path(Some("relative.sock")).is_err());
    }

    #[test]
    fn resolve_server_socket_path_rejects_invalid_present_value() {
        let err = super::resolve_server_socket_path(Some("relative.sock")).unwrap_err();
        assert!(
            err.to_string()
                .contains("socket path must be an absolute, non-symlink, private filesystem path")
        );
    }

    #[test]
    fn parse_server_socket_path_rejects_invalid_tokens() {
        let err = super::parse_server_socket_path("   ");
        assert!(matches!(
            err,
            Err(SocketPathValidationError::Token(
                crate::support::validation::ValidationError::Blank
            ))
        ));
    }

    #[test]
    fn parse_server_socket_path_rejects_control_characters() {
        assert!(matches!(
            super::parse_server_socket_path("/tmp/obsctl\t.sock"),
            Err(SocketPathValidationError::Token(
                crate::support::validation::ValidationError::ControlCharacters
            ))
        ));
    }

    #[test]
    fn parse_server_socket_path_rejects_wrapped_whitespace() {
        assert_eq!(
            super::parse_server_socket_path(" /tmp/obsctl.sock "),
            Err(SocketPathValidationError::LeadingTrailingWhitespace)
        );
    }

    #[test]
    fn parse_server_socket_path_rejects_excessive_length() {
        let path = format!(
            "/{}",
            "a".repeat(crate::support::validation::MAX_PATH_TOKEN_LENGTH)
        );
        let err = super::parse_server_socket_path(&path).unwrap_err();
        assert!(matches!(
            err,
            SocketPathValidationError::Token(
                crate::support::validation::ValidationError::MaxLengthExceeded(
                    crate::support::validation::MAX_PATH_TOKEN_LENGTH
                )
            )
        ));
    }

    #[test]
    fn parse_server_socket_path_rejects_relative_paths_with_reason() {
        assert_eq!(
            super::parse_server_socket_path("relative.sock"),
            Err(SocketPathValidationError::UnsafePath(
                "socket path must be absolute".to_string()
            ))
        );
    }

    #[test]
    fn validate_socket_path_rejects_relative_paths() {
        let err = super::validate_socket_path(Path::new("relative.sock")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(err.to_string(), "socket path must be absolute");
    }

    #[test]
    fn validate_socket_path_rejects_traversal_components() {
        let err = super::validate_socket_path(Path::new("/tmp/../obsctl.sock")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(err.to_string(), "socket path contains traversal components");
    }

    #[test]
    fn parse_server_socket_path_rejects_traversal_components() {
        let err = super::parse_server_socket_path("/tmp/../obsctl.sock");
        assert!(matches!(err, Err(SocketPathValidationError::UnsafePath(_))));
        assert_eq!(
            err.unwrap_err().to_string(),
            "socket path must be an absolute, non-symlink, private filesystem path: socket path contains traversal components"
        );
    }

    #[test]
    fn validate_socket_path_rejects_paths_without_filename() {
        let err = super::validate_socket_path(Path::new("/")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(err.to_string(), "socket path must include a filename");
    }
}
