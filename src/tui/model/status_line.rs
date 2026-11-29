//! The result line under the command palette and its typewriter reveal.

/// Whether a status line reports a success or a failure. Carried beside the
/// text, because translated text cannot be inspected for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatusSeverity {
    #[default]
    Ok,
    Error,
}

/// The last command result and the animation tick it arrived on.
#[derive(Debug, Clone, Default)]
pub struct StatusLine {
    text: Option<String>,
    severity: StatusSeverity,
    /// Tick at which `text` was last set; drives the reveal animation.
    since_tick: u64,
}

impl StatusLine {
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    pub fn severity(&self) -> Option<StatusSeverity> {
        self.text.as_ref().map(|_| self.severity)
    }

    /// Show `message` with `severity`, revealing it from `tick` on.
    pub fn set(&mut self, message: String, severity: StatusSeverity, tick: u64) {
        self.text = Some(message);
        self.severity = severity;
        self.since_tick = tick;
    }

    /// Characters of the text revealed by `tick`, at `chars_per_tick`.
    /// Returns `None` if there is no text to show.
    pub fn revealed(&self, tick: u64, chars_per_tick: usize) -> Option<&str> {
        let text = self.text.as_deref()?;
        let elapsed = tick.saturating_sub(self.since_tick) as usize;
        let revealed_chars = elapsed.saturating_mul(chars_per_tick.max(1));
        match text.char_indices().nth(revealed_chars) {
            Some((byte_idx, _)) => Some(&text[..byte_idx]),
            None => Some(text),
        }
    }
}
