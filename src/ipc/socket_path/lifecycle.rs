//! The socket file's life: made ready before the daemon binds, and removed
//! after it stops. The instance lock, not a connect probe, decides who owns it.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::FileTypeExt as _;

use super::policy::{ensure_private_socket_parent, ensure_socket_file};
use crate::platform::socket_path::validate_socket_path;
use crate::support;
use crate::support::fs::{TryExclusiveLockError, try_lock_exclusive};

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
            Self::Occupied(error) => {
                write!(
                    f,
                    "{}",
                    rust_i18n::t!("ipc.socket.occupied", error = error.as_str())
                )
            }
        }
    }
}

/// Exclusive claim on one socket path, held for as long as this process may
/// bind or remove it.
///
/// The lock file is `<socket-path>.lock`, in the socket's parent, mode 0600.
/// Closing this value releases the claim. Without it, two daemons can both
/// decide the socket file is stale and both bind it.
#[derive(Debug)]
pub struct InstanceLock {
    socket_path: PathBuf,
    _guard: crate::support::fs::ExclusiveLock,
}

impl InstanceLock {
    pub(crate) fn socket_path(&self) -> &Path {
        &self.socket_path
    }
}

/// Get `socket_path` ready for a daemon to bind: a private parent directory
/// exists, the path itself is one this process is willing to use, and this
/// process holds the instance lock. The caller keeps the lock until after
/// [`cleanup`].
///
/// The three ways this can fail are three different pieces of socket-file
/// policy; [`SocketPrepareError`]'s `Display` words each one beside the rule it
/// explains rather than in the daemon's startup code.
pub async fn prepare(socket_path: &Path) -> Result<InstanceLock, SocketPrepareError> {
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

    // Before any probe. The loser never deletes or binds.
    let lock = acquire_instance_lock(socket_path)?;

    // The lock is the ownership test. A socket still on disk did not take it.
    // Connecting only decides whether to log that a listener was replaced.
    if socket_path.exists() {
        if listener_accepts(socket_path).await {
            tracing::warn!(
                "{}",
                rust_i18n::t!(
                    "ipc.socket.replacing_listener",
                    path = socket_path.display().to_string()
                )
            );
        }
        unlink_socket_file(socket_path)
            .map_err(|error| SocketPrepareError::Occupied(error.to_string()))?;
    }

    Ok(lock)
}

/// Remove the socket file a daemon is finished with.
///
/// `lock` is the claim from [`prepare`]. Removal runs while that claim is
/// still held, so a second daemon cannot bind the path between the unlink and
/// the exit. Drop the lock only after this returns.
pub fn cleanup(lock: &InstanceLock) -> io::Result<()> {
    let path = lock.socket_path();
    match path.parent() {
        Some(parent) => support::fs::ensure_private_dir(parent)?,
        None => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "socket path has no parent",
            ));
        }
    }

    unlink_socket_file(path)
}

fn instance_lock_path(socket_path: &Path) -> PathBuf {
    let mut file_name = socket_path
        .file_name()
        .expect("socket path was validated to include a file name")
        .to_os_string();
    file_name.push(".lock");
    socket_path.with_file_name(file_name)
}

fn acquire_instance_lock(socket_path: &Path) -> Result<InstanceLock, SocketPrepareError> {
    let lock_path = instance_lock_path(socket_path);
    match try_lock_exclusive(&lock_path) {
        Ok(guard) => Ok(InstanceLock {
            socket_path: socket_path.to_path_buf(),
            _guard: guard,
        }),
        Err(TryExclusiveLockError::Contended) => Err(SocketPrepareError::Occupied(
            rust_i18n::t!(
                "ipc.socket.already_running",
                path = socket_path.display().to_string()
            )
            .to_string(),
        )),
        Err(TryExclusiveLockError::Io(error)) => Err(SocketPrepareError::InvalidPath {
            path: lock_path,
            error,
        }),
    }
}

/// How long a connect may sit before the socket is treated as not accepting.
/// A stale file fails at once; this only bounds a listener that never answers.
const LIVENESS_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);

