//! Writing, reading, removing and rotating files without following links: the
//! temp-file-and-rename write, the no-follow read, the type-guarded remove.

use std::fs::{self as stdfs, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::path::PathBuf;

use super::path::{ensure_path_not_symlink, no_parent, not_regular_file};
use super::private_dir::{DirTrust, ensure_dir_trust, ensure_parent_dir, into_io_denial};

fn accept_shared_dir(path: &Path) -> io::Result<()> {
    ensure_dir_trust(path, DirTrust::NoForeignWrite)
        .map(|_| ())
        .map_err(|error| into_io_denial(error, path))
}

fn accept_shared_parent(path: &Path) -> io::Result<()> {
    ensure_parent_dir(path, DirTrust::NoForeignWrite)
        .map(|_| ())
        .map_err(|error| into_io_denial(error, path.parent().unwrap_or(path)))
}

fn ensure_atomic_target_safe(path: &Path, parent: &Path) -> io::Result<()> {
    ensure_path_not_symlink(path)?;
    accept_shared_dir(parent)?;
    Ok(())
}

pub fn read_file_no_follow(path: &Path) -> io::Result<String> {
    ensure_path_not_symlink(path)?;

    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW);

    let mut file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(not_regular_file());
    }

    let mut content = String::new();
    file.read_to_string(&mut content)?;
    Ok(content)
}

/// [`read_file_no_follow`] for a file that must not exceed `max_bytes`:
/// anything larger is refused (`InvalidData`) instead of read into memory.
pub fn read_file_no_follow_limited(path: &Path, max_bytes: u64) -> io::Result<String> {
    ensure_path_not_symlink(path)?;

    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW);

    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(not_regular_file());
    }
    let too_large = || io::Error::new(io::ErrorKind::InvalidData, "file is larger than allowed");
    if metadata.len() > max_bytes {
        return Err(too_large());
    }
    // Bounded again while reading, in case the file grows after the check.
    let mut content = String::new();
    file.take(max_bytes + 1).read_to_string(&mut content)?;
    if content.len() as u64 > max_bytes {
        return Err(too_large());
    }
    Ok(content)
}

pub fn remove_with_type_guard<F>(path: &Path, expected: F, what: &str) -> io::Result<()>
where
    F: Fn(&std::fs::Metadata) -> bool,
{
    let parent = path.parent().ok_or_else(no_parent)?;

    accept_shared_dir(parent)?;
    ensure_path_not_symlink(path)?;

    let current = stdfs::symlink_metadata(path)?;
    if !expected(&current) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path is not a {what}"),
        ));
    }

    let (temp_handle, temp) = create_secure_temp_file_in(parent, "obsctl-remove-guard", 0o600)?;
    drop(temp_handle);
    // From here on every `return` leaves `temp` behind, and dropping it removes
    // the file. Nothing below has to remember to clean up.

    ensure_atomic_target_safe(path, parent)?;

    if let Err(err) = stdfs::rename(path, temp.path()) {
        return match err.kind() {
            io::ErrorKind::NotFound => Ok(()),
            _ => Err(err),
        };
    }

    let metadata = stdfs::symlink_metadata(temp.path())?;

    if !expected(&metadata) {
        // The entry is now sitting at the temp path under our control. Put it
        // back where it came from; only if that fails does the drop guard get
        // to delete it, which is the same choice the previous code made.
        if let Some(error) = stdfs::rename(temp.path(), path).err() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("path is not a {what} and could not restore original entry: {error}"),
            ));
        }

        // The entry is back where it belongs, so the temp name is free again.
        let _ = temp.keep();
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path is not a {what}"),
        ));
    }

    // The caller asked for the entry to be gone, and a failure to remove it is
    // the caller's business, so this stays an explicit fallible step rather
    // than being left to the guard, whose own removal ignores errors.
    stdfs::remove_file(temp.path())?;
    Ok(())
}

