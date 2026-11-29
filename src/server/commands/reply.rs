//! Turning command results into wire JSON, and reporting config warnings.

use serde_json::Value;

use super::CommandExecutor;
use crate::config::schema::ValidationWarning;
use crate::error::ObsctlError;
use crate::error::Result;
use crate::ipc::protocol::MessageReply;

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
/// Reusing `ObsRequestFailed` for a local serialization failure, as
/// `cmd_server_status` does: a truthful new error variant would be a change to
/// the public IPC contract.
pub(super) fn serialize_result<T: serde::Serialize>(result: T, label: &str) -> Result<Value> {
    serde_json::to_value(result)
        .map_err(|e| ObsctlError::ObsRequestFailed(format!("failed to serialize {label}: {e}")))
}

/// A one-line text reply.
pub(super) fn message_reply(message: impl Into<String>) -> Result<Value> {
    serialize_result(MessageReply::new(message), "message reply")
}
