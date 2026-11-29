//! Whether a socket path is one this process will bind or dial: checked at the
//! moment of use, on top of the location policy in `platform::socket_path`.

use std::io;
use std::path::Path;

#[cfg(unix)]
use std::os::unix::fs::FileTypeExt as _;
use tokio::net::UnixListener;

use crate::platform::socket_path::{require_absolute, validate_socket_path};
use crate::support;

pub fn ensure_private_socket_parent(path: &Path) -> io::Result<()> {
    require_absolute(path)?;
    support::fs::ensure_private_parent(path)
}

/// Fail unless `path` is a Unix socket, without following a symlink there.
pub fn ensure_socket_file(path: &Path) -> io::Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.file_type().is_socket() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path exists and is not a socket: {path:?}"),
        ));
    }
    Ok(())
}

/// Whether the directory that would hold `path` is one only this user can
/// write to.
///
/// A typed answer, rather than a search of an `io::Error`'s message for the
/// words "not a private directory". That wording belongs to
/// `support::fs::ensure_private_dir`, two modules away, so rewording it would
/// silently change whether the daemon is willing to delete a socket file
/// sitting in a world-writable directory.
///
/// A path with no parent at all (`/`) counts as not private: there is no
/// directory to judge, and refusing is the safe answer.
pub(super) fn socket_parent_is_private(path: &Path) -> bool {
    path.parent()
        .is_some_and(|parent| support::fs::ensure_private_dir(parent).is_ok())
}

/// Reject a socket path that is not safe to bind.
///
/// `stage` is the prefix of the error message, which says which of the two
/// checks in [`bind_private_listener`] refused the path.
fn check_socket_path(path: &Path, stage: &str) -> io::Result<()> {
    validate_socket_path(path)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, format!("{stage}: {error}")))
}

/// Bind a listener at `path` that only this user can reach: a private parent
/// directory, a path that passes the policy before and after that directory
/// is prepared, and a socket file left with mode 0600.
pub fn bind_private_listener(path: &Path) -> io::Result<UnixListener> {
    // Checked twice on purpose: preparing the parent directory can change
    // what the path resolves to, so the second check covers the path the
    // listener is about to bind rather than the one that was asked for.
    check_socket_path(path, "unsafe socket path")?;
    ensure_private_socket_parent(path)?;
    check_socket_path(path, "unsafe socket path after directory preparation")?;

    let listener = UnixListener::bind(path)?;
    ensure_socket_file(path)?;
    support::fs::secure_permissions(path, 0o600)?;
    Ok(listener)
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use tempfile::TempDir;

    #[cfg(unix)]
    #[test]
    fn ensure_private_socket_parent_creates_private_directory() {
        use std::os::unix::fs::PermissionsExt;

        let base = private_tmp_dir();
        let dir = base.path().join("parent");
        let socket_path = dir.join("obsctl.sock");

        super::ensure_private_socket_parent(&socket_path).unwrap();
        let metadata = std::fs::symlink_metadata(&dir).unwrap();
        assert!(metadata.is_dir());
        assert_eq!(metadata.permissions().mode() & 0o777, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn ensure_private_socket_parent_rejects_group_writable_directory() {
        let base = private_tmp_dir();
        let parent = base.path().join("group-writable");
        std::fs::create_dir(&parent).unwrap();
        crate::test_support::fs::set_permissions_for_test(&parent, 0o770);
        let socket_path = parent.join("obsctl.sock");

        let error = super::ensure_private_socket_parent(&socket_path).unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("not a private directory"),
            "a 0770 socket parent must be refused: {message}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn ensure_private_socket_parent_rejects_missing_unsafe_ancestor_symlink() {
        use std::os::unix::fs::symlink;

        let tmp = private_tmp_dir();
        let base = tmp.path();
        let real_base = base.join("real");
        let linked_parent = base.join("linked-parent");
        std::fs::create_dir(&real_base).unwrap();
        symlink(&real_base, &linked_parent).unwrap();
        let socket_path = base
            .join("linked-parent")
            .join("does-not-exist")
            .join("obsctl.sock");

        let result = super::ensure_private_socket_parent(&socket_path);
        assert!(result.is_err());
    }

    /// A fresh 0700 directory directly under `/tmp`, removed on drop.
    #[cfg(unix)]
    fn private_tmp_dir() -> TempDir {
        let dir = tempfile::Builder::new()
            .prefix("obsctl-")
            .tempdir_in("/tmp")
            .unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn ensure_socket_file_rejects_non_socket_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("not-a-socket.txt");
        std::fs::write(&path, b"payload").unwrap();

        let error = super::ensure_socket_file(&path).unwrap_err();
        let message = format!("{error}");
        assert!(message.contains("not a socket"));
    }

    #[cfg(unix)]
    #[test]
    fn ensure_socket_file_rejects_missing_path() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.sock");

        let error = super::ensure_socket_file(&missing).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn ensure_socket_file_accepts_a_socket_and_rejects_files_and_links() {
        use std::os::unix::fs::symlink;
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().unwrap();

        let socket_path = dir.path().join("socket");
        let listener = UnixListener::bind(&socket_path).unwrap();
        assert!(super::ensure_socket_file(&socket_path).is_ok());
        drop(listener);

        let regular_path = dir.path().join("regular");
        std::fs::write(&regular_path, "payload").unwrap();
        assert_eq!(
            super::ensure_socket_file(&regular_path).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );

        let link = dir.path().join("socket-link");
        symlink(&socket_path, &link).unwrap();
        assert_eq!(
            super::ensure_socket_file(&link).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
    }
}
