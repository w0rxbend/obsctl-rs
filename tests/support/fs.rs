//! Filesystem fixtures.

use tempfile::TempDir;

/// A fresh temp directory with mode 0700: the config loader refuses a parent
/// directory other users could write to.
pub fn private_tempdir() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    directory
}
