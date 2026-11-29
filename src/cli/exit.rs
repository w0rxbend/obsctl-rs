//! The exit code and message for a local failure that has no more specific code.

use rust_i18n::t;

/// Exit code for a local failure the error table has no specific class for.
///
/// It is the same `1` that `ObsctlError::exit_code()` assigns to its
/// unclassified variants (`Io`, `ServiceInstallFailed`, ...). Named once here
/// so the handful of local paths that mean "generic failure" cannot drift apart
/// from each other or from the README's Exit Codes table.
pub(super) const GENERIC_LOCAL_FAILURE_EXIT_CODE: i32 = 1;

/// Print `message` as an error and hand back the generic failure exit code.
///
/// Used by the local (non-proxy) commands, which all report failure the same
/// way; proxy commands go through `PublicErrorCode::exit_code` instead.
pub(super) fn fail(message: impl std::fmt::Display) -> i32 {
    eprintln!("{}", t!("common.error", message = message));
    GENERIC_LOCAL_FAILURE_EXIT_CODE
}
