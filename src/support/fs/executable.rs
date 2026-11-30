//! Whether an executable is safe to run.
//!
//! The file must be executable, not group- or world-writable, and free of
//! setuid, setgid, and sticky bits. Its owner is this user or root. Its parent
//! must not be group- or world-writable, unless that directory is sticky and
//! owned by root: a shared directory such as `/tmp` cannot replace another
//! user's file.

use std::path::Path;

#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};

use super::path::no_parent;

const ANY_EXEC: u32 = 0o111;
const GROUP_OR_OTHER_WRITE: u32 = 0o022;
const SPECIAL_MODE_BITS: u32 = 0o7000;
const STICKY: u32 = 0o1000;
const ROOT_UID: u32 = 0;

/// Why a file is not safe for this program to execute.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsecureExecutable {
    /// No execute bit set for anyone.
    NotExecutable,
    /// Writable by group or other, so someone else could swap its contents.
    GroupOrOtherWritable,
    /// setuid, setgid, or sticky. Nothing this program runs should carry these.
    SpecialModeBits,
    /// Owner is neither this user nor root.
    ForeignOwner,
    /// Parent is not a directory, or group or other can replace entries in it.
    WritableParent,
}

/// Mode, owner, and directory-ness of one inode.
///
/// `is_dir` is separate from `mode` because [`std::fs::symlink_metadata`] does
/// not follow the last component: a symlink to a directory is not a directory.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ModeOwner {
    mode: u32,
    uid: u32,
    is_dir: bool,
}

#[cfg(unix)]
impl ModeOwner {
    fn from_metadata(metadata: &std::fs::Metadata) -> Self {
        Self {
            mode: metadata.permissions().mode(),
            uid: metadata.uid(),
            is_dir: metadata.is_dir(),
        }
    }
}

/// Why [`check_executable_location`] refused a path.
#[cfg(unix)]
#[derive(Debug)]
pub enum ExecutableLocationError {
    Io(std::io::Error),
    Insecure(InsecureExecutable),
}

#[cfg(unix)]
impl From<std::io::Error> for ExecutableLocationError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// File mode and owner only.
///
/// Also call [`check_executable_location`]. A trusted file in a group-writable
/// directory can still be replaced. The caller passes metadata it already
/// loaded so the file checked and the file described stay the same inode.
#[cfg(unix)]
pub fn check_executable_permissions(
    metadata: &std::fs::Metadata,
) -> Result<(), InsecureExecutable> {
    file_trust(
        ModeOwner::from_metadata(metadata),
        crate::support::process::current_uid(),
    )
}

/// Parent of `path` must not let another user replace the executable.
///
/// The parent is stated with [`std::fs::symlink_metadata`], so a symlink in the
/// final component is not treated as the directory it points at.
#[cfg(unix)]
pub fn check_executable_location(path: &Path) -> Result<(), ExecutableLocationError> {
    let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    else {
        return Err(ExecutableLocationError::Io(no_parent()));
    };
    let metadata = std::fs::symlink_metadata(parent)?;
    parent_trust(ModeOwner::from_metadata(&metadata)).map_err(ExecutableLocationError::Insecure)
}

#[cfg(all(unix, test))]
fn executable_trust(
    file: ModeOwner,
    parent: ModeOwner,
    euid: u32,
) -> Result<(), InsecureExecutable> {
    file_trust(file, euid)?;
    parent_trust(parent)
}

#[cfg(unix)]
fn file_trust(file: ModeOwner, euid: u32) -> Result<(), InsecureExecutable> {
    if file.mode & ANY_EXEC == 0 {
        return Err(InsecureExecutable::NotExecutable);
    }
    if file.mode & GROUP_OR_OTHER_WRITE != 0 {
        return Err(InsecureExecutable::GroupOrOtherWritable);
    }
    if file.mode & SPECIAL_MODE_BITS != 0 {
        return Err(InsecureExecutable::SpecialModeBits);
    }
    if file.uid != ROOT_UID && file.uid != euid {
        return Err(InsecureExecutable::ForeignOwner);
    }
    Ok(())
}

