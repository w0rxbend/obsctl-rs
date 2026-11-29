//! Keys on the dashboard, including the count prefix and pending key sequences.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::motion::motion_key;
use crate::tui::action::TuiAction;
use crate::tui::keymap;
use crate::tui::keymap::LEADER;
use crate::tui::model::Pending;
use crate::tui::model::{FocusPanel, TuiModel};

/// Second key of a pending sequence. Anything unmapped dismisses the
/// which-key overlay instead of falling through to the normal bindings —
/// otherwise a typo mid-sequence would fire an unrelated command.
pub(super) fn pending_key(model: &TuiModel, key: KeyEvent) -> Option<TuiAction> {
    match key.code {
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(keymap::resolve(model.pending, c).unwrap_or(TuiAction::ClearPending))
        }
        _ => Some(TuiAction::ClearPending),
    }
}

pub(super) fn main_key(model: &TuiModel, key: KeyEvent) -> Option<TuiAction> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let count = model.count();

    match key.code {
        // Ctrl-modified bindings are matched first so the modifier always
        // wins over the plain binding on the same key.
        KeyCode::Char('c') if ctrl => Some(TuiAction::Quit),
        KeyCode::Char('t') if ctrl => Some(TuiAction::OpenSettings),
        KeyCode::Left | KeyCode::Char('h') if ctrl => Some(TuiAction::FocusPaneLeft),
        KeyCode::Right | KeyCode::Char('l') if ctrl => Some(TuiAction::FocusPaneRight),
        KeyCode::Up | KeyCode::Char('k') if ctrl => Some(TuiAction::FocusPaneUp),
        KeyCode::Down | KeyCode::Char('j') if ctrl => Some(TuiAction::FocusPaneDown),

        KeyCode::F(2) => Some(TuiAction::OpenSettings),
        KeyCode::Esc => Some(TuiAction::ClearPending),
        KeyCode::Tab => Some(TuiAction::FocusPaneNext),
        KeyCode::BackTab => Some(TuiAction::FocusPanePrev),

        // Command line. `:` is the vim prompt; `/` stays mapped as a legacy
        // alias and inserts itself, so both keep working verbatim.
        KeyCode::Char(':') => Some(TuiAction::OpenPalette {
            prefix: Some(':'),
            seed: "",
        }),
        KeyCode::Char('/') => Some(TuiAction::OpenPalette {
            prefix: Some('/'),
            seed: "",
        }),

        // Pending sequences. `g` is a prefix too, but it is one of the shared
        // motions, so `motion_key` opens it below.
        KeyCode::Char(LEADER) => Some(TuiAction::SetPending(Pending::Leader)),
        KeyCode::Char(d) if d.is_ascii_digit() => count_digit(model, d),

        KeyCode::Char('q') => Some(TuiAction::Quit),
        KeyCode::Char('r') => Some(TuiAction::ReloadConfig),
        KeyCode::Char('D') => Some(TuiAction::DumpConfig),
        KeyCode::Char('R') => Some(TuiAction::RetryConnect),

        // Panel focus
        KeyCode::Char('s') => Some(TuiAction::FocusScenes),
        KeyCode::Char('a') => Some(TuiAction::FocusAudio),
        KeyCode::Char('p') => Some(TuiAction::FocusProfiles),
        KeyCode::Char('c') => Some(TuiAction::FocusCollections),

        // Scene profiles. Upper case, because the lower-case `p` above focuses
        // the Profiles panel and an OBS profile is a different thing entirely.
        // Every other route to switching scene profiles — the modal, the
        // palette — costs several keystrokes and a typed name, which is what
        // made a feature whose whole point is flipping between two scene
        // layouts feel like it had no switch.
        KeyCode::Char('P') => Some(TuiAction::SceneProfileCycleNext),

        // Audio-panel actions. The audio matrix draws its inputs as vertical
        // channel strips laid out left to right, so its axes are the other
        // way round from the list panels: sideways moves between inputs and
        // up/down rides the fader, matching the direction of the fader on
        // screen. These have to be matched before the generic motions below,
        // which would otherwise claim the same keys.
        KeyCode::Char('m') if model.focus == FocusPanel::Audio => Some(TuiAction::ToggleMute),
        KeyCode::Left | KeyCode::Char('h') if model.focus == FocusPanel::Audio => {
            Some(TuiAction::NavUp(count))
        }
        KeyCode::Right | KeyCode::Char('l') if model.focus == FocusPanel::Audio => {
            Some(TuiAction::NavDown(count))
        }
        KeyCode::Up | KeyCode::Char('k') if model.focus == FocusPanel::Audio => {
            Some(TuiAction::VolumeUp(count))
        }
        KeyCode::Down | KeyCode::Char('j') if model.focus == FocusPanel::Audio => {
            Some(TuiAction::VolumeDown(count))
        }

        KeyCode::Enter => Some(TuiAction::Activate),

        // Motions, shared with the settings view.
        code => motion_key(code, ctrl, count),
    }
}

/// `0` only extends an existing count — on its own it is vim's
/// start-of-line motion, which this UI has nothing to do with.
pub(super) fn count_digit(model: &TuiModel, digit: char) -> Option<TuiAction> {
    let digit = digit.to_digit(10)?;
    if digit == 0 && model.pending_count.is_none() {
        return None;
    }
    Some(TuiAction::PushCount(digit))
}
