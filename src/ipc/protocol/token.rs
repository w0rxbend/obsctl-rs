//! Request ids and command names: bounded, printable tokens.

use std::fmt;

use super::limits::{MAX_COMMAND_NAME_BYTES, MAX_IPC_REQUEST_ID_BYTES};
use crate::support::validation::{ValidationError, validate_no_control_or_whitespace};

/// Why a request id or command name was refused.
///
/// `Display` is the diagnostic that crosses the wire. That text is part of
/// the protocol, so it stays byte-identical with the strings clients already
/// match, and it is not localized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    Empty {
        what: &'static str,
    },
    TooLong {
        what: &'static str,
    },
    Invalid {
        what: &'static str,
        source: ValidationError,
    },
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty { what } => write!(f, "{what} must not be empty"),
            Self::TooLong { what } => write!(f, "{what} is too long"),
            Self::Invalid { what, source } => write!(f, "{what} {source}"),
        }
    }
}

/// Shared shape of the request-id and command-name checks.
fn validate_bounded_token(
    value: &str,
    max_bytes: usize,
    what: &'static str,
) -> Result<(), TokenError> {
    if value.is_empty() {
        return Err(TokenError::Empty { what });
    }
    if value.len() > max_bytes {
        return Err(TokenError::TooLong { what });
    }
    validate_no_control_or_whitespace(value).map_err(|source| TokenError::Invalid { what, source })
}

pub fn validate_ipc_request_id(id: &str) -> Result<(), TokenError> {
    validate_bounded_token(id, MAX_IPC_REQUEST_ID_BYTES, "request id")
}

pub fn validate_command_name(name: &str) -> Result<(), TokenError> {
    validate_bounded_token(name, MAX_COMMAND_NAME_BYTES, "command name")
}
