//! Scene-profile editor tests, driven through `TuiModel` as the UI drives
//! them. They live beside the editor so they can read its private state.

use super::*;
use crate::obs::state::{ObsSnapshot, SceneProfileState, SceneState};
use crate::tui::model::{TextField, TuiModel};

fn make_scene(name: &str, hidden: bool) -> SceneState {
    SceneState {
        name: name.to_string(),
        hidden,
        ..Default::default()
    }
}

fn model_with_scenes(scenes: Vec<SceneState>) -> TuiModel {
    let mut model = TuiModel::default();
    model.set_snapshot(ObsSnapshot {
        scenes,
        ..Default::default()
    });
    model
}

// --- the scene-profile editor ---

/// Two scenes, one of them hidden by the config's per-scene flag, and one
/// scene profile that hides the other one instead.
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
                hidden: true,
                ..Default::default()
            },
        ],
        scene_profiles: vec![SceneProfileState {
            name: "streaming".to_string(),
            hidden: vec!["Main".to_string()],
        }],
        active_scene_profile: Some("streaming".to_string()),
        ..Default::default()
    });
    model
}

fn labels(rows: &[SceneProfileRow]) -> Vec<&str> {
    rows.iter().map(|row| row.label.as_str()).collect()
}

/// The editor shows every scene, not the visible ones the dashboard draws
/// — choosing what to hide means seeing what is already hidden.
#[test]
fn the_scene_stage_lists_scenes_the_dashboard_does_not() {
    let mut model = scene_profile_model();
    assert_eq!(model.scenes().len(), 1, "the dashboard hides 'Main'");

    model.open_scene_profiles();
    model.scene_profile_nav_down(1);
    model.scene_profile_confirm_picker();

    let rows = model.scene_profile_rows();
    assert_eq!(labels(&rows), vec!["Main", "Utility BG"]);
    assert_eq!(
        rows[0].kind,
        SceneProfileRowKind::Scene {
            hidden: true,
            current: false
        },
        "the loaded profile hides Main"
    );
    assert_eq!(
        rows[1].kind,
        SceneProfileRowKind::Scene {
            hidden: false,
            current: false
        },
        "and reveals the scene the per-scene flag hides"
    );
}

#[test]
fn toggling_a_scene_hides_it_and_toggling_again_reveals_it() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    model.scene_profile_nav_down(1);
    model.scene_profile_confirm_picker();

    // Cursor on "Main", which this profile hides.
    model.scene_profile_toggle_hidden();
    assert_eq!(
        model.scene_profile_rows()[0].kind,
        SceneProfileRowKind::Scene {
            hidden: false,
            current: false
        }
    );
    model.scene_profile_toggle_hidden();
    assert_eq!(
        model.scene_profile_rows()[0].kind,
        SceneProfileRowKind::Scene {
            hidden: true,
            current: false
        }
    );
}

/// A new profile starts from what is on screen, so saving it straight away
/// cannot silently reveal every scene the config hides today.
#[test]
fn a_new_scene_profile_starts_from_the_scenes_already_hidden() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    // The picker opens on the active profile, so row 0 is one `k` up.
    model.scene_profile_nav_up(1);
    model.scene_profile_confirm_picker();

    let editor = model.scene_profile.as_ref().unwrap();
    assert_eq!(editor.stage, SceneProfileStage::Naming);
    assert_eq!(editor.editing, None);
    assert!(editor.name.value.is_empty());
    assert!(editor.hides("Utility BG"));
    assert!(!editor.hides("Main"));
}

#[test]
fn editing_an_existing_scene_profile_copies_it_whole() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    model.scene_profile_nav_down(1);
    model.scene_profile_confirm_picker();

    let editor = model.scene_profile.as_ref().unwrap();
    assert_eq!(editor.stage, SceneProfileStage::Scenes);
    assert_eq!(editor.editing.as_deref(), Some("streaming"));
    assert_eq!(editor.name.value, "streaming");
    assert!(editor.hides("Main"));
}

#[test]
fn the_picker_marks_the_active_scene_profile_and_counts_what_it_hides() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();

    let rows = model.scene_profile_rows();
    assert_eq!(rows.len(), 2, "the new-profile row plus the one defined");
    assert_eq!(rows[0].kind, SceneProfileRowKind::NewProfile);
    assert_eq!(rows[1].label, "streaming");
    assert_eq!(
        rows[1].kind,
        SceneProfileRowKind::Profile {
            active: true,
            hidden_count: 1,
            listed_count: 1
        }
    );
}

