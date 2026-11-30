//! Failures of pure domain rules. The aggregate error adapts these; this
//! module does not import it.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("scene not found: {0}")]
    SceneNotFound(String),

    #[error("audio input not found: {0}")]
    AudioInputNotFound(String),

    #[error("ambiguous target: {0}")]
    AliasAmbiguous(String),

    #[error("command parse error: {0}")]
    CommandParse(String),

    /// Alias or shortcut text the config rules refuse. The aggregate maps this
    /// to `ConfigInvalid` with the same message.
    #[error("config invalid: {0}")]
    InvalidAlias(String),
}

pub type Result<T> = std::result::Result<T, DomainError>;
