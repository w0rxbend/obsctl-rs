//! Hardened filesystem helpers: every raw mutation obsctl does goes through
//! here. One facade, so `support::fs::X` paths hold.

mod atomic;
mod executable;
mod lock;
mod path;
mod private_dir;

pub use atomic::*;
pub use executable::*;
pub use lock::{ExclusiveLock, lock_exclusive};
pub(crate) use lock::{TryExclusiveLockError, try_lock_exclusive};
pub use path::*;
pub use private_dir::*;

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::FileTypeExt as _;
    use tempfile::tempdir;

    #[test]
    fn has_path_traversal_detects_dot_components() {
        assert!(has_path_traversal(Path::new("/tmp/./foo")));
        assert!(has_path_traversal(Path::new("/tmp/../foo")));
        assert!(!has_path_traversal(Path::new("/tmp/foo/bar")));
        assert!(!has_path_traversal(Path::new("/")));
    }

    #[test]
    fn write_atomic_with_temp_file_writes_file_atomically() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let prefix = "obsctl-test";

        AtomicWrite::private(prefix)
            .write_with(&path, |tmp| {
                use std::io::Write as _;
                tmp.write_all(b"hello")
            })
            .unwrap();

        let value = std::fs::read_to_string(&path).unwrap();
        assert_eq!(value, "hello");
        let metadata = std::fs::metadata(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn write_atomic_with_temp_file_rejects_overwrite_when_not_allowed() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(&path, "existing").unwrap();

        let err = AtomicWrite {
            tmp_prefix: "obsctl-test",
            mode: 0o600,
            overwrite: Overwrite::Refuse,
        }
        .write_with(&path, |tmp| {
            use std::io::Write as _;
            tmp.write_all(b"updated")
        })
        .unwrap_err();

        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "existing");
        assert_eq!(count_temp_files(dir.path(), "obsctl-test"), 0);
    }

    #[test]
    fn write_atomic_refuse_keeps_a_file_created_before_publish() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let err = AtomicWrite {
            tmp_prefix: "obsctl-test",
            mode: 0o600,
            overwrite: Overwrite::Refuse,
        }
        .write_with(&path, |tmp| {
            std::fs::write(&path, "racer").unwrap();
            use std::io::Write as _;
            tmp.write_all(b"loser")
        })
        .unwrap_err();

        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "racer");
        assert_eq!(count_temp_files(dir.path(), "obsctl-test"), 0);
    }

    #[test]
    fn write_atomic_refuse_creates_once_then_rejects() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let write = AtomicWrite {
            tmp_prefix: "obsctl-test",
            mode: 0o600,
            overwrite: Overwrite::Refuse,
        };
        write.write_bytes(&path, b"first").unwrap();
        let err = write.write_bytes(&path, b"second").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first");
        assert_eq!(count_temp_files(dir.path(), "obsctl-test"), 0);
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_with_temp_file_refuses_overwrite_of_non_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().unwrap();
        let path = dir.path().join("not-a-file");
        let _ = std::fs::create_dir(&path);
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));

        let err = AtomicWrite::private("obsctl-test")
            .write_with(&path, |tmp| {
                use std::io::Write as _;
                tmp.write_all(b"updated")
            })
            .unwrap_err();

        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert!(path.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_with_temp_file_refuses_unsafe_parent() {
        let dir = tempdir().unwrap();
        let parent = dir.path().join("unsafe");
        std::fs::create_dir(&parent).unwrap();
        crate::test_support::fs::set_permissions_for_test(&parent, 0o777);
        let path = parent.join("config.yml");

        let err = AtomicWrite::private("obsctl-test")
            .write_with(&path, |tmp| {
                use std::io::Write as _;
                tmp.write_all(b"updated")
            })
            .unwrap_err();

        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(!path.exists());

        assert_eq!(count_temp_files(dir.path(), "obsctl-test"), 0);
    }

    #[cfg(unix)]
    #[test]
    fn create_secure_temp_file_in_sets_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().unwrap();
        let (tmp, guard) = create_secure_temp_file_in(dir.path(), "obsctl-perm", 0o600).unwrap();
        let mode = tmp.metadata().unwrap().permissions().mode();
        drop(tmp);
        assert_eq!(mode & 0o777, 0o600);
        let path = guard.path().to_path_buf();
        assert!(path.exists());
        drop(guard);
        assert!(!path.exists(), "dropping the guard must remove the file");
    }

    #[cfg(unix)]
    #[test]
    fn kept_temp_file_survives_the_guard() {
        let dir = tempdir().unwrap();
        let (tmp, guard) = create_secure_temp_file_in(dir.path(), "obsctl-keep", 0o600).unwrap();
        drop(tmp);

        let path = guard.keep();
        assert!(path.exists(), "keep() must disarm the removal");
        let _ = std::fs::remove_file(&path);
    }

    /// Count leftover `.<prefix>.<random>.tmp` files in `dir`.
    ///
    /// Several tests assert that a failed atomic write leaves nothing behind.
    fn count_temp_files(dir: &Path, prefix: &str) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                let name = name.to_string_lossy();
                name.starts_with(&format!(".{prefix}.")) && name.ends_with(".tmp")
            })
            .count()
    }

    #[cfg(unix)]
    #[test]
    fn remove_with_type_guard_rejects_symlink_path() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let real = dir.path().join("real.txt");
        let link = dir.path().join("link.txt");
        std::fs::write(&real, "payload").unwrap();
        symlink(&real, &link).unwrap();

        let result = remove_with_type_guard(
            &link,
            |metadata| metadata.file_type().is_file(),
            "regular file",
        );
        assert!(result.is_err());
        assert_eq!(
            result.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert!(link.exists());
        assert!(real.exists());
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_with_temp_file_rejects_overwrite_of_symlink_destination() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let target = dir.path().join("real-target");
        let link = dir.path().join("link.yml");
        std::fs::write(&target, "version: 1\n").unwrap();
        symlink(&target, &link).unwrap();

        let err = AtomicWrite::private("obsctl-unsafe-link")
            .write_with(&link, |tmp| {
                use std::io::Write as _;
                tmp.write_all(b"updated")
            })
            .unwrap_err();

        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(count_temp_files(dir.path(), "obsctl-unsafe-link"), 0);
    }

    #[test]
    fn write_atomic_with_temp_file_cleans_temp_on_write_failure() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let _ = AtomicWrite::private("obsctl-temp-cleanup")
            .write_with(&path, |_tmp| Err(std::io::Error::other("boom")))
            .err();

        assert_eq!(count_temp_files(dir.path(), "obsctl-temp-cleanup"), 0);
    }

    #[cfg(unix)]
    #[test]
    fn ensure_regular_file_with_metadata_rejects_symlink_and_non_file_paths() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let file = dir.path().join("unit");
        std::fs::write(&file, "data").unwrap();
        assert!(ensure_regular_file_with_metadata(&file).is_ok());

        let real_dir = dir.path().join("dir");
        std::fs::create_dir(&real_dir).unwrap();
        assert_eq!(
            ensure_regular_file_with_metadata(&real_dir)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidInput
        );

        let link = dir.path().join("link");
        symlink(&file, &link).unwrap();
        assert_eq!(
            ensure_regular_file_with_metadata(&link).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }

    #[cfg(unix)]
    #[test]
    fn ensure_regular_file_with_metadata_returns_metadata() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let file = dir.path().join("unit");
        std::fs::write(&file, "data").unwrap();
        let metadata = ensure_regular_file_with_metadata(&file).unwrap();
        assert!(metadata.is_file());

        let link = dir.path().join("link");
        symlink(&file, &link).unwrap();
        assert_eq!(
            ensure_regular_file_with_metadata(&link).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );

        let err = ensure_regular_file_with_metadata(dir.path()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_with_temp_file_rejects_symlink_paths() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let real = dir.path().join("real.yml");
        let link = dir.path().join("link.yml");
        std::fs::write(&real, "real").unwrap();
        symlink(&real, &link).unwrap();

        assert!(
            AtomicWrite::private("obsctl-test")
                .write_with(&link, |tmp| {
                    use std::io::Write as _;
                    tmp.write_all(b"evil")
                })
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn read_file_no_follow_rejects_symlink_path() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let real = dir.path().join("real");
        let link = dir.path().join("link");
        std::fs::write(&real, "ok").unwrap();
        symlink(&real, &link).unwrap();

        assert!(matches!(
            read_file_no_follow(&link).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
                | std::io::ErrorKind::PermissionDenied
                | std::io::ErrorKind::Other
        ));
    }

    #[test]
    fn read_file_no_follow_rejects_non_file_path() {
        let dir = tempdir().unwrap();
        let path = dir.path();
        let err = read_file_no_follow(path).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[cfg(unix)]
    #[test]
    fn remove_with_type_guard_refuses_non_matching_type() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("regular.txt");
        std::fs::write(&path, "payload").unwrap();

        let err =
            remove_with_type_guard(&path, |metadata| metadata.file_type().is_socket(), "socket")
                .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert!(path.exists());

        assert_eq!(count_temp_files(dir.path(), "obsctl-remove-guard"), 0);
    }

    #[cfg(unix)]
    #[test]
    fn ensure_private_parent_rejects_symlinked_ancestor_without_creating_path() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let real_parent = dir.path().join("real-parent");
        let link_parent = dir.path().join("link-parent");
        let nested_target = link_parent.join("child");

        std::fs::create_dir(&real_parent).unwrap();
        symlink(&real_parent, &link_parent).unwrap();

        let err = ensure_private_parent(&nested_target);
        assert_eq!(
            err.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert!(!nested_target.exists());
        assert!(std::fs::metadata(&real_parent).is_ok());
    }
}