/// The keys the picker's footer advertises — `a`, `d`, Enter — all act on
/// the profile under the cursor, so opening on the row that names no
/// profile left every one of them inert. The editor opens on the profile
/// that is switched on instead.
#[test]
fn the_picker_opens_on_the_active_scene_profile() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();

    assert_eq!(model.scene_profile.as_ref().unwrap().picker_cursor, 1);
    assert_eq!(
        model.selected_scene_profile().map(|p| p.name.as_str()),
        Some("streaming"),
        "so the very next `a` has a profile to activate"
    );
    let rows = model.scene_profile_rows();
    assert!(rows[1].selected);
    assert!(!rows[0].selected, "and the new-profile row is not the one");

    // Row 0 is still one `k` away.
    model.scene_profile_nav_up(1);
    assert_eq!(model.scene_profile.as_ref().unwrap().picker_cursor, 0);
    assert_eq!(model.selected_scene_profile(), None);
}

/// With nothing switched on there is still a profile the user came here
/// for; with no profiles at all the only row there is is the one that
/// makes one.
#[test]
fn the_picker_opens_on_the_first_profile_when_none_is_active() {
    let mut model = scene_profile_model();
    model.update_snapshot(|snapshot| snapshot.active_scene_profile = None);
    model.open_scene_profiles();
    assert_eq!(model.scene_profile.as_ref().unwrap().picker_cursor, 1);

    let mut empty = scene_profile_model();
    empty.update_snapshot(|snapshot| {
        snapshot.scene_profiles.clear();
        snapshot.active_scene_profile = None;
    });
    empty.open_scene_profiles();
    assert_eq!(empty.scene_profile.as_ref().unwrap().picker_cursor, 0);
    assert_eq!(
        empty.scene_profile_rows()[0].kind,
        SceneProfileRowKind::NewProfile
    );
}

/// An `active_scene_profile` naming a profile the config no longer defines
/// is stale state the daemon can hand over; the picker must not open on a
/// row that does not exist.
#[test]
fn an_active_profile_that_is_not_defined_does_not_move_the_cursor_past_the_rows() {
    let mut model = scene_profile_model();
    model.update_snapshot(|snapshot| {
        snapshot.active_scene_profile = Some("gone".to_string());
    });
    model.open_scene_profiles();

    assert_eq!(
        model.scene_profile.as_ref().unwrap().picker_cursor,
        1,
        "the first profile defined, not a row off the end"
    );
}

/// A profile that still names a scene OBS has renamed away hides fewer
/// scenes than it lists, and the picker has to say the number the user can
/// check against the dashboard.
#[test]
fn the_picker_counts_only_the_hidden_names_obs_still_has_a_scene_for() {
    let mut model = scene_profile_model();
    model.update_snapshot(|snapshot| {
        snapshot.scene_profiles[0]
            .hidden
            .push("Renamed Away".to_string());
    });
    model.open_scene_profiles();

    assert_eq!(
        model.scene_profile_rows()[1].kind,
        SceneProfileRowKind::Profile {
            active: true,
            hidden_count: 1,
            listed_count: 2
        }
    );
}

/// A `hidden:` entry naming no scene OBS has gets a row of its own. Without
/// one it could not be seen or toggled, and the next save wrote it straight
/// back out — config that hides nothing and that only a hand edit cleared.
#[test]
fn a_hidden_entry_obs_has_no_scene_for_is_listed_and_can_be_dropped() {
    let mut model = scene_profile_model();
    model.update_snapshot(|snapshot| {
        snapshot.scene_profiles[0]
            .hidden
            .push("Renamed Away".to_string());
    });
    model.open_scene_profiles();
    model.scene_profile_confirm_picker();

    let rows = model.scene_profile_rows();
    assert_eq!(
        labels(&rows),
        vec!["Main", "Utility BG", "Renamed Away"],
        "the stale entry goes after the scenes that do exist"
    );
    assert_eq!(rows[2].kind, SceneProfileRowKind::MissingScene);

    // `t` on that row drops it, which is what takes it out of the payload
    // the next save sends.
    model.scene_profile_set_cursor(2);
    model.scene_profile_toggle_hidden();
    assert!(!model.scene_profile.as_ref().unwrap().hides("Renamed Away"));
    assert_eq!(
        labels(&model.scene_profile_rows()),
        vec!["Main", "Utility BG"],
        "and the row goes with it"
    );
    assert_eq!(
        model.scene_profile.as_ref().unwrap().scene_cursor,
        1,
        "the cursor lands on the last row that is left, not past the end"
    );
}

