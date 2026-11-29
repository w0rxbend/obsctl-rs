//! Keys in the settings view (the theme picker).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::dashboard::count_digit;
use super::motion::motion_key;
use crate::tui::action::TuiAction;
use crate::tui::model::TuiModel;

pub(super) fn settings_key(model: &TuiModel, key: KeyEvent) -> Option<TuiAction> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let count = model.count();
    match key.code {
        // Ctrl-C leaves the program from here as it does from the dashboard.
        // It used to be inert in this view, so a user who opened the theme
        // picker had no way out but Esc.
        KeyCode::Char('c') if ctrl => Some(TuiAction::Quit),
        KeyCode::Esc | KeyCode::F(2) | KeyCode::Char('q') => Some(TuiAction::CloseSettings),
        KeyCode::Char(d) if d.is_ascii_digit() => count_digit(model, d),
        KeyCode::Enter => Some(TuiAction::ApplySettingsTheme),
        // Everything else this view moves — `k`/`j`, `gg`, `G`, `Home`/`End`,
        // `PgUp`/`PgDn`, `Ctrl-U`/`Ctrl-D` — is the same motion vocabulary the
        // dashboard uses, resolved by the one function below.
        code => motion_key(code, ctrl, count),
    }
}
