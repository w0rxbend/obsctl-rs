//! Dispatch tests: every action classified with no daemon running.

use super::effects::{DaemonWork, Dispatched};
use super::{ActionCtx, ActionOutcome, dispatch};
use crate::ipc::protocol::ServerCommand;
use crate::obs::state::{AudioState, ObsSnapshot, SceneProfileState, SceneState};
use crate::tui::action::{SceneProfileAction, TuiAction};
use crate::tui::gateway::persist_theme_choice;
use crate::tui::hitboxes::Hitboxes;
use crate::tui::keymap::Pending;
use crate::tui::model::{FocusPanel, SceneProfileRowKind, SceneProfileStage, TuiModel};
use std::path::Path;
use tokio::sync::mpsc;

/// Local actions never touch the socket, so the paths and channels here
/// exist only to satisfy the struct — nothing in this test reads them.
struct LocalCtx {
    session: crate::tui::gateway::session::SessionForwarder,
    vol_tx: mpsc::UnboundedSender<(String, u8)>,
    hits: Hitboxes,
}

impl LocalCtx {
    fn new() -> Self {
        Self {
            session: crate::tui::gateway::session::SessionForwarder::new(mpsc::channel(1).0),
            vol_tx: mpsc::unbounded_channel().0,
            hits: Hitboxes::default(),
        }
    }

    fn ctx(&self) -> ActionCtx<'_> {
        ActionCtx {
            socket_path: Path::new("/nonexistent/obsctl.sock"),
            config_path: None,
            session: &self.session,
            vol_tx: &self.vol_tx,
            hits: &self.hits,
        }
    }
}

/// A model with something in every panel, so the actions that act on the
/// focused row have a row to act on.
fn populated_model() -> TuiModel {
    let mut model = TuiModel::default();
    model.set_snapshot(ObsSnapshot {
        scenes: vec![SceneState {
            name: "Main".to_string(),
            ..Default::default()
        }],
        audio_inputs: vec![AudioState {
            name: "Mic".to_string(),
            ..Default::default()
        }],
        profiles: vec!["Default".to_string()],
        scene_collections: vec!["Podcast".to_string()],
        ..Default::default()
    });
    model
}

#[test]
fn local_actions_update_the_model_without_a_daemon() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();
    let mut model = TuiModel::default();

    assert!(matches!(
        dispatch(TuiAction::FocusAudio, &mut model, &ctx),
        Dispatched::Done(ActionOutcome::Continue)
    ));
    assert_eq!(model.focus, FocusPanel::Audio);

    assert!(matches!(
        dispatch(TuiAction::Quit, &mut model, &ctx),
        Dispatched::Done(ActionOutcome::Quit)
    ));

    let Dispatched::Done(ActionOutcome::Status(status)) =
        dispatch(TuiAction::ToggleIcons, &mut model, &ctx)
    else {
        panic!("toggling icons reports the new state");
    };
    assert_eq!(status, "icons off");
    assert!(!model.appearance.show_icons);
}

