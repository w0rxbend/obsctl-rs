//! The crate's error kernel: one aggregate error and its `Result` alias.
//!
//! `DomainError`, `ObsError`, and `IpcError` convert into [`ObsctlError`] here.
//! Those modules do not import this one, so the dependency points at the
//! contexts and never back.

use thiserror::Error;

use crate::domain::errors::DomainError;
use crate::ipc::error::IpcError;
use crate::ipc::protocol::PublicErrorCode;
use crate::obs::error::ObsError;

#[derive(Debug, Error)]
pub enum ObsctlError {
    #[error("config not found at {0}")]
    ConfigNotFound(String),

    #[error("config invalid: {0}")]
    ConfigInvalid(String),

    #[error("server unavailable at {socket_path}: {message}")]
    ServerUnavailable {
        socket_path: String,
        message: String,
    },

    #[error("IPC connection failed: {0}")]
    IpcConnectionFailed(String),

    #[error("IPC protocol error: {0}")]
    IpcProtocolError(String),

    /// The daemon accepted the connection but did not answer in time.
    ///
    /// Distinct from `IpcConnectionFailed` (no daemon listening) and from
    /// `RequestTimeout` (OBS did not answer the daemon): here the daemon is
    /// running and reachable but wedged, so the only thing the client can do
    /// is give up and say so rather than wait forever.
    #[error("daemon did not respond within {seconds}s")]
    IpcTimeout { seconds: u64 },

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

    #[error("scene not found: {0}")]
    SceneNotFound(String),

    #[error("audio input not found: {0}")]
    AudioInputNotFound(String),

    #[error("profile not found: {0}")]
    ProfileNotFound(String),

    #[error("scene collection not found: {0}")]
    SceneCollectionNotFound(String),

    #[error("ambiguous target: {0}")]
    AliasAmbiguous(String),

    #[error("command parse error: {0}")]
    CommandParseError(String),

    #[error("remote shutdown is not enabled in config")]
    ShutdownDisabled,

    /// A daemon fault that is not an OBS failure: a reply that would not
    /// serialize, or a reconnect/shutdown channel whose receiver is already gone.
    #[error("internal error: {0}")]
    Internal(String),

    #[error("service install failed: {0}")]
    ServiceInstallFailed(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

impl ObsctlError {
    /// Exit code for failures handled by the current local process.
    ///
    /// This mapping is intentionally separate from the public IPC proxy
    /// mapping in `crate::ipc::protocol::PublicErrorCode`. Local commands can
    /// fail before a daemon response exists, while proxy commands map
    /// daemon-supplied public error codes through the stable IPC contract.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::ConfigNotFound(_) | Self::ConfigInvalid(_) => 2,
            Self::ServerUnavailable { .. }
            | Self::IpcConnectionFailed(_)
            | Self::ConnectionFailed(_)
            | Self::AuthenticationFailed => 3,
            Self::ObsUnavailable
            | Self::ObsRequestFailed(_)
            | Self::RequestTimeout
            | Self::SceneNotFound(_)
            | Self::AudioInputNotFound(_)
            | Self::ProfileNotFound(_)
            | Self::SceneCollectionNotFound(_) => 4,
            Self::CommandParseError(_) => 5,
            Self::IpcProtocolError(_) | Self::IpcTimeout { .. } => 6,
            Self::AliasAmbiguous(_)
            | Self::ShutdownDisabled
            | Self::Internal(_)
            | Self::ServiceInstallFailed(_)
            | Self::Io(_) => 1,
        }
    }
}

impl From<DomainError> for ObsctlError {
    fn from(error: DomainError) -> Self {
        match error {
            DomainError::SceneNotFound(target) => Self::SceneNotFound(target),
            DomainError::AudioInputNotFound(target) => Self::AudioInputNotFound(target),
            DomainError::AliasAmbiguous(target) => Self::AliasAmbiguous(target),
            // A target the user typed is a command-parse failure (exit 5).
            // `InvalidAlias` is alias or shortcut text the config file refused
            // (exit 2). The two must not share a code.
            DomainError::CommandParse(detail) => Self::CommandParseError(detail),
            DomainError::InvalidAlias(detail) => Self::ConfigInvalid(detail),
        }
    }
}

impl From<ObsError> for ObsctlError {
    fn from(error: ObsError) -> Self {
        match error {
            ObsError::ConnectionFailed(message) => Self::ConnectionFailed(message),
            ObsError::AuthenticationFailed => Self::AuthenticationFailed,
            ObsError::ObsUnavailable => Self::ObsUnavailable,
            ObsError::RequestTimeout => Self::RequestTimeout,
            ObsError::ObsRequestFailed(message) => Self::ObsRequestFailed(message),
        }
    }
}

impl From<IpcError> for ObsctlError {
    fn from(error: IpcError) -> Self {
        match error {
            IpcError::Connect { message, .. } => Self::IpcConnectionFailed(message),
            IpcError::ServerUnavailable {
                socket_path,
                message,
            } => Self::ServerUnavailable {
                socket_path,
                message,
            },
            IpcError::Protocol(message) => Self::IpcProtocolError(message),
            IpcError::Timeout { seconds } => Self::IpcTimeout { seconds },
            IpcError::Io(error) => Self::Io(error),
        }
    }
}

