//! Path checks: symlinks, traversal, regular files.

use std::io::{self};
use std::path::Path;

/// The three refusals this module issues most often, each built in one place
/// so its kind and its wording cannot drift between call sites. Callers match
/// on `ErrorKind`, so a guard that reported the wrong kind would be silently
/// tolerated somewhere it should not be.
pub(super) fn symlink_rejected() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "path is symbolic link")
}

pub(super) fn no_parent() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "path has no parent")
}

pub(super) fn not_regular_file() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "path is not a regular file")
}

pub fn has_symlink(path: &Path) -> bool {
    let mut cursor = Path::new("").to_path_buf();
    for component in path.components() {
        cursor.push(component);
        if let Ok(metadata) = std::fs::symlink_metadata(&cursor)
            && metadata.file_type().is_symlink()
        {
            return true;
        }
    }
    false
}

pub fn has_path_traversal(path: &Path) -> bool {
    path.as_os_str()
        .to_string_lossy()
        .split(['/', '\\'])
        .any(|component| matches!(component, "." | ".."))
}

pub fn ensure_path_not_symlink(path: &Path) -> io::Result<()> {
    if has_symlink(path) {
        return Err(symlink_rejected());
    }
    Ok(())
}

pub fn ensure_regular_file(path: &Path) -> io::Result<()> {
    ensure_regular_file_with_metadata(path).map(|_| ())
}

pub fn ensure_regular_file_with_metadata(path: &Path) -> io::Result<std::fs::Metadata> {
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() {
        return Err(symlink_rejected());
    }
    if !metadata.is_file() {
        return Err(not_regular_file());
    }
    Ok(metadata)
}