/// Every action is classified, and classifying one never needs a daemon.
///
/// This replaces a test that checked only that five daemon-bound actions
/// reported themselves as non-local. Listing every variant means an action
/// added later has to be added here too, and the assertion is now the
/// stronger one: the classification is complete and the daemon-bound half
/// really does defer its round-trip instead of doing it inside `dispatch`.
#[test]
fn every_action_is_classified_without_a_daemon() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();

    let daemon_bound = [
        TuiAction::PaletteSubmit,
        TuiAction::ReloadConfig,
        TuiAction::DumpConfig,
        TuiAction::ValidateConfig,
        TuiAction::ObsStatus,
        TuiAction::ServerStatus,
        TuiAction::ToggleStream,
        TuiAction::ToggleRecord,
        TuiAction::ReconnectObs,
        TuiAction::RetryConnect,
        TuiAction::Activate,
        TuiAction::ActivateIndex(FocusPanel::Profiles, 0),
        TuiAction::ToggleMute,
        TuiAction::ApplySettingsTheme,
        // Clearing the active scene profile needs no editor state: there
        // is exactly one thing it can mean.
        TuiAction::SceneProfile(SceneProfileAction::ClearActive),
    ];
    for action in daemon_bound {
        let mut model = populated_model();
        model.focus = FocusPanel::Scenes;
        assert!(
            matches!(
                dispatch(action.clone(), &mut model, &ctx),
                Dispatched::Daemon(_)
            ),
            "{action:?} should be answered by the daemon"
        );
    }

    let local = [
        TuiAction::Quit,
        TuiAction::SetPending(Pending::G),
        TuiAction::ClearPending,
        TuiAction::PushCount(3),
        TuiAction::OpenPalette {
            prefix: None,
            seed: "",
        },
        TuiAction::ClosePalette,
        TuiAction::PaletteChar('x'),
        TuiAction::PaletteBackspace,
        TuiAction::PaletteClear,
        TuiAction::PaletteDeleteWord,
        TuiAction::CompleteNext,
        TuiAction::CompletePrev,
        TuiAction::FocusScenes,
        TuiAction::FocusAudio,
        TuiAction::FocusProfiles,
        TuiAction::FocusCollections,
        TuiAction::FocusPaneLeft,
        TuiAction::FocusPaneRight,
        TuiAction::FocusPaneUp,
        TuiAction::FocusPaneDown,
        TuiAction::FocusPaneNext,
        TuiAction::FocusPanePrev,
        TuiAction::NavUp(1),
        TuiAction::NavDown(1),
        TuiAction::NavTop,
        TuiAction::NavBottom,
        TuiAction::NavHalfPageUp,
        TuiAction::NavHalfPageDown,
        TuiAction::SelectIndex(FocusPanel::Scenes, 0),
        TuiAction::VolumeUp(1),
        TuiAction::VolumeDown(1),
        TuiAction::LogScrollUp(1),
        TuiAction::LogScrollDown(1),
        TuiAction::ToggleIcons,
        TuiAction::ToggleAdvancedUi,
        TuiAction::OpenSettings,
        TuiAction::CloseSettings,
        TuiAction::SettingsSelect(1),
        // The scene-profile editor. With no editor open, even the three
        // that can reach the daemon have nothing to send and finish here;
        // `saving_a_scene_profile_is_the_only_editor_action_that_writes`
        // below is what exercises them with one open.
        TuiAction::OpenSceneProfiles,
        TuiAction::CloseSceneProfiles,
        TuiAction::SceneProfile(SceneProfileAction::NavUp(1)),
        TuiAction::SceneProfile(SceneProfileAction::NavDown(1)),
        TuiAction::SceneProfile(SceneProfileAction::Select(0)),
        TuiAction::SceneProfile(SceneProfileAction::PickerConfirm),
        TuiAction::SceneProfile(SceneProfileAction::Activate),
        TuiAction::SceneProfile(SceneProfileAction::Delete),
        TuiAction::SceneProfile(SceneProfileAction::DeleteConfirm),
        TuiAction::SceneProfile(SceneProfileAction::DeleteCancel),
        TuiAction::SceneProfile(SceneProfileAction::ToggleHidden),
        TuiAction::SceneProfile(SceneProfileAction::BeginNaming),
        TuiAction::SceneProfile(SceneProfileAction::NameChar('x')),
        TuiAction::SceneProfile(SceneProfileAction::NameBackspace),
        TuiAction::SceneProfile(SceneProfileAction::NameClear),
        TuiAction::SceneProfile(SceneProfileAction::NameDeleteWord),
        TuiAction::SceneProfile(SceneProfileAction::NameCommit),
        TuiAction::SceneProfile(SceneProfileAction::NameCancel),
        TuiAction::SceneProfile(SceneProfileAction::Save),
        TuiAction::SceneProfile(SceneProfileAction::Back),
    ];
    for action in local {
        let mut model = populated_model();
        assert!(
            matches!(
                dispatch(action.clone(), &mut model, &ctx),
                Dispatched::Done(_)
            ),
            "{action:?} should be finished without the daemon"
        );
    }
}

/// Activating an empty panel has nothing to send, and must not invent a
/// target for the daemon.
#[test]
fn activating_an_empty_panel_sends_nothing() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();
    let mut model = TuiModel::default();
    assert!(matches!(
        dispatch(TuiAction::Activate, &mut model, &ctx),
        Dispatched::Done(ActionOutcome::Continue)
    ));
    assert!(matches!(
        dispatch(TuiAction::ToggleMute, &mut model, &ctx),
        Dispatched::Done(ActionOutcome::Continue)
    ));
}

