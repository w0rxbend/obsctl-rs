//! Turning command results into wire JSON, and reporting config warnings.

use serde_json::Value;

use super::CommandExecutor;
use crate::config::schema::ValidationWarning;
use crate::error::ObsctlError;
use crate::error::Result;
use crate::ipc::protocol::{MessageReply, reply_action};

impl CommandExecutor {
    pub(super) fn log_config_warnings(&self, warnings: &[ValidationWarning], context: &str) {
        for warning in warnings {
            self.log
                .warn(format!("Config warning {context}: {}", warning.0));
        }
    }

    pub(super) fn warning_messages(warnings: &[ValidationWarning]) -> Vec<String> {
        warnings.iter().map(|warning| warning.0.clone()).collect()
    }
}

/// How many of `hidden` name a scene the daemon has actually seen.
///
/// A profile's `hidden` list is config, and config outlives the scenes it
/// names: rename a scene in OBS and the old spelling stays in the file, hiding
/// nothing. Counting the entries would promise the user more rows than are
/// going to disappear, and would disagree with the TUI's own badge, which
/// counts the rows that really went. Duplicate spellings of one scene collapse
/// here too, because [`SceneVisibility`] holds a normalized set.
///
/// `None` means the daemon has no scene list to check against — it has not
/// finished talking to OBS yet — and there is then no better answer than the
/// number of entries the profile lists.
/// Turn a typed command reply into the JSON the daemon puts on the wire.
///
/// A value this process built and then could not encode is a daemon fault,
/// not an OBS request failure. `Internal` stays on the existing `SERVER_ERROR`
/// wire code (exit 1).
pub(super) fn serialize_result<T: serde::Serialize>(result: T, label: &str) -> Result<Value> {
    serde_json::to_value(result)
        .map_err(|e| ObsctlError::Internal(format!("failed to serialize {label}: {e}")))
}

/// A one-line text reply. `message` stays the English sentence; `action` and
/// `target` are what the CLI localizes.
pub(super) fn message_reply(
    action: &'static str,
    message: impl Into<String>,
    target: Option<String>,
) -> Result<Value> {
    reply_value(action, message, target, None)
}

/// `set_volume` names both the input and the percentage.
pub(super) fn volume_reply(target: String, percent: u8) -> Result<Value> {
    let message = format!("volume set to {percent}%: {target}");
    reply_value(
        reply_action::VOLUME_SET,
        message,
        Some(target),
        Some(percent),
    )
}

fn reply_value(
    action: &'static str,
    message: impl Into<String>,
    target: Option<String>,
    percent: Option<u8>,
) -> Result<Value> {
    serialize_result(
        MessageReply {
            message: message.into(),
            action: action.to_string(),
            target,
            percent,
        },
        "message reply",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::public_error_code;
    use crate::ipc::protocol::PublicErrorCode;

    struct RefuseSerialize;

    impl serde::Serialize for RefuseSerialize {
        fn serialize<S: serde::Serializer>(
            &self,
            _serializer: S,
        ) -> std::result::Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("boom"))
        }
    }

    #[test]
    fn a_local_serialization_failure_is_an_internal_server_error() {
        let error = serialize_result(RefuseSerialize, "snapshot").unwrap_err();
        assert_eq!(error.exit_code(), 1, "{error}");
        assert_eq!(
            public_error_code(&error),
            PublicErrorCode::ServerError,
            "{error}"
        );
        assert!(error.to_string().starts_with("internal error:"), "{error}");
        assert!(
            error.to_string().contains("failed to serialize snapshot"),
            "{error}"
        );
    }
}
