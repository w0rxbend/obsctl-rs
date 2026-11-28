//! The `server.socket_path` config field, resolved to the path the daemon
//! binds. Shared by validation (`schema`) and loading (`loader`), which is
//! why it lives in neither.
//!
//! Resolving still touches the filesystem through `platform::socket_path`
//! (an existing parent must be a private directory).

use crate::domain::errors::ObsctlError;
use crate::domain::result::Result;
use crate::platform::socket_path::resolve_server_socket_path;

/// Resolve the daemon socket path from the `server.socket_path` config field.
///
/// The `server.socket_path` prefix on the error message is the config field
/// name as the user wrote it, so a rejected path points at the line to fix.
/// That prefix is asserted by tests here and in `cli::router`; keep it.
pub(crate) fn resolve_configured_socket_path(
    configured: Option<&str>,
) -> Result<std::path::PathBuf> {
    resolve_server_socket_path(configured)
        .map_err(|error| ObsctlError::ConfigInvalid(format!("server.socket_path {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_configured_socket_path_prefixes_the_config_field_name() {
        let err = resolve_configured_socket_path(Some("relative.sock"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("server.socket_path"));
    }
}
