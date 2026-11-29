//! Keys while the scene-profile editor is open; the modal answers every key itself.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::tui::action::{SceneProfileAction, TuiAction};
use crate::tui::model::{SceneProfileEditor, SceneProfileStage};

/// Keys of the scene-profile editor, which are the stage's alone: the modal
/// answers every key itself, so nothing typed at it can reach the dashboard
/// behind it.
///
/// The motions carry a count of 1 rather than the model's count prefix,
/// because no digit is bound here — a count typed at the dashboard is cleared
/// on the way in, and one typed at the modal never starts.
pub(super) fn scene_profile_key(editor: &SceneProfileEditor, key: KeyEvent) -> Option<TuiAction> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    // Ctrl-C ends the program from here as it does from every other screen;
    // it is matched first so the plain `c` binding below cannot shadow it.
    if ctrl && key.code == KeyCode::Char('c') {
        return Some(TuiAction::Quit);
    }

    // A delete waiting to be confirmed owns the keyboard until it is answered.
    // Nothing else on the picker may run while the footer is asking a yes/no
    // question — an `a` typed at it would activate a profile the user believes
    // they are being asked about deleting.
    if editor.pending_delete().is_some() {
        return match key.code {
            KeyCode::Char('y') | KeyCode::Enter if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::DeleteConfirm))
            }
            KeyCode::Char('n') | KeyCode::Char('q') if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::DeleteCancel))
            }
            KeyCode::Esc => Some(TuiAction::SceneProfile(SceneProfileAction::DeleteCancel)),
            // Every other key is ignored rather than treated as a "no": a
            // question this consequential is answered on purpose, and a
            // mistyped key that silently dismissed it would leave the user
            // unsure whether the profile had gone.
            _ => None,
        };
    }

    match editor.stage() {
        SceneProfileStage::Picker => match key.code {
            KeyCode::Down | KeyCode::Char('j') if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::NavDown(1)))
            }
            KeyCode::Up | KeyCode::Char('k') if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::NavUp(1)))
            }
            KeyCode::Enter => Some(TuiAction::SceneProfile(SceneProfileAction::PickerConfirm)),
            KeyCode::Char('a') if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::Activate))
            }
            KeyCode::Char('c') if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::ClearActive))
            }
            KeyCode::Char('d') if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::Delete))
            }
            KeyCode::Esc | KeyCode::Char('q') => Some(TuiAction::CloseSceneProfiles),
            _ => None,
        },
        SceneProfileStage::Scenes => match key.code {
            KeyCode::Down | KeyCode::Char('j') if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::NavDown(1)))
            }
            KeyCode::Up | KeyCode::Char('k') if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::NavUp(1)))
            }
            KeyCode::Char('t') if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::ToggleHidden))
            }
            KeyCode::Char('n') if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::BeginNaming))
            }
            KeyCode::Enter => Some(TuiAction::SceneProfile(SceneProfileAction::Save)),
            KeyCode::Esc => Some(TuiAction::SceneProfile(SceneProfileAction::Back)),
            // `q` is deliberately unbound here. It closes the picker one stage
            // up, but on this stage there are unsaved toggles to lose, and
            // muscle memory should not be able to throw them away.
            _ => None,
        },
        SceneProfileStage::Naming => match key.code {
            KeyCode::Char('u') if ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::NameClear))
            }
            KeyCode::Char('w') if ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::NameDeleteWord))
            }
            KeyCode::Backspace => Some(TuiAction::SceneProfile(SceneProfileAction::NameBackspace)),
            KeyCode::Enter => Some(TuiAction::SceneProfile(SceneProfileAction::NameCommit)),
            KeyCode::Esc => Some(TuiAction::SceneProfile(SceneProfileAction::NameCancel)),
            // Space included: on this stage it is a character in a name, not
            // the leader key.
            KeyCode::Char(c) if !ctrl => {
                Some(TuiAction::SceneProfile(SceneProfileAction::NameChar(c)))
            }
            _ => None,
        },
    }
}
