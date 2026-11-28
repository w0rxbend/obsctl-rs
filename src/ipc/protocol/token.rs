//! Request ids and command names: bounded, printable tokens.

use super::limits::{MAX_COMMAND_NAME_BYTES, MAX_IPC_REQUEST_ID_BYTES};
use crate::support::validation::validate_no_control_or_whitespace;

/// Shared shape of the request-id and command-name checks. The error strings
/// cross the wire, so `what` must produce exactly the messages clients
/// already see ("<what> must not be empty", "<what> is too long", ...).
fn validate_bounded_token(value: &str, max_bytes: usize, what: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err(format!("{what} must not be empty"));
    }
    if value.len() > max_bytes {
        return Err(format!("{what} is too long"));
    }
    validate_no_control_or_whitespace(value).map_err(|error| format!("{what} {error}"))
}

pub fn validate_ipc_request_id(id: &str) -> Result<(), String> {
    validate_bounded_token(id, MAX_IPC_REQUEST_ID_BYTES, "request id")
}

pub fn validate_command_name(name: &str) -> Result<(), String> {
    validate_bounded_token(name, MAX_COMMAND_NAME_BYTES, "command name")
}