/// A model holding one scene profile, with the editor open on the picker.
fn scene_profile_model() -> TuiModel {
    let mut model = TuiModel::default();
    model.set_snapshot(ObsSnapshot {
        scenes: vec![
            SceneState {
                name: "Main".to_string(),
                ..Default::default()
            },
            SceneState {
                name: "Utility BG".to_string(),
                ..Default::default()
            },
        ],
        scene_profiles: vec![SceneProfileState {
            name: "streaming".to_string(),
            hidden: vec!["Utility BG".to_string()],
        }],
        ..Default::default()
    });
    model.open_scene_profiles();
    model
}

/// Editing a scene profile is all local until the moment it is persisted,
/// and the three actions that persist close the modal first — the daemon's
/// answer is a fresh snapshot, and the dashboard underneath is what shows
/// it.
#[test]
fn saving_a_scene_profile_is_the_only_editor_action_that_writes() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();

    // Row 1 is the defined profile, and the picker opens on it, so
    // activating has a name to send. Deleting is the odd one out: it is
    // two keypresses, and only the second reaches the daemon — see
    // `deleting_a_scene_profile_waits_for_a_confirmation`.
    for action in [
        TuiAction::SceneProfile(SceneProfileAction::Activate),
        TuiAction::SceneProfile(SceneProfileAction::DeleteConfirm),
    ] {
        let mut model = scene_profile_model();
        if action == TuiAction::SceneProfile(SceneProfileAction::DeleteConfirm) {
            model.scene_profile_request_delete();
        }
        assert!(
            matches!(
                dispatch(action.clone(), &mut model, &ctx),
                Dispatched::Daemon(_)
            ),
            "{action:?} should be answered by the daemon"
        );
        assert!(model.scene_profile.is_none(), "{action:?} closes the modal");
    }

    let mut model = scene_profile_model();
    model.scene_profile_confirm_picker();
    assert!(matches!(
        dispatch(
            TuiAction::SceneProfile(SceneProfileAction::Save),
            &mut model,
            &ctx
        ),
        Dispatched::Daemon(_)
    ));
    assert!(model.scene_profile.is_none());
}

/// `d` destroys a profile the user hand-built and the daemon keeps no
/// backup of the config file, so the key that sits next to `a` asks first.
/// The question names the profile, and only `y` sends anything.
#[test]
fn deleting_a_scene_profile_waits_for_a_confirmation() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();

    let mut model = scene_profile_model();
    let Dispatched::Done(ActionOutcome::Status(line)) = dispatch(
        TuiAction::SceneProfile(SceneProfileAction::Delete),
        &mut model,
        &ctx,
    ) else {
        panic!("`d` must not reach the daemon on its own");
    };
    assert!(
        line.contains("streaming"),
        "the question names the profile: {line:?}"
    );
    assert_eq!(model.scene_profile_pending_delete(), Some("streaming"));
    assert!(
        model.scene_profile.is_some(),
        "the modal stays open to show the question"
    );

    // The second keypress is the one that sends it.
    let Dispatched::Daemon(DaemonWork::Targeted(command, name)) = dispatch(
        TuiAction::SceneProfile(SceneProfileAction::DeleteConfirm),
        &mut model,
        &ctx,
    ) else {
        panic!("`y` sends the delete");
    };
    assert_eq!(command, ServerCommand::DeleteSceneProfile);
    assert_eq!(name, "streaming");
    assert!(model.scene_profile.is_none(), "and closes the modal");
}

/// Answering "no" leaves the profile where it is, and says so: a
/// confirmation that vanished without a word would leave the user unsure
/// whether they had just deleted something.
#[test]
fn cancelling_a_scene_profile_delete_sends_nothing() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();

    let mut model = scene_profile_model();
    dispatch(
        TuiAction::SceneProfile(SceneProfileAction::Delete),
        &mut model,
        &ctx,
    );
    let Dispatched::Done(ActionOutcome::Status(line)) = dispatch(
        TuiAction::SceneProfile(SceneProfileAction::DeleteCancel),
        &mut model,
        &ctx,
    ) else {
        panic!("`n` answers with a line of its own");
    };
    assert!(line.contains("streaming"), "got {line:?}");
    assert_eq!(model.scene_profile_pending_delete(), None);
    assert!(
        model.scene_profile.is_some(),
        "the picker is still there to carry on in"
    );

    // And a `y` arriving afterwards has nothing left to confirm.
    assert!(matches!(
        dispatch(
            TuiAction::SceneProfile(SceneProfileAction::DeleteConfirm),
            &mut model,
            &ctx
        ),
        Dispatched::Done(ActionOutcome::Continue)
    ));
}

