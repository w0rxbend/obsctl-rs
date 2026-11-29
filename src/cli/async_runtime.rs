//! The tokio runtime the long-running modes are driven by.

use rust_i18n::t;

use crate::domain::errors::ObsctlError;

/// Build the async runtime the TUI and the daemon both need.
///
/// The failure message names which of the two was being started, so it is
/// built here where `context` is in hand rather than at the call site. What
/// travels back to the caller is an `ObsctlError`, so the exit code comes from
/// the documented local classification instead of a literal `1` repeated at
/// each call site.
pub(super) fn tokio_runtime(context: &str) -> Result<tokio::runtime::Runtime, ObsctlError> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| {
            eprintln!(
                "{}",
                t!(
                    "common.error",
                    message = t!(
                        "cli.runtime.async_start_failed",
                        context = context,
                        error = error.to_string()
                    )
                )
            );
            ObsctlError::Io(error)
        })
}
