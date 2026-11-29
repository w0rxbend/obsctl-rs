//! Owner-only directories and the looser check for config, backups and logs.

use std::fs::{self as stdfs};
use std::io::{self};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use super::path::{ensure_path_not_symlink, has_symlink, no_parent, symlink_rejected};
use crate::support::process::current_uid;

const PERMISSION_BITS: u32 = 0o777;
const OTHER_WRITE: u32 = 0o002;
const GROUP_WRITE: u32 = 0o020;
/// Group or other read/execute. Write bits are reported on their own.
const FOREIGN_ACCESS: u32 = 0o055;

/// How strict a directory must be before obsctl trusts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirTrust {
    /// Owner is this user, and group and other have no permission bits.
    /// Socket parents and `XDG_RUNTIME_DIR`.
    OwnerOnly,
    /// Owner is this user, and neither group nor other can write.
    /// Config, backup and log directories.
    NoForeignWrite,
}

/// Which rule a directory failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirTrustFailure {
    NotDirectory,
    Symlink,
    ForeignOwner,
    GroupWritable,
    OtherWritable,
    /// Group or other can read or execute. Only [`DirTrust::OwnerOnly`].
    ForeignAccess,
}

/// A directory that passed [`DirTrust`], or the one miss this release still allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirTrustOk {
    Trusted,
    /// Group can write. Returned only for [`DirTrust::NoForeignWrite`].
    GroupWritable,
}

/// Why [`ensure_dir_trust`] refused a path.
#[derive(Debug)]
pub enum DirTrustError {
    Io(io::Error),
    Policy {
        failure: DirTrustFailure,
        mode: u32,
        owner: u32,
    },
}

impl std::fmt::Display for DirTrustFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let reason = match self {
            Self::NotDirectory => rust_i18n::t!("fs.dir.reason.not_directory"),
            Self::Symlink => rust_i18n::t!("fs.dir.reason.symlink"),
            Self::ForeignOwner => rust_i18n::t!("fs.dir.reason.foreign_owner"),
            Self::GroupWritable => rust_i18n::t!("fs.dir.reason.group_writable"),
            Self::OtherWritable => rust_i18n::t!("fs.dir.reason.other_writable"),
            Self::ForeignAccess => rust_i18n::t!("fs.dir.reason.foreign_access"),
        };
        write!(formatter, "{reason}")
    }
}

impl std::fmt::Display for DirTrustError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Policy { failure, .. } => failure.fmt(formatter),
        }
    }
}

impl std::error::Error for DirTrustError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Policy { .. } => None,
        }
    }
}

impl From<io::Error> for DirTrustError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Debug, Clone, Copy)]
struct DirFacts {
    is_dir: bool,
    is_symlink: bool,
    mode: u32,
    uid: u32,
}

impl DirFacts {
    fn from_metadata(metadata: &std::fs::Metadata) -> Self {
        Self {
            is_dir: metadata.is_dir(),
            is_symlink: metadata.file_type().is_symlink(),
            mode: metadata.permissions().mode(),
            uid: metadata.uid(),
        }
    }
}

fn classify(facts: DirFacts, trust: DirTrust, euid: u32) -> Result<DirTrustOk, DirTrustFailure> {
    if facts.is_symlink {
        return Err(DirTrustFailure::Symlink);
    }
    if !facts.is_dir {
        return Err(DirTrustFailure::NotDirectory);
    }
    if facts.uid != euid {
        return Err(DirTrustFailure::ForeignOwner);
    }

    let mode = facts.mode & PERMISSION_BITS;
    if mode & OTHER_WRITE != 0 {
        return Err(DirTrustFailure::OtherWritable);
    }
    if mode & GROUP_WRITE != 0 {
        // shortcut: NoForeignWrite group-write warns instead of failing, reject it in a later release
        return match trust {
            DirTrust::OwnerOnly => Err(DirTrustFailure::GroupWritable),
            DirTrust::NoForeignWrite => Ok(DirTrustOk::GroupWritable),
        };
    }
    if trust == DirTrust::OwnerOnly && mode & FOREIGN_ACCESS != 0 {
        return Err(DirTrustFailure::ForeignAccess);
    }
    Ok(DirTrustOk::Trusted)
}

pub(super) fn into_io_denial(error: DirTrustError, path: &Path) -> io::Error {
    match error {
        DirTrustError::Io(error) => error,
        DirTrustError::Policy {
            failure,
            mode,
            owner,
        } => io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{} (path={}, mode={:o}, owner={}, expected_owner={}, reason={failure})",
                rust_i18n::t!("fs.dir.not_private"),
                path.display(),
                mode & 0o7777,
                owner,
                current_uid(),
            ),
        ),
    }
}

/// Log the first-release warning when `outcome` is group write.
pub fn warn_if_group_writable(path: &Path, outcome: DirTrustOk) {
    if outcome == DirTrustOk::GroupWritable {
        tracing::warn!(
            "{}",
            rust_i18n::t!("fs.dir.group_writable", path = path.display())
        );
    }
}

