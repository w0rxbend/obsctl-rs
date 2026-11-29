//! Keys while the command palette is open.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::tui::action::TuiAction;
use crate::tui::model::TuiModel;

pub(super) fn palette_key(model: &TuiModel, key: KeyEvent) -> Option<TuiAction> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Esc => Some(TuiAction::ClosePalette),
        KeyCode::Char('c') if ctrl => Some(TuiAction::ClosePalette),
        KeyCode::Char('u') if ctrl => Some(TuiAction::PaletteClear),
        KeyCode::Char('w') if ctrl => Some(TuiAction::PaletteDeleteWord),
        KeyCode::Char('n') if ctrl => Some(TuiAction::CompleteNext),
        KeyCode::Char('p') if ctrl => Some(TuiAction::CompletePrev),
        KeyCode::Enter => Some(TuiAction::PaletteSubmit),
        // Backspacing over the prefix leaves the command line entirely, the
        // way `<BS>` on an empty vim `:` prompt does.
        KeyCode::Backspace if model.command_palette.input.chars().count() <= 1 => {
            Some(TuiAction::ClosePalette)
        }
        KeyCode::Backspace => Some(TuiAction::PaletteBackspace),
        KeyCode::Tab | KeyCode::Down => Some(TuiAction::CompleteNext),
        KeyCode::BackTab | KeyCode::Up => Some(TuiAction::CompletePrev),
        KeyCode::Char(c) => Some(TuiAction::PaletteChar(c)),
        _ => None,
    }
}