/// Collapse an internal error into the stable daemon IPC taxonomy.
///
/// This is the boundary where variants become wire-visible classes. Strings
/// stay as each variant's `Display` unless a compatibility test documents a
/// contract change. `exit_code_for_public_error_code` stays next to the wire
/// enum; this function cannot, because the wire module must not depend on the
/// aggregate.
pub fn public_error_code(error: &ObsctlError) -> PublicErrorCode {
    match error {
        ObsctlError::ConfigNotFound(_) | ObsctlError::ConfigInvalid(_) => {
            PublicErrorCode::ConfigInvalid
        }
        ObsctlError::ServerUnavailable { .. } | ObsctlError::IpcConnectionFailed(_) => {
            PublicErrorCode::ServerUnavailable
        }
        ObsctlError::IpcProtocolError(_) => PublicErrorCode::IpcProtocolError,
        ObsctlError::IpcTimeout { .. } => PublicErrorCode::IpcTimeout,
        ObsctlError::ConnectionFailed(_)
        | ObsctlError::AuthenticationFailed
        | ObsctlError::ObsUnavailable => PublicErrorCode::ObsUnavailable,
        ObsctlError::RequestTimeout => PublicErrorCode::RequestTimeout,
        ObsctlError::ObsRequestFailed(_) => PublicErrorCode::ObsRequestFailed,
        ObsctlError::SceneNotFound(_) => PublicErrorCode::SceneNotFound,
        ObsctlError::AudioInputNotFound(_) => PublicErrorCode::AudioInputNotFound,
        ObsctlError::ProfileNotFound(_) => PublicErrorCode::ProfileNotFound,
        ObsctlError::SceneCollectionNotFound(_) => PublicErrorCode::SceneCollectionNotFound,
        ObsctlError::AliasAmbiguous(_) => PublicErrorCode::AliasAmbiguous,
        ObsctlError::CommandParseError(_) => PublicErrorCode::CommandParseError,
        ObsctlError::ShutdownDisabled => PublicErrorCode::ShutdownDisabled,
        ObsctlError::Internal(_) | ObsctlError::ServiceInstallFailed(_) | ObsctlError::Io(_) => {
            PublicErrorCode::ServerError
        }
    }
}

pub type Result<T> = std::result::Result<T, ObsctlError>;

#[cfg(test)]
mod tests {
    use super::*;

    // Compile-time exhaustiveness guard: fails to compile when a new variant is
    // added without updating this match, forcing the test cases to be updated too.
    #[allow(dead_code)]
    fn _obsctl_error_variant_guard(e: ObsctlError) {
        match e {
            ObsctlError::ConfigNotFound(_) => {}
            ObsctlError::ConfigInvalid(_) => {}
            ObsctlError::ServerUnavailable { .. } => {}
            ObsctlError::IpcConnectionFailed(_) => {}
            ObsctlError::IpcProtocolError(_) => {}
            ObsctlError::IpcTimeout { .. } => {}
            ObsctlError::ConnectionFailed(_) => {}
            ObsctlError::AuthenticationFailed => {}
            ObsctlError::ObsUnavailable => {}
            ObsctlError::RequestTimeout => {}
            ObsctlError::ObsRequestFailed(_) => {}
            ObsctlError::SceneNotFound(_) => {}
            ObsctlError::AudioInputNotFound(_) => {}
            ObsctlError::ProfileNotFound(_) => {}
            ObsctlError::SceneCollectionNotFound(_) => {}
            ObsctlError::AliasAmbiguous(_) => {}
            ObsctlError::CommandParseError(_) => {}
            ObsctlError::ShutdownDisabled => {}
            ObsctlError::Internal(_) => {}
            ObsctlError::ServiceInstallFailed(_) => {}
            ObsctlError::Io(_) => {}
        }
    }

