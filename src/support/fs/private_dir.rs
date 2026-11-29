//! Owner-only directories and file modes.

use std::fs::{self as stdfs};
use std::io::{self};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use super::path::{ensure_path_not_symlink, has_symlink, no_parent, symlink_rejected};
use crate::support::process::current_uid;

pub fn is_private_dir_metadata(metadata: &std::fs::Metadata) -> bool {
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return false;
    }

    #[cfg(unix)]
    {
        let mode = metadata.permissions().mode();
        let uid = metadata.uid();
        mode & 0o002 == 0 && uid == current_uid()
    }

    #[cfg(not(unix))]
    {
        true
    }
}

pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    if has_symlink(path) {
        return Err(symlink_rejected());
    }

    let metadata = std::fs::symlink_metadata(path)?;
    if !is_private_dir_metadata(&metadata) {
        #[cfg(unix)]
        let details = format!(
            " (path={}, mode={:o}, owner={}, expected_owner={})",
            path.display(),
            metadata.permissions().mode() & 0o7777,
            metadata.uid(),
            current_uid()
        );
        #[cfg(not(unix))]
        let details = format!(" (path={})", path.display());
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("path is not a private directory{details}"),
        ));
    }

    Ok(())
}

pub fn ensure_private_parent(path: &Path) -> io::Result<()> {
    let parent = path.parent().ok_or_else(no_parent)?;

    ensure_path_not_symlink(parent)?;

    let created = !parent.exists();
    if created {
        std::fs::create_dir_all(parent)?;
        secure_permissions(parent, 0o700)?;
    }

    ensure_private_dir(parent)?;

    Ok(())
}

pub fn secure_permissions(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        stdfs::set_permissions(path, stdfs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

/// Make sure `dir` is an owner-only directory, creating it (and checking its
/// parent) when it does not exist yet.
pub fn ensure_private_dir_created(dir: &Path) -> io::Result<()> {
    if dir.exists() {
        ensure_private_dir(dir)
    } else {
        // `ensure_private_parent` creates and checks the parent of the path
        // it is given, so hand it a path inside `dir`.
        ensure_private_parent(&dir.join(".probe"))
    }
}