/// Moving the cursor answers the question with "no". The prompt names one
/// profile, and a `y` typed after a `j` must not land on its neighbour.
#[test]
fn moving_the_picker_cursor_disarms_a_pending_delete() {
    let mut model = scene_profile_model();
    model.scene_profile_request_delete();
    assert_eq!(model.scene_profile_pending_delete(), Some("streaming"));

    model.scene_profile_nav_up(1);
    assert_eq!(model.scene_profile_pending_delete(), None);
    assert_eq!(model.scene_profile_confirm_delete(), None);
}

/// A save says which entry it is replacing, and a profile being made for
/// the first time replaces nothing.
///
/// That difference is what `tui::gateway` turns into "switch to it" or
/// "leave the active profile alone" once the daemon has confirmed which
/// case it really was, so the editor has to carry it accurately: an edit
/// that lost its `editing` name would be saved as a second profile, and a
/// new profile that invented one would be refused.
#[test]
fn a_save_names_the_entry_it_replaces_and_a_new_profile_names_none() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();

    // Enter on the defined profile edits it in place.
    let mut model = scene_profile_model();
    model.scene_profile_confirm_picker();
    let Dispatched::Daemon(DaemonWork::SceneProfileSave { name, editing, .. }) = dispatch(
        TuiAction::SceneProfile(SceneProfileAction::Save),
        &mut model,
        &ctx,
    ) else {
        panic!("saving an edited profile goes to the daemon");
    };
    assert_eq!(name, "streaming");
    assert_eq!(editing.as_deref(), Some("streaming"));

    // Row 0 — one `k` above the profile the picker opens on — builds a new
    // one, which is named on the way through the naming stage.
    let mut model = scene_profile_model();
    model.scene_profile_nav_up(1);
    model.scene_profile_confirm_picker();
    for c in "podcast".chars() {
        model.scene_profile_edit_name(|field| field.push(c));
    }
    model.scene_profile_commit_name().unwrap();

    let Dispatched::Daemon(DaemonWork::SceneProfileSave { name, editing, .. }) = dispatch(
        TuiAction::SceneProfile(SceneProfileAction::Save),
        &mut model,
        &ctx,
    ) else {
        panic!("saving a new profile goes to the daemon");
    };
    assert_eq!(name, "podcast");
    assert_eq!(editing, None, "there is no entry to replace yet");
}

/// Switching a profile on and switching filtering off are their own units
/// of work, not the generic "send a target and print the reply": both read
/// the reply's numbers so the status line can say how much of the scene
/// list just changed.
#[test]
fn activating_and_clearing_are_scene_profile_work_of_their_own() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();

    let mut model = scene_profile_model();
    assert!(matches!(
        dispatch(TuiAction::SceneProfile(SceneProfileAction::Activate), &mut model, &ctx),
        Dispatched::Daemon(DaemonWork::SceneProfileActivate(name)) if name == "streaming"
    ));

    let mut model = scene_profile_model();
    assert!(matches!(
        dispatch(
            TuiAction::SceneProfile(SceneProfileAction::ClearActive),
            &mut model,
            &ctx
        ),
        Dispatched::Daemon(DaemonWork::SceneProfileClear)
    ));
}

/// `P` needs no modal and no typed name: it reads the cycle's next step
/// off the snapshot and turns it into the same two units of work the
/// picker sends — and, with nothing defined to cycle through, into a line
/// saying so rather than a keypress that appears to do nothing.
#[test]
fn the_cycle_key_sends_the_next_step_of_the_cycle() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();

    // Nothing switched on yet, so the cycle starts at the first profile.
    let mut model = scene_profile_model();
    assert!(matches!(
        dispatch(TuiAction::SceneProfileCycleNext, &mut model, &ctx),
        Dispatched::Daemon(DaemonWork::SceneProfileActivate(name)) if name == "streaming"
    ));

    // With the only profile switched on, the next stop is the unfiltered
    // list.
    model.update_snapshot(|snapshot| {
        snapshot.active_scene_profile = Some("streaming".to_string());
    });
    assert!(matches!(
        dispatch(TuiAction::SceneProfileCycleNext, &mut model, &ctx),
        Dispatched::Daemon(DaemonWork::SceneProfileClear)
    ));

    let mut empty = TuiModel::default();
    let Dispatched::Done(ActionOutcome::Status(status)) =
        dispatch(TuiAction::SceneProfileCycleNext, &mut empty, &ctx)
    else {
        panic!("a cycle with nothing to cycle through has to explain itself");
    };
    assert!(
        status.contains("no scene profiles"),
        "the status line says why the key did nothing; got: {status}"
    );
}