/// A temporary file that deletes itself when it goes out of scope.
///
/// The atomic-write path creates a temp file and then runs several safety
/// checks before renaming it over the real destination. Every one of those
/// checks can bail out, and each bail-out has to delete the temp file first.
/// Spelled out by hand that was four removals in one function and five in the
/// other — one of them written longhand instead of calling the local helper —
/// so adding an early return later could silently leave a
/// `.<prefix>.<random>.tmp` file in the user's config or state directory.
///
/// With a guard the deletion happens on every exit from the scope, including a
/// panic, and the one path that must *not* delete (the successful rename, which
/// has already moved the file away) opts out by calling [`TempFile::keep`].
pub(super) struct TempFile {
    path: PathBuf,
    /// `false` once the file is no longer ours to remove.
    armed: bool,
}

impl TempFile {
    pub(super) fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Stop guarding the file and hand its path back.
    ///
    /// Called immediately after the rename that turns the temp file into the
    /// real destination file: at that point nothing exists at the temp path any
    /// more, and blindly removing that name could delete a file some other
    /// process has since created there.
    pub(super) fn keep(mut self) -> PathBuf {
        self.armed = false;
        std::mem::take(&mut self.path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.armed {
            let _ = stdfs::remove_file(&self.path);
        }
    }
}

/// Create a fresh, private temporary file in `dir`.
///
/// Returns the open handle together with a [`TempFile`] guard: the file is
/// removed as soon as the guard is dropped, so a caller only has to remember
/// the *one* case where it should survive.
pub(super) fn create_secure_temp_file_in(
    dir: &Path,
    name_prefix: &str,
    mode: u32,
) -> io::Result<(File, TempFile)> {
    for _ in 0..1024 {
        let suffix: u64 = rand::random();
        let tmp_path = dir.join(format!(".{name_prefix}.{suffix:016x}.tmp"));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(mode);
        }

        match options.open(&tmp_path) {
            Ok(file) => {
                let guard = TempFile::new(tmp_path);

                return Ok((file, guard));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }

    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate temporary file name",
    ))
}

/// What to do when the destination already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overwrite {
    Replace,
    Refuse,
}

/// An atomic file write: the content goes to a private temp file in the
/// destination's directory, is synced, and is renamed over the destination.
#[derive(Debug, Clone, Copy)]
pub struct AtomicWrite<'a> {
    /// Name prefix of the temp file, so a leftover is recognisable.
    pub tmp_prefix: &'a str,
    /// Permission bits of the written file.
    pub mode: u32,
    pub overwrite: Overwrite,
}

impl<'a> AtomicWrite<'a> {
    /// An owner-only (0600) file that replaces whatever is there.
    pub fn private(tmp_prefix: &'a str) -> Self {
        Self {
            tmp_prefix,
            mode: 0o600,
            overwrite: Overwrite::Replace,
        }
    }

    /// Write `contents` to `path`.
    pub fn write_bytes(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        self.write_with(path, |tmp| tmp.write_all(contents))
    }

    pub fn write_with<F>(&self, path: &Path, mut write: F) -> io::Result<()>
    where
        F: FnMut(&mut File) -> io::Result<()>,
    {
        let parent = path.parent().ok_or_else(no_parent)?;

        accept_shared_parent(path)?;

        // `tmp_guard` removes the temporary file on every path out of this function
        // except a successful publish, which disarms the guard before returning.
        let (mut tmp, tmp_guard) = create_secure_temp_file_in(parent, self.tmp_prefix, self.mode)?;

        if let Err(err) = write(&mut tmp) {
            drop(tmp);
            return Err(err);
        }
        tmp.flush()?;
        tmp.sync_all()?;
        drop(tmp);

        // Re-check destination safety immediately before the name is published.
        ensure_atomic_target_safe(path, parent)?;
        match self.overwrite {
            Overwrite::Refuse => link_exclusive(tmp_guard, path)?,
            Overwrite::Replace => rename_replace(tmp_guard, path)?,
        }
        // The bytes are already synced. The directory entry is not durable
        // until the parent directory itself is synced.
        sync_parent_dir(parent)?;
        Ok(())
    }
}

