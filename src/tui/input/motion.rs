//! The vertical motions every list shares: j/k, g/G, Ctrl-D/Ctrl-U.

use crossterm::event::KeyCode;

use crate::tui::action::TuiAction;
use crate::tui::keymap::Pending;

/// The motions every screen shares, in one place so a key bound here works
/// wherever there is something to move.
///
/// The plain (unmodified) motions are guarded on `!ctrl` because the
/// dashboard gives `Ctrl-hjkl` and `Ctrl`+arrows to cross-panel focus, and a
/// modifier must never fall through to the unmodified binding on the same key.
/// Sideways keys are absent on purpose: `h`/`l` mean "previous/next channel
/// strip" in the audio matrix and nothing anywhere else, so
/// [`main_key`] handles them itself.
pub(super) fn motion_key(code: KeyCode, ctrl: bool, count: usize) -> Option<TuiAction> {
    match code {
        KeyCode::Char('d') if ctrl => Some(TuiAction::NavHalfPageDown),
        KeyCode::Char('u') if ctrl => Some(TuiAction::NavHalfPageUp),
        KeyCode::Up | KeyCode::Char('k') if !ctrl => Some(TuiAction::NavUp(count)),
        KeyCode::Down | KeyCode::Char('j') if !ctrl => Some(TuiAction::NavDown(count)),
        KeyCode::PageUp => Some(TuiAction::NavHalfPageUp),
        KeyCode::PageDown => Some(TuiAction::NavHalfPageDown),
        KeyCode::Char('g') if !ctrl => Some(TuiAction::SetPending(Pending::G)),
        KeyCode::Char('G') if !ctrl => Some(TuiAction::NavBottom),
        // `End`, `Home` and the page keys are left unguarded: nothing binds a
        // Ctrl-modified version of them, so there is no binding to shadow.
        KeyCode::End => Some(TuiAction::NavBottom),
        KeyCode::Home => Some(TuiAction::NavTop),
        _ => None,
    }
}
