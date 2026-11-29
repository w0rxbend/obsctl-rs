//! Raw mode and the alternate screen, entered once and always restored.

use std::io::stdout;

use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

use crate::domain::result::Result;

/// Owns the terminal's alternate screen, raw mode, and mouse reporting for as
/// long as the TUI is running, and gives them back when it is dropped.
///
/// The teardown used to be three statements after the event loop. Anything
/// that left `run` earlier — the `?` on building the `Terminal`, the `?` on
/// the splash, or a panic anywhere in the loop — skipped all three and handed
/// the user back a terminal still in raw mode on the alternate screen, with
/// mouse reporting on: no echo, no working Ctrl-C, and their shell prompt
/// hidden. Recovering meant knowing to type `reset` blind. Unwinding runs a
/// `Drop`, so putting the teardown here covers every exit.
pub(super) struct TerminalGuard {
    mouse: bool,
}

impl TerminalGuard {
    /// Put the terminal into the mode the TUI needs.
    ///
    /// The guard is created first and each step applied after, so a failure
    /// part-way through is still undone by the drop.
    pub(super) fn acquire(mouse: bool) -> Result<Self> {
        let guard = Self { mouse };
        enable_raw_mode()?;
        execute!(stdout(), EnterAlternateScreen)?;
        if mouse {
            execute!(stdout(), EnableMouseCapture)?;
        }
        Ok(guard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        // Best effort throughout: this runs during unwinding as well as on the
        // normal path, and there is nowhere to report a failure to. Leaving a
        // later step undone because an earlier one failed would be worse than
        // trying them all.
        if self.mouse {
            let _ = execute!(stdout(), DisableMouseCapture);
        }
        let _ = disable_raw_mode();
        let _ = execute!(stdout(), LeaveAlternateScreen);
    }
}
