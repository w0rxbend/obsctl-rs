//! Cross-process advisory locks on a sidecar file.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

use super::path::ensure_path_not_symlink;

/// Holds an exclusive advisory lock until dropped (closing the file releases
/// it). Advisory only: it excludes other processes that take the same lock,
/// not ones that write the file without asking. On network filesystems the
/// lock may not be honoured at all.
#[derive(Debug)]
pub struct ExclusiveLock {
    _file: File,
}

/// Why [`try_lock_exclusive`] did not take the lock.
#[derive(Debug)]
pub(crate) enum TryExclusiveLockError {
    /// Another open file description already holds the exclusive lock.
    Contended,
    Io(io::Error),
}

/// Block until this process holds the exclusive lock on `path`, creating the
/// lock file owner-only (0600) if it is missing. A symlink at `path` is
/// refused rather than followed.
pub fn lock_exclusive(path: &Path) -> io::Result<ExclusiveLock> {
    let file = open_lock_file(path)?;
    file.lock()?;
    Ok(ExclusiveLock { _file: file })
}

/// Take the exclusive lock without waiting. [`TryExclusiveLockError::Contended`]
/// is the other holder; the caller decides whether that is fatal.
pub(crate) fn try_lock_exclusive(path: &Path) -> Result<ExclusiveLock, TryExclusiveLockError> {
    let file = open_lock_file(path).map_err(TryExclusiveLockError::Io)?;
    match file.try_lock() {
        Ok(()) => Ok(ExclusiveLock { _file: file }),
        Err(std::fs::TryLockError::WouldBlock) => Err(TryExclusiveLockError::Contended),
        Err(std::fs::TryLockError::Error(error)) => Err(TryExclusiveLockError::Io(error)),
    }
}

/// Create or open the lock file without following a symlink, then force mode
/// 0600. `OpenOptions::mode` only applies when the file is created, and umask
/// can only clear bits, so an existing file still needs an explicit chmod.
fn open_lock_file(path: &Path) -> io::Result<File> {
    ensure_path_not_symlink(path)?;

    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;

    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    let file = options.open(path)?;
    super::secure_permissions(path, 0o600)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn a_second_holder_waits_for_the_first_to_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml.lock");
        let first = lock_exclusive(&path).unwrap();

        let (tx, rx) = mpsc::channel();
        let contender = {
            let path = path.clone();
            std::thread::spawn(move || {
                let _second = lock_exclusive(&path).unwrap();
                tx.send(()).unwrap();
            })
        };
        assert!(
            rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "the lock was taken twice"
        );
        drop(first);
        rx.recv_timeout(Duration::from_secs(5))
            .expect("the waiter gets the lock once it is released");
        contender.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_lock_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml.lock");
        let _lock = lock_exclusive(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