    #[test]
    fn all_obsctl_error_variants_have_intended_local_exit_codes() {
        const OBSCTL_ERROR_VARIANT_COUNT: usize = 21;

        let cases = [
            (
                ObsctlError::ConfigNotFound("/path".to_string()),
                2,
                "config not found",
            ),
            (
                ObsctlError::ConfigInvalid("bad".to_string()),
                2,
                "config invalid",
            ),
            (
                ObsctlError::ServerUnavailable {
                    socket_path: "/s".to_string(),
                    message: "refused".to_string(),
                },
                3,
                "server unavailable",
            ),
            (
                ObsctlError::IpcConnectionFailed("x".to_string()),
                3,
                "IPC connection failed",
            ),
            (
                ObsctlError::IpcProtocolError("bad frame".to_string()),
                6,
                "IPC protocol error",
            ),
            (
                ObsctlError::IpcTimeout { seconds: 30 },
                6,
                "daemon did not respond",
            ),
            (
                ObsctlError::ConnectionFailed("closed".to_string()),
                3,
                "connection failed",
            ),
            (
                ObsctlError::AuthenticationFailed,
                3,
                "authentication failed",
            ),
            (ObsctlError::ObsUnavailable, 4, "OBS unavailable"),
            (ObsctlError::RequestTimeout, 4, "request timed out"),
            (
                ObsctlError::ObsRequestFailed("request failed".to_string()),
                4,
                "OBS request failed",
            ),
            (
                ObsctlError::SceneNotFound("main".to_string()),
                4,
                "scene not found",
            ),
            (
                ObsctlError::AudioInputNotFound("mic".to_string()),
                4,
                "audio input not found",
            ),
            (
                ObsctlError::ProfileNotFound("Streaming".to_string()),
                4,
                "profile not found",
            ),
            (
                ObsctlError::SceneCollectionNotFound("Podcast".to_string()),
                4,
                "scene collection not found",
            ),
            (
                ObsctlError::AliasAmbiguous("cam".to_string()),
                1,
                "ambiguous target",
            ),
            (
                ObsctlError::CommandParseError("bad".to_string()),
                5,
                "command parse error",
            ),
            (
                ObsctlError::ShutdownDisabled,
                1,
                "remote shutdown is not enabled",
            ),
            (
                ObsctlError::Internal("write failed".to_string()),
                1,
                "internal error",
            ),
            (
                ObsctlError::ServiceInstallFailed("systemctl failed".to_string()),
                1,
                "service install failed",
            ),
            (
                ObsctlError::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "disk failed",
                )),
                1,
                "IO error",
            ),
        ];

        assert_eq!(cases.len(), OBSCTL_ERROR_VARIANT_COUNT);

        for (error, expected_exit_code, description) in cases {
            assert_eq!(error.exit_code(), expected_exit_code, "{description}");
            assert!(
                error.to_string().starts_with(description),
                "{error} should start with {description}"
            );
        }
    }

    #[test]
    fn error_messages_do_not_leak_secrets() {
        let err = ObsctlError::AuthenticationFailed;
        let msg = err.to_string();
        assert!(!msg.contains("password"), "error must not mention password");
        assert!(!msg.contains("secret"), "error must not mention secret");
    }

    #[test]
    fn context_errors_keep_display_and_public_code() {
        assert_same(
            DomainError::SceneNotFound("main".to_string()),
            "scene not found: main",
            PublicErrorCode::SceneNotFound,
        );
        assert_same(
            DomainError::AudioInputNotFound("mic".to_string()),
            "audio input not found: mic",
            PublicErrorCode::AudioInputNotFound,
        );
        assert_same(
            DomainError::AliasAmbiguous("cam".to_string()),
            "ambiguous target: cam",
            PublicErrorCode::AliasAmbiguous,
        );
        assert_same(
            DomainError::CommandParse("target blank".to_string()),
            "command parse error: target blank",
            PublicErrorCode::CommandParseError,
        );
        assert_same(
            DomainError::InvalidAlias("duplicate scene alias: 'main'".to_string()),
            "config invalid: duplicate scene alias: 'main'",
            PublicErrorCode::ConfigInvalid,
        );
        assert_same(
            ObsError::ConnectionFailed("closed".to_string()),
            "connection failed: closed",
            PublicErrorCode::ObsUnavailable,
        );
        assert_same(
            ObsError::AuthenticationFailed,
            "authentication failed",
            PublicErrorCode::ObsUnavailable,
        );
        assert_same(
            ObsError::ObsUnavailable,
            "OBS unavailable",
            PublicErrorCode::ObsUnavailable,
        );
        assert_same(
            ObsError::RequestTimeout,
            "request timed out",
            PublicErrorCode::RequestTimeout,
        );
        assert_same(
            ObsError::ObsRequestFailed("no scene".to_string()),
            "OBS request failed: no scene",
            PublicErrorCode::ObsRequestFailed,
        );
        assert_same(
            IpcError::Connect {
                kind: std::io::ErrorKind::ConnectionRefused,
                message: "refused".to_string(),
            },
            "IPC connection failed: refused",
            PublicErrorCode::ServerUnavailable,
        );
        assert_same(
            IpcError::ServerUnavailable {
                socket_path: "/tmp/obsctl.sock".to_string(),
                message: "not listening".to_string(),
            },
            "server unavailable at /tmp/obsctl.sock: not listening",
            PublicErrorCode::ServerUnavailable,
        );
        assert_same(
            IpcError::Protocol("bad frame".to_string()),
            "IPC protocol error: bad frame",
            PublicErrorCode::IpcProtocolError,
        );
        assert_same(
            IpcError::Timeout { seconds: 30 },
            "daemon did not respond within 30s",
            PublicErrorCode::IpcTimeout,
        );
        let io = IpcError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "disk failed",
        ));
        assert_same(io, "IO error: disk failed", PublicErrorCode::ServerError);
    }

    fn assert_same(
        error: impl Into<ObsctlError> + std::fmt::Display,
        display: &str,
        code: PublicErrorCode,
    ) {
        assert_eq!(error.to_string(), display);
        let aggregate = error.into();
        assert_eq!(aggregate.to_string(), display);
        assert_eq!(public_error_code(&aggregate), code);
    }
}