pub fn is_private_dir_metadata(metadata: &std::fs::Metadata) -> bool {
    classify(
        DirFacts::from_metadata(metadata),
        DirTrust::OwnerOnly,
        current_uid(),
    )
    .is_ok_and(|outcome| outcome == DirTrustOk::Trusted)
}

/// Require `trust` of an existing directory.
///
/// [`DirTrust::NoForeignWrite`] returns [`DirTrustOk::GroupWritable`] instead of
/// an error when group write is the only miss.
pub fn ensure_dir_trust(path: &Path, trust: DirTrust) -> Result<DirTrustOk, DirTrustError> {
    if has_symlink(path) {
        return Err(symlink_rejected().into());
    }

    let metadata = std::fs::symlink_metadata(path)?;
    let facts = DirFacts::from_metadata(&metadata);
    classify(facts, trust, current_uid()).map_err(|failure| DirTrustError::Policy {
        failure,
        mode: facts.mode,
        owner: facts.uid,
    })
}

pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    ensure_dir_trust(path, DirTrust::OwnerOnly)
        .map(|_| ())
        .map_err(|error| into_io_denial(error, path))
}

fn prepare_parent(path: &Path) -> Result<&Path, DirTrustError> {
    let parent = path.parent().ok_or_else(no_parent)?;
    ensure_path_not_symlink(parent)?;
    if !parent.exists() {
        std::fs::create_dir_all(parent)?;
        secure_permissions(parent, 0o700)?;
    }
    Ok(parent)
}

/// Create `path`'s parent as `0700` when it is missing, then apply `trust`.
pub fn ensure_parent_dir(path: &Path, trust: DirTrust) -> Result<DirTrustOk, DirTrustError> {
    let parent = prepare_parent(path)?;
    ensure_dir_trust(parent, trust)
}

pub fn ensure_private_parent(path: &Path) -> io::Result<()> {
    ensure_parent_dir(path, DirTrust::OwnerOnly)
        .map(|_| ())
        .map_err(|error| into_io_denial(error, path.parent().unwrap_or(path)))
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

#[cfg(test)]
mod tests {
    use super::{
        DirFacts, DirTrust, DirTrustFailure, DirTrustOk, classify, current_uid, ensure_dir_trust,
        is_private_dir_metadata,
    };

    fn metadata_of_mode(mode: u32) -> std::fs::Metadata {
        let dir = tempfile::tempdir().unwrap();
        crate::test_support::fs::set_permissions_for_test(dir.path(), mode);
        std::fs::symlink_metadata(dir.path()).unwrap()
    }

    fn dir_with_mode(mode: u32) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        crate::test_support::fs::set_permissions_for_test(dir.path(), mode);
        dir
    }

    #[test]
    fn mode_0700_is_a_private_directory() {
        assert!(is_private_dir_metadata(&metadata_of_mode(0o700)));
    }

    #[test]
    fn mode_0770_is_not_a_private_directory() {
        assert!(!is_private_dir_metadata(&metadata_of_mode(0o770)));
    }

    #[test]
    fn mode_0775_is_not_a_private_directory() {
        assert!(!is_private_dir_metadata(&metadata_of_mode(0o775)));
    }

    #[test]
    fn mode_0755_is_not_owner_only() {
        assert!(!is_private_dir_metadata(&metadata_of_mode(0o755)));
        let dir = dir_with_mode(0o755);
        let error = ensure_dir_trust(dir.path(), DirTrust::OwnerOnly).unwrap_err();
        assert!(
            error.to_string().contains("group or others have access"),
            "{error}"
        );
    }

    #[test]
    fn mode_0755_has_no_foreign_write() {
        let dir = dir_with_mode(0o755);
        assert_eq!(
            ensure_dir_trust(dir.path(), DirTrust::NoForeignWrite).unwrap(),
            DirTrustOk::Trusted
        );
    }

    #[test]
    fn mode_0775_is_a_group_write_warning_for_shared_directories() {
        let dir = dir_with_mode(0o775);
        assert_eq!(
            ensure_dir_trust(dir.path(), DirTrust::NoForeignWrite).unwrap(),
            DirTrustOk::GroupWritable
        );
    }

    #[test]
    fn mode_0777_is_rejected_for_shared_directories() {
        let dir = dir_with_mode(0o777);
        let error = ensure_dir_trust(dir.path(), DirTrust::NoForeignWrite).unwrap_err();
        assert!(error.to_string().contains("others can write"), "{error}");
    }

    #[test]
    fn foreign_owner_is_rejected() {
        let facts = DirFacts {
            is_dir: true,
            is_symlink: false,
            mode: 0o700,
            uid: current_uid().wrapping_add(1),
        };
        assert_eq!(
            classify(facts, DirTrust::OwnerOnly, current_uid()),
            Err(DirTrustFailure::ForeignOwner)
        );
        assert_eq!(
            classify(facts, DirTrust::NoForeignWrite, current_uid()),
            Err(DirTrustFailure::ForeignOwner)
        );
    }

    #[test]
    fn open_append_accepts_a_group_writable_directory() {
        let parent = dir_with_mode(0o775);
        let path = parent.path().join("obsctl.log");
        assert!(crate::support::fs::open_append_private_no_follow(&path).is_ok());
    }
}
