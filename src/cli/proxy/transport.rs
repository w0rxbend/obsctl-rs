//! Sending one proxy command to the daemon.

use std::path::PathBuf;

use rust_i18n::t;
use tokio::runtime::Runtime;

use super::report::print_envelope;
use crate::domain::names::checked_target;
use crate::error::ObsctlError;
use crate::ipc::error::IpcError;
use crate::ipc::protocol::{CommandPayload, ServerMessage, validate_command_name};
use crate::ipc::unix_client::{IpcClient, send_command_within_timeout};
use crate::service::hints::{INSTALL_SERVICE, START_DAEMON, SYSTEMCTL_ENABLE};

impl ProxyCtx {
    fn rt() -> Result<Runtime, ObsctlError> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(ObsctlError::Io)
    }

    async fn send(&self, payload: CommandPayload) -> Result<ServerMessage, ObsctlError> {
        // Only "nobody is listening" gets the start-the-daemon hint; a socket
        // path the client refused keeps its own reason (still exit 3).
        let mut client =
            IpcClient::connect(&self.socket_path)
                .await
                .map_err(|error| match error {
                    IpcError::ServerUnavailable { socket_path, .. } => {
                        ObsctlError::ServerUnavailable {
                            socket_path,
                            message: server_unavailable_hint(),
                        }
                    }
                    other => other.into(),
                })?;
        send_command_within_timeout(&mut client, payload)
            .await
            .map_err(ObsctlError::from)
    }

    /// Send `payload`, then hand a successful result to `render`.
    ///
    /// Everything except the rendering — command-name validation, building the
    /// runtime, the `--json` envelope, protocol errors, and the exit-code
    /// mapping — is identical for every proxy command, so only the one varying
    /// step is a parameter.
    pub(crate) fn run_proxy_with(
        &self,
        payload: CommandPayload,
        render: fn(&serde_json::Value),
    ) -> i32 {
        // Every payload reaching here is built from a `ServerCommand` enum by
        // `cli::router::proxy_payload`, so in production this check cannot
        // fail. It stays as boundary defence: `CommandPayload` is a plain
        // struct anyone could fill in with an arbitrary name, and a malformed
        // name must be refused before a connection is opened rather than after.
        if let Err(error) = validate_command_name(&payload.name) {
            return self.emit_local_error(&ObsctlError::CommandParseError(
                t!("cli.proxy.invalid_command_name", error = error.to_string()).into_owned(),
            ));
        }

        let rt = match Self::rt() {
            Ok(rt) => rt,
            Err(e) => return self.emit_local_error(&e),
        };

        match rt.block_on(self.send(payload)) {
            Ok(ServerMessage::Response {
                ok, result, error, ..
            }) => {
                if ok {
                    if self.json_output {
                        print_envelope(true, result, None, 0);
                    } else if let Some(v) = result {
                        render(&v);
                    }
                    0
                } else {
                    self.emit_response_error(error.as_ref())
                }
            }
            Ok(ServerMessage::Event { .. }) => {
                self.emit_protocol_error(&t!("cli.client.unexpected_event"))
            }
            Err(e) => self.emit_local_error(&e),
        }
    }
}

fn server_unavailable_hint() -> String {
    format!(
        "{}\n{}\n  {START_DAEMON}\n{}\n  {INSTALL_SERVICE}\n  {SYSTEMCTL_ENABLE}",
        t!("cli.client.server_unavailable_intro"),
        t!("cli.client.server_unavailable_start"),
        t!("cli.client.server_unavailable_or_install"),
    )
}

pub struct ProxyCtx {
    pub socket_path: PathBuf,
    pub json_output: bool,
}

/// Trim a target name from the command line and refuse the ones that could not
/// name anything in OBS (blank, over-long, or containing control characters).
///
/// Applied by `cli::router::proxy_payload` before a payload is built, so a bad
/// target is rejected without opening a connection to the daemon.
pub(crate) fn sanitize_target_arg(value: &str) -> Result<String, ObsctlError> {
    checked_target(value).map_err(ObsctlError::from)
}

#[cfg(test)]
mod tests {
    use super::super::report::print_result_message;
    use super::*;
    use crate::ipc::protocol::{PublicErrorCode, exit_code_for_public_error_code};
    use crate::support::validation::MAX_TARGET_TOKEN_LENGTH;
    use std::path::PathBuf;

    #[test]
    fn proxy_error_code_mapping_uses_public_contract() {
        for code in PublicErrorCode::ALL {
            assert_eq!(
                exit_code_for_public_error_code(code.as_str()),
                code.exit_code(),
                "{code}"
            );
        }

        assert_eq!(exit_code_for_public_error_code("UNKNOWN_CODE"), 1);
    }

    #[test]
    fn sanitize_target_arg_trimmed() {
        assert_eq!(sanitize_target_arg(" Mic ").unwrap(), "Mic");
        assert!(sanitize_target_arg("   ").is_err());
        assert!(sanitize_target_arg("a\tb").is_err());
    }

    #[test]
    fn sanitize_target_arg_rejects_excessive_length() {
        assert!(sanitize_target_arg(&"a".repeat(MAX_TARGET_TOKEN_LENGTH + 1)).is_err());
    }

    #[test]
    fn sanitize_target_arg_rejects_control_characters() {
        assert!(sanitize_target_arg("Mic\n").is_err());
        assert!(sanitize_target_arg("\tMic").is_err());
    }

    #[test]
    fn run_proxy_rejects_invalid_command_name_without_connect() {
        let ctx = ProxyCtx {
            socket_path: PathBuf::from("/tmp/obsctl-invalid-command-name.sock"),
            json_output: false,
        };

        let exit_code = ctx.run_proxy_with(
            CommandPayload {
                name: "bad command".to_string(),
                args: serde_json::Value::Null,
            },
            print_result_message,
        );

        assert_eq!(exit_code, PublicErrorCode::CommandParseError.exit_code(),);
    }
}
