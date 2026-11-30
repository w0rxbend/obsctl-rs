//! The public error-code taxonomy: wire codes, CLI exit codes, and the mapping from
//! internal errors.

use serde::{Deserialize, Serialize};

use crate::error::ObsctlError;
use crate::support::redaction::redact_and_strip_controls;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
}

impl ErrorPayload {
    pub fn new(code: PublicErrorCode, message: impl AsRef<str>) -> Self {
        Self::from_code(code.as_str(), message)
    }

    pub fn from_code(code: impl Into<String>, message: impl AsRef<str>) -> Self {
        Self {
            code: code.into(),
            message: redact_and_strip_controls(message),
        }
    }
}

/// One row of the public error taxonomy: the code, the string that goes on
/// the wire, and the exit status a proxy CLI command ends with after seeing
/// it. Keeping the three together means a new error cannot be given a wire
/// name without also being given an exit code.
pub struct ErrorCodeSpec {
    pub code: PublicErrorCode,
    pub wire: &'static str,
    pub exit_code: i32,
}

/// Every public error code, in the order they appear in `PublicErrorCode`.
///
/// The wire strings and exit codes here are the daemon-reachable public
/// contract documented in the README; changing a row changes what scripts
/// calling `obsctl` observe.
pub const ERROR_CODES: &[ErrorCodeSpec] = &[
    ErrorCodeSpec {
        code: PublicErrorCode::ConfigInvalid,
        wire: "CONFIG_INVALID",
        exit_code: 2,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::ServerUnavailable,
        wire: "SERVER_UNAVAILABLE",
        exit_code: 3,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::ObsUnavailable,
        wire: "OBS_UNAVAILABLE",
        exit_code: 4,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::RequestTimeout,
        wire: "REQUEST_TIMEOUT",
        exit_code: 4,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::ObsRequestFailed,
        wire: "OBS_REQUEST_FAILED",
        exit_code: 4,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::SceneNotFound,
        wire: "SCENE_NOT_FOUND",
        exit_code: 4,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::AudioInputNotFound,
        wire: "AUDIO_INPUT_NOT_FOUND",
        exit_code: 4,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::ProfileNotFound,
        wire: "PROFILE_NOT_FOUND",
        exit_code: 4,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::SceneCollectionNotFound,
        wire: "SCENE_COLLECTION_NOT_FOUND",
        exit_code: 4,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::AliasAmbiguous,
        wire: "ALIAS_AMBIGUOUS",
        exit_code: 1,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::CommandParseError,
        wire: "COMMAND_PARSE_ERROR",
        exit_code: 5,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::IpcTimeout,
        wire: "IPC_TIMEOUT",
        exit_code: 6,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::IpcProtocolError,
        wire: "IPC_PROTOCOL_ERROR",
        exit_code: 6,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::ShutdownDisabled,
        wire: "SHUTDOWN_DISABLED",
        exit_code: 1,
    },
    ErrorCodeSpec {
        code: PublicErrorCode::ServerError,
        wire: "SERVER_ERROR",
        exit_code: 1,
    },
];

/// Canonical public error taxonomy for daemon-reachable IPC responses.
///
/// These strings are part of the public wire contract between the daemon and
/// CLI/TUI proxy clients. Keep this enum as the single audited source for IPC
/// error code strings and their proxy CLI exit-code mapping. Local process
/// failures that do not cross the daemon IPC boundary continue to use
/// `ObsctlError::exit_code()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PublicErrorCode {
    ConfigInvalid,
    ServerUnavailable,
    ObsUnavailable,
    RequestTimeout,
    ObsRequestFailed,
    SceneNotFound,
    AudioInputNotFound,
    ProfileNotFound,
    SceneCollectionNotFound,
    AliasAmbiguous,
    CommandParseError,
    IpcTimeout,
    IpcProtocolError,
    ShutdownDisabled,
    ServerError,
}

impl PublicErrorCode {
    /// Every code, built from `ERROR_CODES` so the two can never disagree.
    /// `cli::proxy::report` walks this to prove its exit-code mapping
    /// covers the whole taxonomy.
    pub const ALL: [Self; ERROR_CODES.len()] = {
        // A `const` loop rather than `iter().map()`: iterators are not
        // available in a constant, and the array has to exist at compile
        // time because callers match on its length.
        let mut all = [Self::ServerError; ERROR_CODES.len()];
        let mut index = 0;
        while index < ERROR_CODES.len() {
            all[index] = ERROR_CODES[index].code;
            index += 1;
        }
        all
    };

    fn spec(self) -> &'static ErrorCodeSpec {
        ERROR_CODES
            .iter()
            .find(|spec| spec.code == self)
            .expect("every PublicErrorCode variant has a row in ERROR_CODES")
    }

    pub fn as_str(self) -> &'static str {
        self.spec().wire
    }

    /// CLI exit code used when a proxy command receives this public IPC error.
    ///
    /// This mapping intentionally describes daemon-reachable failures. Local
    /// commands and startup failures use `ObsctlError::exit_code()` because
    /// their process context can classify failures differently before any IPC
    /// response exists.
    pub fn exit_code(self) -> i32 {
        self.spec().exit_code
    }

    pub fn parse(code: &str) -> Option<Self> {
        ERROR_CODES
            .iter()
            .find(|spec| spec.wire == code)
            .map(|spec| spec.code)
    }

    /// Convert an internal error into the public daemon IPC error taxonomy.
    ///
    /// This is the boundary where internal variants are collapsed into stable
    /// wire-visible classes. Preserve existing strings unless a compatibility
    /// test documents an intentional public contract change.
    ///
    /// Private on purpose: `public_error_code` is the single public entry.
    fn from_obsctl_error(error: &ObsctlError) -> Self {
        match error {
            ObsctlError::ConfigNotFound(_) | ObsctlError::ConfigInvalid(_) => Self::ConfigInvalid,
            ObsctlError::ServerUnavailable { .. } | ObsctlError::IpcConnectionFailed(_) => {
                Self::ServerUnavailable
            }
            ObsctlError::IpcProtocolError(_) => Self::IpcProtocolError,
            ObsctlError::IpcTimeout { .. } => Self::IpcTimeout,
            ObsctlError::ConnectionFailed(_)
            | ObsctlError::AuthenticationFailed
            | ObsctlError::ObsUnavailable => Self::ObsUnavailable,
            ObsctlError::RequestTimeout => Self::RequestTimeout,
            ObsctlError::ObsRequestFailed(_) => Self::ObsRequestFailed,
            ObsctlError::SceneNotFound(_) => Self::SceneNotFound,
            ObsctlError::AudioInputNotFound(_) => Self::AudioInputNotFound,
            ObsctlError::ProfileNotFound(_) => Self::ProfileNotFound,
            ObsctlError::SceneCollectionNotFound(_) => Self::SceneCollectionNotFound,
            ObsctlError::AliasAmbiguous(_) => Self::AliasAmbiguous,
            ObsctlError::CommandParseError(_) => Self::CommandParseError,
            ObsctlError::ShutdownDisabled => Self::ShutdownDisabled,
            ObsctlError::DumpConfigFailed(_)
            | ObsctlError::ServiceInstallFailed(_)
            | ObsctlError::Io(_) => Self::ServerError,
        }
    }
}

impl std::fmt::Display for PublicErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

pub fn public_error_code(error: &ObsctlError) -> PublicErrorCode {
    PublicErrorCode::from_obsctl_error(error)
}

pub fn exit_code_for_public_error_code(code: &str) -> i32 {
    PublicErrorCode::parse(code)
        .map(PublicErrorCode::exit_code)
        .unwrap_or(1)
}
