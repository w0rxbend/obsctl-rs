//! File-permission setup for unit tests.

use std::path::Path;

/// Tests deliberately apply permissive modes (e.g. 0o777) to dirs and files
/// inside a tempdir to exercise the production code's rejection paths; the
/// relaxed permissions never leave the tempdir.
pub(crate) fn set_permissions_for_test(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap(); // NOSONAR
    }
}