/// With no scene list to compare against, nothing about a profile's
/// entries is knowable — and the editor must not pretend otherwise.
///
/// A TUI whose daemon has not finished talking to OBS holds a snapshot
/// with no scenes in it. Judging the entries by absence from that list
/// marked every one of them "not a scene OBS has — press t to drop it",
/// which is an invitation to dismantle a perfectly good profile while OBS
/// is merely disconnected.
#[test]
fn nothing_is_stale_while_the_scene_list_is_unknown() {
    let mut model = scene_profile_model();
    model.update_snapshot(|snapshot| {
        snapshot.connected = false;
        snapshot.scenes.clear();
    });
    model.open_scene_profiles();

    // The picker counts the entries as the file lists them rather than
    // reporting "0 of 1 hidden", which would read as a broken profile.
    assert_eq!(
        model.scene_profile_rows()[1].kind,
        SceneProfileRowKind::Profile {
            active: true,
            hidden_count: 1,
            listed_count: 1
        }
    );

    // And the toggle stage offers no rows at all rather than one "drop
    // this entry" row per name the profile holds.
    model.scene_profile_confirm_picker();
    assert!(model.scene_profile.as_ref().unwrap().hides("Main"));
    assert!(
        model.scene_profile_rows().is_empty(),
        "no scenes are known, so there is nothing to list — least of all a
         row inviting the user to delete an entry"
    );

    // `t` with the cursor nowhere in particular cannot drop the entry the
    // profile is holding either.
    model.scene_profile_toggle_hidden();
    assert!(
        model.scene_profile.as_ref().unwrap().hides("Main"),
        "the entry survives a keypress made against an unknown scene list"
    );
}

/// The cycle key walks the profiles in the order the config lists them,
/// stops off at the unfiltered list, and only then comes back round. Two
/// profiles therefore take three presses to return to where they started.
#[test]
fn the_cycle_key_visits_every_profile_and_the_unfiltered_list() {
    let mut model = scene_profile_model();
    model.update_snapshot(|snapshot| {
        snapshot.scene_profiles.push(SceneProfileState {
            name: "recording".to_string(),
            hidden: Vec::new(),
        });
    });

    // "streaming" is switched on, so the next stop is the profile after it.
    assert_eq!(
        model.next_scene_profile(),
        SceneProfileCycle::Activate("recording".to_string())
    );

    model.update_snapshot(|snapshot| {
        snapshot.active_scene_profile = Some("recording".to_string());
    });
    assert_eq!(
        model.next_scene_profile(),
        SceneProfileCycle::Baseline,
        "past the last profile is no profile at all, not a wrap"
    );

    model.update_snapshot(|snapshot| snapshot.active_scene_profile = None);
    assert_eq!(
        model.next_scene_profile(),
        SceneProfileCycle::Activate("streaming".to_string()),
        "and from there back to the first"
    );
}

/// With nothing to cycle through, the keypress has to say so — a key that
/// silently does nothing is the defect this whole feature started with.
#[test]
fn the_cycle_key_has_nowhere_to_go_without_profiles() {
    let mut model = scene_profile_model();
    model.update_snapshot(|snapshot| {
        snapshot.scene_profiles.clear();
        snapshot.active_scene_profile = None;
    });
    assert_eq!(model.next_scene_profile(), SceneProfileCycle::Undefined);

    // And with no snapshot at all — the TUI before the daemon answers.
    assert_eq!(
        TuiModel::default().next_scene_profile(),
        SceneProfileCycle::Undefined
    );
}

/// An `active_scene_profile` the config no longer defines leaves the cycle
/// with no position to advance from; starting over at the first profile is
/// the only step that reaches somewhere real.
#[test]
fn the_cycle_starts_over_when_the_active_profile_is_not_defined() {
    let mut model = scene_profile_model();
    model.update_snapshot(|snapshot| {
        snapshot.active_scene_profile = Some("gone".to_string());
    });
    assert_eq!(
        model.next_scene_profile(),
        SceneProfileCycle::Activate("streaming".to_string())
    );
}

/// Each transition clamps the cursor of the stage it leaves the editor on,
/// so neither cursor can point past its own list.
#[test]
fn editor_cursors_stay_inside_their_own_lists() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();

    model.scene_profile_nav_down(99);
    assert_eq!(model.scene_profile.as_ref().unwrap().picker_cursor, 1);
    model.scene_profile_nav_up(99);
    assert_eq!(model.scene_profile.as_ref().unwrap().picker_cursor, 0);

    model.scene_profile_set_cursor(99);
    assert_eq!(model.scene_profile.as_ref().unwrap().picker_cursor, 1);

    model.scene_profile_confirm_picker();
    model.scene_profile_set_cursor(99);
    assert_eq!(
        model.scene_profile.as_ref().unwrap().scene_cursor,
        1,
        "the scene list has two rows, not two profiles"
    );
}

