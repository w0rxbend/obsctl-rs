//! Raw mode and the alternate screen, entered once and always restored.

use std::io::stdout;

use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

use crate::error::Result;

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
        install_restoring_panic_hook(move || restore_terminal(mouse));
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
        restore_terminal(self.mouse);
        // Hand panics back to the default hook. Not while unwinding: the hook
        // cannot be swapped from a panicking thread, and the restoring hook
        // has already done its job by then.
        if !std::thread::panicking() {
            drop(std::panic::take_hook());
        }
    }
}

/// Leave the TUI's terminal modes. Best effort throughout: this runs during
/// a panic as well as on the normal path, there is nowhere to report a
/// failure to, and leaving a later step undone because an earlier one failed
/// would be worse than trying them all. Safe to run twice.
fn restore_terminal(mouse: bool) {
    if mouse {
        let _ = execute!(stdout(), DisableMouseCapture);
    }
    let _ = disable_raw_mode();
    let _ = execute!(stdout(), LeaveAlternateScreen);
}

/// Run `restore` before the panic hook that was installed until now.
///
/// The default hook prints the panic message *before* unwinding reaches the
/// guard's `Drop`, so without this the message lands on the alternate screen
/// in raw mode and is wiped when the screen is left: the user sees the
/// terminal come back with no hint of what went wrong.
fn install_restoring_panic_hook(restore: impl Fn() + Send + Sync + 'static) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// The restore runs first, then whatever hook was there before.
    #[test]
    fn the_panic_hook_restores_then_chains_to_the_previous_hook() {
        let order = Arc::new(AtomicUsize::new(0));
        let (restored_at, previous_at) =
            (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        {
            let (order, previous_at) = (Arc::clone(&order), Arc::clone(&previous_at));
            std::panic::set_hook(Box::new(move |_| {
                previous_at.store(order.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            }));
        }
        {
            let (order, restored_at) = (Arc::clone(&order), Arc::clone(&restored_at));
            install_restoring_panic_hook(move || {
                restored_at.store(order.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            });
        }

        let outcome = std::panic::catch_unwind(|| panic!("boom"));
        drop(std::panic::take_hook());

        assert!(outcome.is_err());
        assert_eq!(restored_at.load(Ordering::SeqCst), 1, "restore runs first");
        assert_eq!(previous_at.load(Ordering::SeqCst), 2, "then the old hook");
    }
}
