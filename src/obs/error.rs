//! Failures of an OBS websocket session. The aggregate error adapts these;
//! this module does not import it.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ObsError {
    #[error("connection failed: {0}")]
    ConnectionFailed(String),

    #[error("authentication failed")]
    AuthenticationFailed,

    #[error("OBS unavailable")]
    ObsUnavailable,

    #[error("request timed out")]
    RequestTimeout,

    #[error("OBS request failed: {0}")]
    ObsRequestFailed(String),
}

pub type Result<T> = std::result::Result<T, ObsError>;