async fn listener_accepts(path: &Path) -> bool {
    matches!(
        tokio::time::timeout(
            LIVENESS_PROBE_TIMEOUT,
            tokio::net::UnixStream::connect(path),
        )
        .await,
        Ok(Ok(_))
    )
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
fn unlink_socket_file(path: &Path) -> io::Result<()> {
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
/// The two cases are kept apart for [`unlink_socket_file`], which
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

        let message = super::prepare(&link).await.unwrap_err().to_string();
        assert!(
            message.contains("socket path is symbolic link"),
            "{message}"
        );
        assert!(std::fs::symlink_metadata(&link).is_ok());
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

        let message = super::prepare(&path).await.unwrap_err().to_string();
        assert!(message.contains("not a socket"), "{message}");
        assert!(path.exists());
    }

    #[tokio::test]
    async fn stale_socket_check_rejects_relative_paths() {
        let path = PathBuf::from("relative.sock");
        let message = super::prepare(&path).await.unwrap_err().to_string();
        assert!(message.contains("absolute"), "{message}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stale_socket_check_removes_stale_listener_socket() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("stale.sock");

        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        drop(listener);

        let _lock = super::prepare(&path)
            .await
            .expect("stale socket is removed");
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

        let message = super::prepare(&path).await.unwrap_err().to_string();
        assert!(message.contains("not a private directory"), "{message}");
        assert!(path.exists());
    }

    #[tokio::test]
    async fn cleanup_rejects_non_socket_paths() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("not-a-socket.txt");
        let lock = super::prepare(&path).await.expect("no socket yet");
        std::fs::write(&path, b"payload").unwrap();

        let error = super::cleanup(&lock).unwrap_err();
        let message = format!("{error}");
        assert!(message.contains("not a socket"));
        assert!(path.exists());
    }

    #[tokio::test]
    async fn cleanup_noop_when_path_missing() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("missing.sock");
        let lock = super::prepare(&path).await.expect("missing socket");

        super::cleanup(&lock).unwrap();
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cleanup_rejects_broken_symlink() {
        use std::os::unix::fs::symlink;

        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("link.sock");
        let lock = super::prepare(&path)
            .await
            .expect("path is not a symlink yet");
        let target = dir.path().join("missing.sock");
        symlink(&target, &path).unwrap();

        let error = super::cleanup(&lock).unwrap_err();
        let message = format!("{error}");
        assert!(message.contains("invalid socket path for cleanup"));
        assert!(std::fs::symlink_metadata(&path).is_ok());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cleanup_rejects_unsafe_socket_parent() {
        let dir = crate::test_support::fs::private_tempdir();
        let parent = dir.path().join("parent");
        std::fs::create_dir(&parent).unwrap();
        crate::test_support::fs::set_permissions_for_test(&parent, 0o700);
        let path = parent.join("obsctl.sock");
        let lock = super::prepare(&path).await.expect("parent starts private");
        std::fs::write(&path, b"payload").unwrap();
        crate::test_support::fs::set_permissions_for_test(&parent, 0o777);

        let error = super::cleanup(&lock).unwrap_err();
        let message = format!("{error}");
        assert!(message.contains("not a private directory"), "{message}");
        assert!(path.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cleanup_removes_stale_socket() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("stale.sock");
        let lock = super::prepare(&path).await.expect("no socket yet");

        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        drop(listener);

        super::cleanup(&lock).unwrap();
        assert!(!path.exists());
    }

    /// Two prepares in one process must not both succeed. The stale-socket
    /// probe used to let that happen: neither side was listening yet, so each
    /// deleted the socket and bound it.
    #[tokio::test]
    async fn a_second_prepare_fails_while_the_first_holds_the_lock() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("obsctl.sock");

        let first = super::prepare(&path).await.expect("the first prepare");
        let message = super::prepare(&path).await.unwrap_err().to_string();

        assert!(
            message.contains("live server is already running"),
            "{message}"
        );
        assert!(message.contains(&path.display().to_string()), "{message}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("obsctl.sock.lock"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        drop(first);
        super::prepare(&path)
            .await
            .expect("the lock can be taken again once it is released");
    }

    /// A socket that still accepts connections is not proof another `prepare`
    /// lost the race. Once this process holds the instance lock, the file is
    /// leftover and has to go.
    #[cfg(unix)]
    #[tokio::test]
    async fn prepare_removes_a_listening_socket_while_it_holds_the_lock() {
        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("obsctl.sock");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();

        let _lock = super::prepare(&path)
            .await
            .expect("the lock, not the probe, decides");
        assert!(!path.exists(), "the listening socket was left in place");
        drop(listener);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn prepare_refuses_a_symlinked_lock_file() {
        use std::os::unix::fs::symlink;

        let dir = crate::test_support::fs::private_tempdir();
        let path = dir.path().join("obsctl.sock");
        let lock_path = dir.path().join("obsctl.sock.lock");
        let target = dir.path().join("elsewhere");
        std::fs::write(&target, b"x").unwrap();
        symlink(&target, &lock_path).unwrap();

        let message = super::prepare(&path).await.unwrap_err().to_string();
        assert!(
            !message.contains("already running"),
            "a symlink is not a live server: {message}"
        );
        assert!(message.contains("symbolic link"), "{message}");
        assert!(
            std::fs::symlink_metadata(&lock_path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"x");
    }
}
