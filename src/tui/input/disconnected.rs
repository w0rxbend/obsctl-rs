//! Keys on the "daemon not reachable" page: the two it advertises.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::tui::action::TuiAction;

/// "Press R to retry, q to quit." Everything else would act on a dashboard,
/// palette or which-key popup that is not on screen, so it does nothing.
pub(super) fn disconnected_key(key: KeyEvent) -> Option<TuiAction> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Char('c') if ctrl => Some(TuiAction::Quit),
        KeyCode::Char('q') => Some(TuiAction::Quit),
        KeyCode::Char('R') => Some(TuiAction::RetryConnect),
        _ => None,
    }
}