#[cfg(unix)]
fn parent_trust(parent: ModeOwner) -> Result<(), InsecureExecutable> {
    if !parent.is_dir {
        return Err(InsecureExecutable::WritableParent);
    }
    let foreign_write = parent.mode & GROUP_OR_OTHER_WRITE != 0;
    let sticky_root = parent.mode & STICKY != 0 && parent.uid == ROOT_UID;
    if foreign_write && !sticky_root {
        return Err(InsecureExecutable::WritableParent);
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::path::Path;

    use super::{
        InsecureExecutable, ModeOwner, check_executable_location, check_executable_permissions,
        executable_trust,
    };

    fn file(mode: u32, uid: u32) -> ModeOwner {
        ModeOwner {
            mode,
            uid,
            is_dir: false,
        }
    }

    fn directory(mode: u32, uid: u32) -> ModeOwner {
        ModeOwner {
            mode,
            uid,
            is_dir: true,
        }
    }

    #[test]
    fn executable_trust_covers_owner_and_parent() {
        let euid = 1_000;
        let root = 0;
        let foreign = 42;
        let ok = Ok(());
        let cases = [
            (file(0o755, euid), directory(0o755, euid), ok),
            (file(0o755, root), directory(0o755, root), ok),
            (file(0o755, euid), directory(0o755, root), ok),
            (
                file(0o755, foreign),
                directory(0o755, euid),
                Err(InsecureExecutable::ForeignOwner),
            ),
            (
                file(0o755, euid),
                directory(0o775, euid),
                Err(InsecureExecutable::WritableParent),
            ),
            (
                file(0o755, euid),
                directory(0o707, root),
                Err(InsecureExecutable::WritableParent),
            ),
            (file(0o755, euid), directory(0o1777, root), ok),
            (
                file(0o755, euid),
                directory(0o1777, euid),
                Err(InsecureExecutable::WritableParent),
            ),
            (
                file(0o755, euid),
                directory(0o0777, root),
                Err(InsecureExecutable::WritableParent),
            ),
            (file(0o755, euid), directory(0o1755, euid), ok),
            (
                file(0o755, euid),
                file(0o755, root),
                Err(InsecureExecutable::WritableParent),
            ),
            (
                file(0o644, euid),
                directory(0o755, euid),
                Err(InsecureExecutable::NotExecutable),
            ),
            (
                file(0o775, euid),
                directory(0o755, euid),
                Err(InsecureExecutable::GroupOrOtherWritable),
            ),
            (
                file(0o4755, root),
                directory(0o755, root),
                Err(InsecureExecutable::SpecialModeBits),
            ),
        ];

        for (index, (executable, parent, expected)) in cases.into_iter().enumerate() {
            assert_eq!(
                executable_trust(executable, parent, euid),
                expected,
                "case {index}"
            );
        }
    }

    #[test]
    fn owned_executable_in_private_directory_passes_both_checks() {
        let dir = tempfile::tempdir().unwrap();
        crate::test_support::fs::set_permissions_for_test(dir.path(), 0o700);
        let path = dir.path().join("obsctl");
        std::fs::write(&path, b"#!/bin/sh\n").unwrap();
        crate::test_support::fs::set_permissions_for_test(&path, 0o755);

        let metadata = std::fs::symlink_metadata(&path).unwrap();
        assert!(check_executable_permissions(&metadata).is_ok());
        assert!(check_executable_location(&path).is_ok());
    }

    #[test]
    fn location_rejects_group_writable_parent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("obsctl");
        std::fs::write(&path, b"#!/bin/sh\n").unwrap();
        crate::test_support::fs::set_permissions_for_test(dir.path(), 0o770);

        let err = check_executable_location(&path).unwrap_err();
        assert!(matches!(
            err,
            super::ExecutableLocationError::Insecure(InsecureExecutable::WritableParent)
        ));
    }

    #[test]
    fn location_rejects_symlink_parent() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = dir.path().join("link");
        symlink(&real, &link).unwrap();
        let path = link.join("obsctl");
        std::fs::write(&path, b"#!/bin/sh\n").unwrap();

        let err = check_executable_location(&path).unwrap_err();
        assert!(matches!(
            err,
            super::ExecutableLocationError::Insecure(InsecureExecutable::WritableParent)
        ));
    }

    #[test]
    fn location_rejects_a_path_with_no_parent() {
        let err = check_executable_location(Path::new("obsctl")).unwrap_err();
        assert!(matches!(err, super::ExecutableLocationError::Io(_)));
    }
}
