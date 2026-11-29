//! The socket file's life: made ready before the daemon binds, and removed
//! after it stops, never taking one a live daemon still owns.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::FileTypeExt as _;

use super::policy::{ensure_private_socket_parent, ensure_socket_file, socket_parent_is_private};
use crate::platform::socket_path::{require_absolute, validate_socket_path};
use crate::support;

/// Why a socket path could not be made ready for the daemon to bind.
///
/// `Display` is the line the daemon logs before exiting; the wording is part
/// of what operators search their logs for, so keep it.
#[derive(Debug)]
pub enum SocketPrepareError {
    /// The parent directory is missing and could not be created private, or
    /// exists and is not private.
    UnsafeParent { path: PathBuf, error: io::Error },
    /// The path itself fails the socket-path policy.
    InvalidPath { path: PathBuf, error: io::Error },
    /// A daemon is already listening there, or the file there cannot be
    /// cleared.
    Occupied(String),
}

impl std::fmt::Display for SocketPrepareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsafeParent { path, error } => {
                write!(f, "Refusing to use socket path {}: {error}", path.display())
            }
            Self::InvalidPath { path, error } => {
                write!(f, "Invalid socket path {}: {error}", path.display())
            }
            Self::Occupied(error) => write!(f, "Socket path occupied by live server: {error}"),
        }
    }
}

/// Get `socket_path` ready for a daemon to bind: a private parent directory
/// exists, the path itself is one this process is willing to use, and nothing
/// is left over from a previous run.
///
/// The three ways this can fail are three different pieces of socket-file
/// policy; [`SocketPrepareError`]'s `Display` words each one beside the rule it
/// explains rather than in the daemon's startup code.
pub async fn prepare(socket_path: &Path) -> Result<(), SocketPrepareError> {
    if let Err(error) = ensure_private_socket_parent(socket_path) {
        return Err(SocketPrepareError::UnsafeParent {
            path: socket_path.to_path_buf(),
            error,
        });
    }

    if let Err(error) = validate_socket_path(socket_path) {
        return Err(SocketPrepareError::InvalidPath {
            path: socket_path.to_path_buf(),
            error,
        });
    }

    // A socket file left behind by a crashed daemon must be cleared, but one
    // belonging to a daemon that is still running must not be.
    if socket_path.exists()
        && let Err(error) = try_remove_stale_socket(socket_path).await
    {
        return Err(SocketPrepareError::Occupied(error));
    }

    Ok(())
}

/// Remove the socket file a daemon is finished with.
///
/// Distinct from [`prepare`]'s stale-socket handling in one respect only: this
/// runs on the way out, when the socket being ours is not in question, so it
/// does not probe for a live server first. Everything after that decision is
/// shared — see [`remove_socket_file_if_stale`].
pub fn cleanup(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(parent) => support::fs::ensure_private_dir(parent)?,
        None => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "socket path has no parent",
            ));
        }
    }

    remove_socket_file_if_stale(path)
}

/// Clear a socket file left behind by a daemon that is no longer running.
///
/// The liveness probe is the whole point: a socket file on disk says nothing
/// about whether anyone is listening on it, and the two cases need opposite
/// treatment. Connecting is the only way to tell them apart — a connection that
/// is accepted means a live server owns this path and this process must not
/// start; a refusal or a timeout means the file outlived its daemon and is safe
/// to unlink.
async fn try_remove_stale_socket(path: &Path) -> Result<(), String> {
    // Checked first, and separately from the rest, so that a relative path is
    // told it is relative rather than being asked about a parent directory
    // that means nothing without a working directory to resolve against.
    require_absolute(path).map_err(|error| error.to_string())?;

    if !socket_parent_is_private(path) {
        return Err("socket parent is not private".to_string());
    }

    // Validates the path as well as the file: one check, not two.
    validate_socket_file_for_cleanup(path).map_err(|error| error.to_string())?;

    const LIVENESS_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);

    match tokio::time::timeout(
        LIVENESS_PROBE_TIMEOUT,
        tokio::net::UnixStream::connect(path),
    )
    .await
    {
        Ok(Ok(_)) => Err(format!(
            "live server is already running at {}",
            path.display()
        )),
        _ => remove_socket_file_if_stale(path).map_err(|error| error.to_string()),
    }
}

/// Check one more time that `path` is a socket file worth touching, then
/// unlink it.
///
/// The two steps are one function because of the gap between them. However
/// recently a caller validated this path, another process can replace it in the
/// meantime, so the check has to sit as close to the delete as it can — and
/// `remove_with_type_guard` re-reads the metadata a third time for the same
/// reason. A file that has vanished at either step is success, not an error:
/// both callers wanted it gone, and something else getting there first counts.
fn remove_socket_file_if_stale(path: &Path) -> io::Result<()> {
    match validate_socket_file_for_cleanup(path) {
        Ok(()) => {}
        Err(SocketFileValidation::File(error)) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(());
        }
        Err(SocketFileValidation::Path(error)) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid socket path for cleanup: {error}"),
            ));
        }
        Err(SocketFileValidation::File(error)) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid socket file for cleanup: {error}"),
            ));
        }
    }

    match support::fs::remove_with_type_guard(
        path,
        |metadata| metadata.file_type().is_socket(),
        "socket",
    ) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Why a path that should hold a live IPC socket cannot be treated as one.