/// Publish with `link(2)`. An existing name fails with [`io::ErrorKind::AlreadyExists`]
/// and is left untouched; `rename` would replace whatever appeared after the checks.
fn link_exclusive(tmp_guard: TempFile, path: &Path) -> io::Result<()> {
    stdfs::hard_link(tmp_guard.path(), path)?;
    let unlinked = stdfs::remove_file(tmp_guard.path());
    // The temp name is no longer ours. A later `remove` could delete a file
    // that reused it.
    let _ = tmp_guard.keep();
    unlinked
}

fn rename_replace(tmp_guard: TempFile, path: &Path) -> io::Result<()> {
    match stdfs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => return Err(not_regular_file()),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    stdfs::rename(tmp_guard.path(), path)?;
    let _ = tmp_guard.keep();
    Ok(())
}

fn sync_parent_dir(parent: &Path) -> io::Result<()> {
    let directory = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let file = File::open(directory)?;
    file.sync_all()
}

/// When `path` is a regular file larger than `max_bytes`, rename it to
/// the same file name plus `.1`, replacing a previous regular file of that
/// name.
///
/// A missing `path` is left missing. A symlink at either name is refused
/// and nothing is renamed. The parent must already exist and must not be
/// writable by others; this does not create it.
pub fn rotate_regular_file_if_larger(path: &Path, max_bytes: u64) -> io::Result<()> {
    if regular_file_len(path)?.is_none_or(|len| len <= max_bytes) {
        return Ok(());
    }
    let rotated = rotated_sibling(path)?;
    let parent = nonempty_parent(path)?;
    // The size check above is not the directory entry `rename` publishes.
    accept_shared_dir(parent)?;
    if regular_file_len(path)?.is_none_or(|len| len <= max_bytes) {
        return Ok(());
    }
    ensure_path_not_symlink(&rotated)?;
    // `rename` of a file onto another link to itself does nothing, which
    // would leave the oversized log in place. Drop that extra link first.
    unlink_same_file(path, &rotated)?;
    stdfs::rename(path, &rotated)?;
    sync_parent_dir(parent)
}

fn regular_file_len(path: &Path) -> io::Result<Option<u64>> {
    ensure_path_not_symlink(path)?;
    match stdfs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(Some(metadata.len())),
        Ok(_) => Err(not_regular_file()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn unlink_same_file(path: &Path, rotated: &Path) -> io::Result<()> {
    let dest = match stdfs::symlink_metadata(rotated) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return Err(not_regular_file()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let source = stdfs::symlink_metadata(path)?;
    if same_file(&source, &dest) {
        stdfs::remove_file(rotated)?;
    }
    Ok(())
}

fn same_file(left: &stdfs::Metadata, right: &stdfs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    left.dev() == right.dev() && left.ino() == right.ino()
}

fn rotated_sibling(path: &Path) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or_else(no_parent)?;
    let mut rotated_name = name.to_os_string();
    rotated_name.push(".1");
    Ok(nonempty_parent(path)?.join(rotated_name))
}

fn nonempty_parent(path: &Path) -> io::Result<&Path> {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => Ok(parent),
        Some(_) => Ok(Path::new(".")),
        None => Err(no_parent()),
    }
}

/// Open `path` for appending, creating the file owner-only (`0600`) and
/// without following a symlink at `path`.
///
/// A missing parent is created owner-only (`0700`). An existing parent must
/// be owned by this user and not writable by others. Group write is still
/// accepted; the caller warns.
pub fn open_append_private_no_follow(path: &Path) -> io::Result<File> {
    if path.parent().is_some() {
        accept_shared_parent(path)?;
    }
    ensure_path_not_symlink(path)?;

    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;

    let file = {
        let mut options = OpenOptions::new();
        options.create(true).append(true).write(true);
        #[cfg(unix)]
        options.mode(0o600);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW);
        options.open(path)?
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "log path is not a regular file",
        ));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}
