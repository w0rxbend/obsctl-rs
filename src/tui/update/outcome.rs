//! What an action needs besides the model, and what it leaves behind.

use std::path::Path;

use tokio::sync::mpsc;

use crate::tui::gateway::session::SessionForwarder;
use crate::tui::hitboxes::Hitboxes;

/// Everything an action might need that isn't the model itself.
pub(in crate::tui) struct ActionCtx<'a> {
    pub(in crate::tui) socket_path: &'a Path,
    pub(in crate::tui) config_path: Option<&'a Path>,
    pub(in crate::tui) session: &'a SessionForwarder,
    pub(in crate::tui) vol_tx: &'a mpsc::UnboundedSender<(String, u8)>,
    pub(in crate::tui) hits: &'a Hitboxes,
}

/// What one action leaves behind: nothing, a line for the status bar, or the
/// decision to leave the program.
///
/// This was a bare `(bool, Option<String>)` threaded through three functions,
/// which meant nearly every arm of the dispatch below literally read
/// `Some((false, None))`, and reading `true` as "quit" depended on
/// remembering which slot was which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) enum ActionOutcome {
    /// Stay in the TUI with nothing to report.
    Continue,
    /// Stay in the TUI and put this on the status line.
    Status(String),
    /// Leave the TUI.
    Quit,
}

impl ActionOutcome {
    /// The common case: the action did its work and has nothing to say.
    pub(in crate::tui) fn done() -> Self {
        Self::Continue
    }

    pub(in crate::tui) fn status(message: impl Into<String>) -> Self {
        Self::Status(message.into())
    }
}
