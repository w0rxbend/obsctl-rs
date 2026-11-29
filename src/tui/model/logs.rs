//! The log pane: the lines the TUI keeps and how far back it is scrolled.

use time::OffsetDateTime;

use crate::ipc::protocol::LogLevel;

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

/// The log lines kept for the pane, oldest first, and the scroll position.
#[derive(Debug, Clone, Default)]
pub struct LogPane {
    entries: Vec<TuiLogEntry>,
    /// Lines the pane is scrolled back from the live tail. `0` follows.
    scroll: usize,
}

impl LogPane {
    pub const MAX_ENTRIES: usize = 200;

    pub fn entries(&self) -> &[TuiLogEntry] {
        &self.entries
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn push(&mut self, entry: TuiLogEntry) {
        self.entries.push(entry);
        if self.entries.len() > Self::MAX_ENTRIES {
            let overflow = self.entries.len() - Self::MAX_ENTRIES;
            self.entries.drain(0..overflow);
        }
        // While the user is reading scrolled-back history, hold the viewport
        // on the same lines rather than letting new arrivals push them away.
        if self.scroll > 0 {
            self.scroll = (self.scroll + 1).min(Self::MAX_ENTRIES);
        }
    }

    /// Scroll back from the live tail by `lines`. `visible` is the pane's
    /// current row count, which bounds how far back there is to go.
    pub fn scroll_up(&mut self, lines: usize, visible: usize) {
        let max = self.entries.len().saturating_sub(visible);
        self.scroll = self.scroll.saturating_add(lines).min(max);
    }

    /// Scroll back toward the live tail; reaching `0` resumes following.
    pub fn scroll_down(&mut self, lines: usize) {
        self.scroll = self.scroll.saturating_sub(lines);
    }

    /// Snap back to the live tail.
    pub fn follow(&mut self) {
        self.scroll = 0;
    }

    /// Index of the first entry to render given a pane showing `visible`
    /// rows, honouring how far the user has scrolled back.
    pub fn view_start(&self, visible: usize) -> usize {
        let max = self.entries.len().saturating_sub(visible);
        max - self.scroll.min(max)
    }
}