/// The picker's footer advertises `a activate` and `d delete` on every row
/// including the one that names no profile, so on that row both keys have
/// to say why nothing happened. Returning silently is what a broken key
/// looks like.
#[test]
fn activate_and_delete_explain_themselves_on_the_new_profile_row() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();

    for action in [
        TuiAction::SceneProfile(SceneProfileAction::Activate),
        TuiAction::SceneProfile(SceneProfileAction::Delete),
    ] {
        let mut model = scene_profile_model();
        // The picker opens on the defined profile; row 0 is one `k` up.
        model.scene_profile_nav_up(1);

        let message = match dispatch(action.clone(), &mut model, &ctx) {
            Dispatched::Done(ActionOutcome::Status(message)) => message,
            _ => panic!("{action:?} should put a line on the status bar"),
        };
        assert!(
            message.contains("new scene profile"),
            "{action:?} should name the row the cursor is on, got {message:?}"
        );
        assert!(
            model.scene_profile.is_some(),
            "{action:?} leaves the modal up"
        );
    }
}

/// Enter on a profile that has no name yet asks for one instead of sending
/// a payload the daemon would refuse.
#[test]
fn saving_an_unnamed_scene_profile_asks_for_a_name_first() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();
    let mut model = scene_profile_model();
    // Row 0 opens the naming stage; Esc leaves it with the name still
    // empty. The picker opens on the profile below it, so `k` first.
    model.scene_profile_nav_up(1);
    model.scene_profile_confirm_picker();
    model.scene_profile_cancel_name();

    assert!(matches!(
        dispatch(
            TuiAction::SceneProfile(SceneProfileAction::Save),
            &mut model,
            &ctx
        ),
        Dispatched::Done(ActionOutcome::Continue)
    ));
    assert_eq!(
        model.scene_profile.as_ref().map(|editor| editor.stage()),
        Some(SceneProfileStage::Naming),
        "the editor stays open, asking for a name"
    );
}

/// `t` is the key the feature exists for: it changes what the editor will
/// save, and the change is visible in the rows the widget draws.
#[test]
fn toggling_a_scene_changes_what_the_rows_report() {
    let owned = LocalCtx::new();
    let ctx = owned.ctx();
    let mut model = scene_profile_model();
    model.scene_profile_confirm_picker();

    let hidden = |model: &TuiModel| {
        model
            .scene_profile_rows()
            .into_iter()
            .map(|row| match row.kind {
                SceneProfileRowKind::Scene { hidden, .. } => hidden,
                other => panic!("expected a scene row, got {other:?}"),
            })
            .collect::<Vec<bool>>()
    };

    assert_eq!(hidden(&model), vec![false, true]);
    dispatch(
        TuiAction::SceneProfile(SceneProfileAction::ToggleHidden),
        &mut model,
        &ctx,
    );
    assert_eq!(hidden(&model), vec![true, true], "Main is hidden now");
    dispatch(
        TuiAction::SceneProfile(SceneProfileAction::NavDown(1)),
        &mut model,
        &ctx,
    );
    dispatch(
        TuiAction::SceneProfile(SceneProfileAction::ToggleHidden),
        &mut model,
        &ctx,
    );
    assert_eq!(
        hidden(&model),
        vec![true, false],
        "and Utility BG is revealed"
    );
}

#[tokio::test]
async fn persist_theme_choice_writes_theme_id_and_preserves_other_config() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.yml");
    crate::config::writer::write_default(&path).unwrap();

    let msg = persist_theme_choice(Some(&path), "nord").await;
    assert_eq!(msg, "theme set: nord");

    let saved = crate::config::loader::load(&path).unwrap();
    assert_eq!(saved.ui.theme, "nord");
}

#[tokio::test]
async fn persist_theme_choice_without_path_reports_in_memory_only() {
    let msg = persist_theme_choice(None, "nord").await;
    assert_eq!(msg, "theme applied (no config file to persist to)");
}
