//! The scene-profile editor's own actions.

use rust_i18n::t;

use super::effects::{DaemonWork, Dispatched, daemon, done};
use super::outcome::ActionOutcome;
use crate::ipc::protocol::ServerCommand;
use crate::tui::action::SceneProfileAction;
use crate::tui::model::{TextField, TuiModel};

/// The scene-profile editor's own actions, split out of [`dispatch`] because
/// they are only reachable while the modal is open and none of them needs
/// anything from [`ActionCtx`].
pub(super) fn scene_profile_action(action: SceneProfileAction, model: &mut TuiModel) -> Dispatched {
    match action {
        SceneProfileAction::NavUp(rows) => {
            model.scene_profile_nav_up(rows);
            done()
        }
        SceneProfileAction::NavDown(rows) => {
            model.scene_profile_nav_down(rows);
            done()
        }
        SceneProfileAction::Select(index) => {
            model.scene_profile_set_cursor(index);
            done()
        }
        SceneProfileAction::PickerConfirm => {
            model.scene_profile_confirm_picker();
            done()
        }
        SceneProfileAction::Activate => match selected_scene_profile_name(model) {
            Some(name) => {
                model.close_scene_profiles();
                daemon(DaemonWork::SceneProfileActivate(name))
            }
            None => new_scene_profile_row_status(model),
        },
        SceneProfileAction::ClearActive => {
            model.close_scene_profiles();
            daemon(DaemonWork::SceneProfileClear)
        }
        // `d` asks; it does not delete. The daemon rewrites the config file
        // and keeps no backup, so the profile is gone for good once the
        // command is sent — and `d` sits one key away from `a`.
        SceneProfileAction::Delete => match model.scene_profile_request_delete() {
            Some(name) => Dispatched::Done(ActionOutcome::status(
                t!(
                    model.symbol(
                        "tui.panels.scene_profiles.delete_asked",
                        "tui.panels.scene_profiles.delete_asked_ascii",
                    ),
                    name = name
                )
                .into_owned(),
            )),
            None => new_scene_profile_row_status(model),
        },
        SceneProfileAction::DeleteConfirm => {
            match model.scene_profile_confirm_delete() {
                Some(name) => {
                    model.close_scene_profiles();
                    daemon(DaemonWork::Targeted(
                        ServerCommand::DeleteSceneProfile,
                        name,
                    ))
                }
                // Nothing was armed, so there is nothing to confirm: a `y` that
                // arrived after the question had already been answered.
                None => done(),
            }
        }
        SceneProfileAction::DeleteCancel => {
            let name = model
                .scene_profile_pending_delete()
                .map(ToString::to_string);
            model.scene_profile_cancel_delete();
            match name {
                Some(name) => Dispatched::Done(ActionOutcome::status(
                    t!("tui.panels.scene_profiles.delete_cancelled", name = name).into_owned(),
                )),
                None => done(),
            }
        }
        SceneProfileAction::ToggleHidden => {
            model.scene_profile_toggle_hidden();
            done()
        }
        SceneProfileAction::BeginNaming => {
            model.scene_profile_begin_naming();
            done()
        }
        SceneProfileAction::NameChar(c) => {
            model.scene_profile_edit_name(|name| name.push(c));
            done()
        }
        SceneProfileAction::NameBackspace => {
            model.scene_profile_edit_name(TextField::backspace);
            done()
        }
        SceneProfileAction::NameClear => {
            model.scene_profile_edit_name(TextField::clear);
            done()
        }
        SceneProfileAction::NameDeleteWord => {
            model.scene_profile_edit_name(TextField::delete_word);
            done()
        }
        SceneProfileAction::NameCommit => {
            match model.scene_profile_commit_name() {
                Ok(()) => done(),
                // A name that cannot be saved keeps the user on the naming stage
                // rather than dropping them back onto the scene list with nothing
                // to show for the keypress — and says why, since an Enter that
                // appears to do nothing reads as a broken key.
                Err(error) => {
                    Dispatched::Done(ActionOutcome::status(t!(error.message_key()).into_owned()))
                }
            }
        }
        SceneProfileAction::NameCancel => {
            model.scene_profile_cancel_name();
            done()
        }
        SceneProfileAction::Save => save_scene_profile(model),
        SceneProfileAction::Back => {
            model.scene_profile_back();
            done()
        }
    }
}

/// Name of the scene profile under the picker cursor, or `None` on the "new
/// scene profile" row, which names nothing that exists yet.
fn selected_scene_profile_name(model: &TuiModel) -> Option<String> {
    model
        .selected_scene_profile()
        .map(|profile| profile.name.clone())
}

/// What the keys that need a profile say when the cursor is on the row that
/// has none: the "new scene profile" row.
///
/// These do not return silently, which would be indistinguishable from a
/// broken key — the footer at that moment is advertising `a activate` and
/// `d delete`, so the one thing the user must not conclude is that the
/// feature does not work.
fn new_scene_profile_row_status(model: &TuiModel) -> Dispatched {
    Dispatched::Done(ActionOutcome::status(
        t!(model.symbol(
            "tui.panels.scene_profiles.new_row_selected",
            "tui.panels.scene_profiles.new_row_selected_ascii",
        ))
        .into_owned(),
    ))
}

/// Enter on the scene list: hand the profile to the daemon, or — when it has
/// no name yet, which is every profile made from row 0 that was `Esc`aped out
/// of the naming stage — ask for one first.
fn save_scene_profile(model: &mut TuiModel) -> Dispatched {
    let Some(editor) = model.scene_profile.as_ref() else {
        return done();
    };
    let Some(save) = editor.save_request() else {
        model.scene_profile_begin_naming();
        return done();
    };

    let work = DaemonWork::SceneProfileSave {
        name: save.name,
        hidden: save.hidden,
        editing: save.editing,
    };
    model.close_scene_profiles();
    daemon(work)
}