#[test]
fn a_blank_name_is_refused_and_keeps_the_user_on_the_naming_stage() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    model.scene_profile_nav_up(1);
    model.scene_profile_confirm_picker();

    model.scene_profile_edit_name(|name| name.push(' '));
    assert_eq!(
        model.scene_profile_commit_name(),
        Err(SceneProfileNameError::Unusable)
    );
    assert_eq!(
        model.scene_profile.as_ref().unwrap().stage,
        SceneProfileStage::Naming
    );

    for c in "night".chars() {
        model.scene_profile_edit_name(|name| name.push(c));
    }
    assert_eq!(model.scene_profile_commit_name(), Ok(()));
    let editor = model.scene_profile.as_ref().unwrap();
    assert_eq!(editor.stage, SceneProfileStage::Scenes);
    assert_eq!(editor.name.value, "night", "committing trims the name");
}

/// Naming a new profile after one that already exists would have the
/// daemon replace that profile — an upsert is what `save_scene_profile`
/// is — so the name is refused while the user is still typing it.
#[test]
fn a_name_another_scene_profile_already_uses_is_refused() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    model.scene_profile_nav_up(1);
    model.scene_profile_confirm_picker();

    for c in "STREAMING".chars() {
        model.scene_profile_edit_name(|name| name.push(c));
    }
    assert_eq!(
        model.scene_profile_commit_name(),
        Err(SceneProfileNameError::Taken),
        "matching is case-insensitive, the way the daemon matches"
    );
    assert_eq!(
        model.scene_profile.as_ref().unwrap().stage,
        SceneProfileStage::Naming,
        "and the user stays where they can fix it"
    );
}

/// Re-confirming a profile's own name is not a collision with itself.
#[test]
fn a_profile_may_be_saved_under_the_name_it_already_has() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    model.scene_profile_nav_down(1);
    model.scene_profile_confirm_picker();

    model.scene_profile_begin_naming();
    assert_eq!(model.scene_profile_commit_name(), Ok(()));
    assert_eq!(
        model.scene_profile.as_ref().unwrap().name.value,
        "streaming"
    );
}

/// The editor's cursors are moved by its own transitions, but the lists it
/// shows come from the snapshot — which the daemon keeps pushing while the
/// modal is open. A snapshot that drops a scene must not leave the cursor
/// past the end, where no row is highlighted and `t` does nothing.
#[test]
fn a_shorter_snapshot_reclamps_the_open_editors_cursor() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    model.scene_profile_nav_down(1);
    model.scene_profile_confirm_picker();
    model.scene_profile_nav_down(1);
    assert_eq!(model.scene_profile.as_ref().unwrap().scene_cursor, 1);

    model.update_snapshot(|snapshot| {
        snapshot.scenes.truncate(1);
    });

    assert_eq!(model.scene_profile.as_ref().unwrap().scene_cursor, 0);
    let rows = model.scene_profile_rows();
    assert_eq!(rows.len(), 1);
    assert!(
        rows.iter().any(|row| row.selected),
        "a row is still highlighted"
    );

    // And the toggle acts on that row rather than doing nothing. The
    // editor was opened on "streaming", which hides "Main", so the toggle
    // reveals it.
    assert!(model.scene_profile.as_ref().unwrap().hides("Main"));
    model.scene_profile_toggle_hidden();
    assert!(!model.scene_profile.as_ref().unwrap().hides("Main"));
}

/// The same gap on the picker: a profile deleted from elsewhere while the
/// picker is open must not leave the cursor pointing past the last row,
/// where activate and delete would both be inert.
#[test]
fn a_snapshot_that_drops_a_profile_reclamps_the_picker_cursor() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    model.scene_profile_nav_down(1);
    assert!(model.selected_scene_profile().is_some());

    model.update_snapshot(|snapshot| {
        snapshot.scene_profiles.clear();
    });

    assert_eq!(model.scene_profile.as_ref().unwrap().picker_cursor, 0);
    assert!(
        model.scene_profile_rows().iter().any(|row| row.selected),
        "the 'new scene profile' row is highlighted instead of nothing"
    );
}

#[test]
fn abandoning_a_rename_puts_the_previous_name_back() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    model.scene_profile_nav_down(1);
    model.scene_profile_confirm_picker();

    model.scene_profile_begin_naming();
    model.scene_profile_edit_name(TextField::clear);
    model.scene_profile_edit_name(|name| name.push('x'));
    model.scene_profile_cancel_name();

    let editor = model.scene_profile.as_ref().unwrap();
    assert_eq!(editor.stage, SceneProfileStage::Scenes);
    assert_eq!(editor.name.value, "streaming");
}