///
/// The two cases are kept apart for [`remove_socket_file_if_stale`], which
/// tolerates a `File` error meaning "already gone" but not a `Path` error
/// meaning "this is not a path we are willing to touch". Callers that only need
/// to report the problem use the `Display` impl.
enum SocketFileValidation {
    Path(io::Error),
    File(io::Error),
}

impl std::fmt::Display for SocketFileValidation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Path(error) | Self::File(error) => error.fmt(f),
        }
    }
}

fn validate_socket_file_for_cleanup(path: &Path) -> Result<(), SocketFileValidation> {
    validate_socket_path(path).map_err(SocketFileValidation::Path)?;
    ensure_socket_file(path).map_err(SocketFileValidation::File)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    /// The daemon logs these lines verbatim; they are pinned.
    #[test]
    fn prepare_errors_read_as_before() {
        use super::SocketPrepareError;
        use std::io;

        let path = PathBuf::from("/run/obsctl/obsctl.sock");
        let error = || io::Error::other("not private");
        assert_eq!(
            SocketPrepareError::UnsafeParent {
                path: path.clone(),
                error: error()
            }
            .to_string(),
            "Refusing to use socket path /run/obsctl/obsctl.sock: not private"
        );
        assert_eq!(
            SocketPrepareError::InvalidPath {
                path,
                error: error()
            }
            .to_string(),
            "Invalid socket path /run/obsctl/obsctl.sock: not private"
        );
        assert_eq!(
            SocketPrepareError::Occupied("live server is already running".to_string()).to_string(),
            "Socket path occupied by live server: live server is already running"
        );
    }

    // ---- Socket file lifecycle ----
    //
    // These moved here from `server::daemon` along with the code they cover.
    // They are tests of socket-file policy — what this daemon may delete, and
    // when — not of the daemon's own lifecycle, and policy and its tests read
    // better in one place.

    #[cfg(unix)]
    #[tokio::test]
    async fn stale_socket_check_rejects_symlink_paths() {
        use std::os::unix::fs::symlink;

        let dir = crate::test_support::fs::private_tempdir();
        let real = dir.path().join("real.sock");
        let link = dir.path().join("link.sock");
        symlink(&real, &link).unwrap();

        let result = super::try_remove_stale_socket(&link).await;
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), "socket path is symbolic link");
    }

    #[tokio::test]
    async fn stale_socket_check_rejects_non_socket_files() {
        use std::io::Write;

        let dir = crate::test_support::fs::private_tempdir();
        let file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        let path = file.path().to_path_buf();
        let mut out = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        out.write_all(b"not a socket").unwrap();

        let result = super::try_remove_stale_socket(&path).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("not a socket"));
        assert!(path.exists());
    }

    #[tokio::test]
    async fn stale_socket_check_rejects_relative_paths() {
        let path = PathBuf::from("relative.sock");
        let result = super::try_remove_stale_socket(&path).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("absolute"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stale_socket_check_removes_stale_listener_socket() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("stale.sock");

        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        drop(listener);

        let result = super::try_remove_stale_socket(&path).await;
        assert!(result.is_ok());
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stale_socket_check_rejects_unsafe_socket_parent() {
        let dir = crate::test_support::fs::private_tempdir();
        let parent = dir.path().join("unsafe-parent");
        std::fs::create_dir(&parent).unwrap();
        crate::test_support::fs::set_permissions_for_test(&parent, 0o777);
        let path = parent.join("obsctl.sock");
        std::fs::write(&path, b"payload").unwrap();

        let error = super::try_remove_stale_socket(&path).await.unwrap_err();
        assert!(error.contains("socket parent is not private"));
        assert!(path.exists());
    }

    #[test]
    fn cleanup_rejects_non_socket_paths() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("not-a-socket.txt");
        std::fs::write(&path, b"payload").unwrap();

        let error = super::cleanup(&path).unwrap_err();
        let message = format!("{error}");
        assert!(message.contains("not a socket"));
        assert!(path.exists());
    }

    #[test]
    fn cleanup_noop_when_path_missing() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("missing.sock");

        super::cleanup(&path).unwrap();
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_rejects_broken_symlink() {
        use std::os::unix::fs::symlink;

        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("link.sock");
        let target = dir.path().join("missing.sock");
        symlink(&target, &path).unwrap();

        let error = super::cleanup(&path).unwrap_err();
        let message = format!("{error}");
        assert!(message.contains("invalid socket path for cleanup"));
        assert!(std::fs::symlink_metadata(&path).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_rejects_unsafe_socket_parent() {
        let dir = crate::test_support::fs::private_tempdir();
        let parent = dir.path().join("unsafe-parent");
        std::fs::create_dir(&parent).unwrap();
        crate::test_support::fs::set_permissions_for_test(&parent, 0o777);
        let path = parent.join("obsctl.sock");
        std::fs::write(&path, b"payload").unwrap();

        let error = super::cleanup(&path).unwrap_err();
        let message = format!("{error}");
        assert!(message.contains("not a private directory"));
        assert!(path.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cleanup_removes_stale_socket() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("stale.sock");

        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        drop(listener);

        super::cleanup(&path).unwrap();
        assert!(!path.exists());
    }
}
