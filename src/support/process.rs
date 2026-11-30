//! Facts about the running process.

/// The effective user id of this process.
///
/// Directory trust checks compare an owner against this value. Do not infer
/// the id by stat-ing `/proc/self` or the current working directory: on a
/// system without procfs, a user whose shell sits in a world-owned directory
/// would be reported as uid 0 (root), and the ownership check would then pass
/// for a directory that user does not own. `geteuid()` is the kernel answering
/// about this process; it cannot fail and has no fallback path.
pub fn current_uid() -> u32 {
    // SAFETY: `geteuid` reads a field of the calling process. It takes no
    // arguments, touches no memory we own, and is documented as always
    // succeeding, so there is no error case and nothing to invalidate.
    unsafe { libc::geteuid() }
}
