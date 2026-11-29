//! Facts about the running process.

/// The effective user id of this process.
///
/// Two things depend on this being the *real* answer and not a guess:
/// `is_private_dir_metadata` decides a directory belongs to us by comparing its
/// owner against this value, and `ipc::socket_path` builds the default socket
/// path `/tmp/obsctl-{uid}/obsctl.sock` from it. An earlier version inferred the
/// id by stat-ing `/proc/self` and, when that was unavailable, the *current
/// working directory* — so a user whose shell sat in a world-owned directory on
/// a system without procfs was reported as uid 0 (root). Both the ownership
/// check and the socket path were then computed from the same wrong number, so
/// they agreed with each other and the guard passed. `geteuid()` is the kernel
/// answering about this process; it cannot fail and has no fallback path.
pub fn current_uid() -> u32 {
    #[cfg(unix)]
    {
        // SAFETY: `geteuid` reads a field of the calling process. It takes no
        // arguments, touches no memory we own, and is documented as always
        // succeeding, so there is no error case and nothing to invalidate.
        unsafe { libc::geteuid() }
    }

    #[cfg(not(unix))]
    {
        0
    }
}