#[test]
fn esc_on_the_scene_list_returns_to_the_picker_without_closing() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    model.scene_profile_nav_down(1);
    model.scene_profile_confirm_picker();

    model.scene_profile_back();
    assert_eq!(
        model.scene_profile.as_ref().unwrap().stage,
        SceneProfileStage::Picker
    );
    model.close_scene_profiles();
    assert!(model.scene_profile.is_none());
    assert!(model.scene_profile_rows().is_empty());
}

/// The editor's transitions are all no-ops while it is closed, so a stray
/// action cannot bring half of it back.
#[test]
fn editor_transitions_do_nothing_while_the_editor_is_closed() {
    let mut model = scene_profile_model();
    model.scene_profile_nav_down(1);
    model.scene_profile_confirm_picker();
    model.scene_profile_toggle_hidden();
    model.scene_profile_begin_naming();
    assert_eq!(model.scene_profile_commit_name(), Ok(()));
    assert!(model.scene_profile.is_none());
}

#[test]
fn scene_profile_name_errors_name_their_locale_keys() {
    assert_eq!(
        SceneProfileNameError::Unusable.message_key(),
        "tui.panels.scene_profiles.name_blank"
    );
    assert_eq!(
        SceneProfileNameError::Taken.message_key(),
        "tui.panels.scene_profiles.name_taken"
    );
}

#[test]
fn scene_profile_names_keep_the_snapshot_order() {
    let mut model = TuiModel::default();
    model.set_snapshot(ObsSnapshot {
        scene_profiles: vec![
            SceneProfileState {
                name: "zeta".to_string(),
                hidden: vec![],
            },
            SceneProfileState {
                name: "alpha".to_string(),
                hidden: vec![],
            },
        ],
        ..Default::default()
    });

    assert_eq!(model.scene_profile_names(), ["zeta", "alpha"]);
}

#[test]
fn editor_reports_no_stale_entry_for_a_duplicate_spelling() {
    let mut model = model_with_scenes(vec![make_scene("Main", false)]);
    model.open_scene_profiles();
    let editor = model.scene_profile.as_mut().unwrap();
    editor.hidden = names(&["Main", "main"]).into_iter().collect();

    let catalog = model.scene_catalog();
    assert!(
        model
            .scene_profile
            .as_ref()
            .unwrap()
            .stale_hidden(&catalog)
            .is_empty()
    );
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

#[test]
fn picker_counts_duplicate_spellings_twice_currently() {
    let model = model_with_scenes(vec![make_scene("Main", false), make_scene("Live", false)]);
    assert_eq!(
        model
            .scene_catalog()
            .scenes_matching(&names(&["Main", "main"])),
        2
    );
}

#[test]
fn picker_matches_a_case_variant_spelling() {
    let model = model_with_scenes(vec![make_scene("Main", false), make_scene("Live", false)]);
    assert_eq!(model.scene_catalog().scenes_matching(&names(&["MAIN"])), 1);
}

#[test]
fn picker_falls_back_to_the_list_length_without_a_scene_list() {
    let model = TuiModel::default();
    assert_eq!(
        model
            .scene_catalog()
            .scenes_matching(&names(&["Main", "main"])),
        2
    );
}

/// `back` belongs to the scene stage. On the naming stage it used to skip
/// the stage change but still move "the current cursor" to the picker row,
/// which on that stage is the scene cursor (L01-20).
#[test]
fn back_on_the_naming_stage_leaves_the_scene_cursor_alone() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    model.scene_profile_confirm_picker();
    model.scene_profile_begin_naming();
    let editor = model.scene_profile.as_ref().unwrap();
    assert_eq!(editor.stage, SceneProfileStage::Naming);
    let (scene_cursor, picker_cursor) = (editor.scene_cursor, editor.picker_cursor);
    assert_ne!(
        scene_cursor, picker_cursor,
        "the two cursors must differ to tell"
    );

    model.scene_profile_back();

    let editor = model.scene_profile.as_ref().unwrap();
    assert_eq!(editor.stage, SceneProfileStage::Naming);
    assert_eq!(editor.scene_cursor, scene_cursor);
}

/// Committing a name off the naming stage is a no-op, not a "name blank"
/// error: nothing was typed, so there is no name to complain about (L01-20).
#[test]
fn committing_a_name_off_the_naming_stage_is_not_a_name_error() {
    let mut model = scene_profile_model();
    model.open_scene_profiles();
    assert_eq!(model.scene_profile_commit_name(), Ok(()));
}
