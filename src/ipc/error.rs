//! Failures of the Unix-socket client and its frames. The aggregate error
//! adapts these; this module does not import it.
//!
//! `Connect` keeps the `io::ErrorKind` that `IpcConnectionFailed(String)` used
//! to drop. The aggregate still shows only the message.

use std::io;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("IPC connection failed: {message}")]
    Connect {
        kind: io::ErrorKind,
        message: String,
    },

    #[error("server unavailable at {socket_path}: {message}")]
    ServerUnavailable {
        socket_path: String,
        message: String,
    },

    #[error("IPC protocol error: {0}")]
    Protocol(String),

    #[error("daemon did not respond within {seconds}s")]
    Timeout { seconds: u64 },

    #[error("IO error: {0}")]
    Io(#[from] io::Error),
}

pub type Result<T> = std::result::Result<T, IpcError>;

impl IpcError {
    pub(crate) fn connect(kind: io::ErrorKind, message: impl Into<String>) -> Self {
        Self::Connect {
            kind,
            message: message.into(),
        }
    }

    pub(crate) fn protocol(message: impl Into<String>) -> Self {
        Self::Protocol(message.into())
    }
}
