//! One log line as the TUI keeps it.

use time::OffsetDateTime;

use crate::ipc::protocol::{LogEvent, LogLevel};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuiLogEntry {
    pub level: LogLevel,
    pub message: String,
    pub target: Option<String>,
    pub timestamp: OffsetDateTime,
}

impl TuiLogEntry {
    /// A warning raised by the TUI itself rather than forwarded from the
    /// daemon, so the log pane can show a local problem in the same place the
    /// user already looks for remote ones.
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            level: LogLevel::Warn,
            message: message.into(),
            target: Some("obsctl_rs::tui".to_string()),
            timestamp: OffsetDateTime::now_utc(),
        }
    }
}

impl From<LogEvent> for TuiLogEntry {
    fn from(event: LogEvent) -> Self {
        Self {
            level: event.level,
            message: event.message,
            target: event.target,
            timestamp: event.timestamp,
        }
    }
}
