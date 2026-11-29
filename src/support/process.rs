//! Facts about the running process.

/// The effective user id of this process.
///
/// Two things depend on this being the *real* answer and not a guess:
/// `is_private_dir_metadata` decides a directory belongs to us by comparing its
/// owner against this value, and `ipc::socket_path` builds the default socket
/// path `/tmp/obsctl-{uid}/obsctl.sock` from it. Do not infer the id by stat-ing
/// `/proc/self` or the *current working directory*: on a system without procfs,
/// a user whose shell sits in a world-owned directory would be reported as
/// uid 0 (root). The ownership check and the socket path would then be computed
/// from the same wrong number, so they would agree with each other and the
/// guard would pass. `geteuid()` is the kernel answering about this process; it
/// cannot fail and has no fallback path.
pub fn current_uid() -> u32 {
    // SAFETY: `geteuid` reads a field of the calling process. It takes no
    // arguments, touches no memory we own, and is documented as always
    // succeeding, so there is no error case and nothing to invalidate.
    unsafe { libc::geteuid() }
}
