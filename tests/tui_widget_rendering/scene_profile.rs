//! The scene-profile editor modal.

use std::collections::HashSet;

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use obsctl_rs::obs::state::SceneState;
use obsctl_rs::tui::model::TuiModel;
use obsctl_rs::tui::widgets;

use crate::scenes::draw_scenes;
use crate::support::render::{buf_string, row_containing, row_foregrounds, term};
use crate::support::tui_models::{model_connected, model_daemon_disconnected};

/// A connected model whose daemon knows two scene profiles. The active one
/// hides `Utility BG`, which is therefore missing from the dashboard's scene
/// list — the thing the editor has to show anyway.
pub(crate) fn model_with_scene_profiles() -> TuiModel {
    use obsctl_rs::obs::state::SceneProfileState;

    let mut model = model_connected();
    model.update_snapshot(|snapshot| {
        snapshot.scenes.push(SceneState {
            name: "Utility BG".into(),
            hidden: true,
            ..SceneState::default()
        });
        snapshot.scene_profiles = vec![
            SceneProfileState {
                name: "streaming".into(),
                hidden: vec!["Utility BG".into()],
            },
            SceneProfileState {
                name: "recording".into(),
                hidden: Vec::new(),
            },
        ];
        snapshot.active_scene_profile = Some("streaming".into());
    });
    model
}

pub(crate) fn draw_scene_profile(model: &TuiModel) -> Terminal<TestBackend> {
    let mut t = term(80, 24);
    t.draw(|f| {
        let _ = widgets::scene_profile::render(f, f.area(), model);
    })
    .unwrap();
    t
}

/// The editor opened on the toggle stage for the profile named `profile`.
pub(crate) fn editing_scene_profile(profile: &str) -> TuiModel {
    let mut model = model_with_scene_profiles();
    model.open_scene_profiles();
    let row = model
        .scene_profiles()
        .iter()
        .position(|p| p.name == profile)
        .expect("profile in the snapshot");
    // Row 0 of the picker is "new scene profile", so profile n sits at n + 1.
    model.scene_profile_set_cursor(row + 1);
    model.scene_profile_confirm_picker();
    model
}

#[test]
fn scene_profile_editor_draws_nothing_while_it_is_closed() {
    let model = model_with_scene_profiles();
    let t = draw_scene_profile(&model);
    assert!(
        buf_string(&t).trim().is_empty(),
        "a closed editor must leave the dashboard alone"
    );
}

#[test]
fn scene_profile_picker_lists_the_profiles_and_marks_the_active_one() {
    let mut model = model_with_scene_profiles();
    model.open_scene_profiles();

    let out = buf_string(&draw_scene_profile(&model));
    assert!(out.contains("Scene Profiles"), "title; got:\n{out}");
    assert!(
        out.contains("new scene profile"),
        "the first row makes a new profile; got:\n{out}"
    );
    assert!(out.contains("streaming"), "profile name; got:\n{out}");
    assert!(out.contains("recording"), "profile name; got:\n{out}");
    assert!(
        out.contains("1 hidden"),
        "each profile says how many scenes it hides; got:\n{out}"
    );
    assert!(
        out.contains("★ active"),
        "the switched-on profile is marked; got:\n{out}"
    );
    assert!(
        out.contains("activate"),
        "the footer hint names the keys; got:\n{out}"
    );
}

#[test]
fn scene_profile_picker_says_so_when_no_profile_has_been_made_yet() {
    let mut model = model_connected();
    model.open_scene_profiles();

    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.contains("no scene profiles yet"),
        "an empty picker explains itself; got:\n{out}"
    );
    assert!(
        out.contains("new scene profile"),
        "and still offers the row that makes one; got:\n{out}"
    );
}

#[test]
fn scene_profile_toggle_stage_lists_scenes_the_dashboard_leaves_out() {
    let model = editing_scene_profile("streaming");

    assert!(
        !model.scenes().iter().any(|s| s.name == "Utility BG"),
        "the dashboard's scene list must be the visible subset"
    );

    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.contains("Editing: streaming"),
        "the title names the profile being edited; got:\n{out}"
    );
    assert!(
        out.contains("Utility BG"),
        "a hidden scene is still a scene the profile can reveal; got:\n{out}"
    );
    assert!(out.contains("Main"), "visible scenes are listed too");
    assert!(out.contains("hidden") && out.contains("visible"), "{out}");
    assert!(
        out.contains("hide/show"),
        "the footer hint names the toggle key; got:\n{out}"
    );
}

#[test]
fn a_hidden_scene_row_is_muted_while_a_visible_one_keeps_the_body_color() {
    let model = editing_scene_profile("streaming");
    let theme = model.appearance.theme;
    let t = draw_scene_profile(&model);

    let hidden: HashSet<_> = row_foregrounds(&t, row_containing(&t, "Utility BG"))
        .into_iter()
        .flatten()
        .collect();
    assert!(
        hidden.contains(&theme.muted),
        "a hidden scene is drawn muted; got {hidden:?}"
    );
    assert!(
        !hidden.contains(&theme.fg),
        "and nothing on that row is painted in the body color; got {hidden:?}"
    );

    let visible: HashSet<_> = row_foregrounds(&t, row_containing(&t, "Cam"))
        .into_iter()
        .flatten()
        .collect();
    assert!(
        visible.contains(&theme.fg),
        "a scene the profile shows keeps the body color; got {visible:?}"
    );
}

#[test]
fn scene_profile_naming_stage_shows_the_typed_name_over_the_scene_list() {
    let mut model = model_with_scene_profiles();
    model.open_scene_profiles();
    // Row 0 starts a profile that does not exist yet, which asks for a name
    // first. The picker opens on the active profile, so aim at row 0 first.
    model.scene_profile_set_cursor(0);
    model.scene_profile_confirm_picker();
    for c in "night shift".chars() {
        model.scene_profile_edit_name(|name| name.push(c));
    }

    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.contains("New Scene Profile"),
        "the title says this one is new; got:\n{out}"
    );
    assert!(
        out.contains("name: night shift"),
        "the field shows what was typed, spaces included; got:\n{out}"
    );
    assert!(out.contains('█'), "the field carries a cursor; got:\n{out}");
    assert!(
        out.contains("Main"),
        "the scene list stays underneath; got:\n{out}"
    );
    assert!(
        out.contains("accept"),
        "the footer hint changes with the stage; got:\n{out}"
    );
}

/// `d` sits next to `a` and the delete has no undo — the daemon rewrites the
/// config file and keeps no backup — so the modal asks first, and the question
/// names the profile rather than trusting the user to read the cursor.
#[test]
fn scene_profile_picker_asks_before_deleting_and_names_the_profile() {
    let mut model = model_with_scene_profiles();
    model.open_scene_profiles();
    let armed = model.scene_profile_request_delete();
    assert_eq!(armed.as_deref(), Some("streaming"));

    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.contains("delete"),
        "the footer asks the question; got:\n{out}"
    );
    assert!(
        out.contains("streaming"),
        "and names what is about to go; got:\n{out}"
    );
    assert!(
        out.contains("y delete"),
        "the key that confirms is spelled out; got:\n{out}"
    );
    assert!(
        out.contains("n/esc keep"),
        "and so is the way out; got:\n{out}"
    );
    assert!(
        !out.contains("a activate"),
        "the picker's own keys are off while the question is up; got:\n{out}"
    );

    // Answering "no" puts the ordinary footer back.
    model.scene_profile_cancel_delete();
    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.contains("a activate"),
        "the picker footer returns; got:\n{out}"
    );
    assert!(
        !out.contains("y delete"),
        "and the question is gone; got:\n{out}"
    );
}

/// The confirmation footer is a sentence with a name in it, which is exactly
/// the kind of string an ASCII-only terminal has to be given a plain spelling
/// of.
#[test]
fn the_delete_confirmation_stays_ascii_in_simplified_mode() {
    let mut model = model_with_scene_profiles();
    model.appearance.advanced_ui = false;
    model.appearance.show_icons = false;
    model.open_scene_profiles();
    model.scene_profile_request_delete();

    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.is_ascii(),
        "simplified delete confirmation emitted non-ASCII characters:\n{out}"
    );
    assert!(
        out.contains("streaming") && out.contains("y delete"),
        "the question survives the fallback; got:\n{out}"
    );
}

#[test]
fn scene_profile_editor_is_ascii_in_simplified_mode() {
    let mut model = model_with_scene_profiles();
    model.appearance.advanced_ui = false;
    model.appearance.show_icons = false;
    model.open_scene_profiles();

    let picker = buf_string(&draw_scene_profile(&model));
    assert!(
        picker.is_ascii(),
        "simplified picker emitted non-ASCII characters:\n{picker}"
    );
    assert!(
        picker.contains("+ new scene profile"),
        "the new-profile row falls back to a plain plus; got:\n{picker}"
    );
    assert!(
        picker.contains("* active"),
        "and the active marker to a star; got:\n{picker}"
    );

    model.scene_profile_set_cursor(1);
    model.scene_profile_confirm_picker();
    let scenes = buf_string(&draw_scene_profile(&model));
    assert!(
        scenes.is_ascii(),
        "simplified toggle stage emitted non-ASCII characters:\n{scenes}"
    );
    let utility = scenes
        .lines()
        .find(|line| line.contains("Utility BG"))
        .expect("the hidden scene is listed");
    assert!(
        utility.contains("- Utility BG"),
        "a hidden scene is marked with a dash in ASCII mode; got: {utility}"
    );
    let main = scenes
        .lines()
        .find(|line| line.contains("Main"))
        .expect("the visible scene is listed");
    assert!(
        main.contains("* Main"),
        "a visible scene is marked with a star in ASCII mode; got: {main}"
    );
}

#[test]
fn scene_profile_editor_renders_without_a_snapshot() {
    let mut model = model_daemon_disconnected();
    model.open_scene_profiles();

    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.contains("no scene profiles yet"),
        "a daemon with nothing to say still gets the empty note; got:\n{out}"
    );

    // And the stage that lists scenes has none to list, which must not panic
    // either.
    model.scene_profile_confirm_picker();
    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.contains("name:"),
        "a new profile still asks for a name; got:\n{out}"
    );
}

/// The scene-profile picker's key hint is arrows and middots, not emoji, so
/// like the panel hints it follows `advanced_ui` rather than `show_icons`: a
/// Unicode terminal with icons switched off still gets the arrow spelling.
#[test]
fn scene_profile_hint_follows_unicode_support_rather_than_the_icon_switch() {
    let mut model = model_with_scene_profiles();
    model.appearance.advanced_ui = true;
    model.appearance.show_icons = false;
    model.open_scene_profiles();

    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.contains("↑↓ move"),
        "the picker hint stays Unicode when only icons are off; got:\n{out}"
    );
    assert!(
        !out.contains("jk move"),
        "the ASCII hint belongs to advanced_ui, not show_icons; got:\n{out}"
    );
}

#[test]
fn scene_profile_editor_survives_a_degenerate_area() {
    let mut model = model_with_scene_profiles();
    model.open_scene_profiles();
    let mut t = term(6, 3);
    t.draw(|f| {
        let _ = widgets::scene_profile::render(f, f.area(), &model);
    })
    .unwrap();
}

/// The two numbers a user needs to tell "the profile is working" from "the
/// scene list is broken" are both in the title: the count badge is how many
/// scenes are listed, the profile badge is how many are being held back, and
/// together they add up to what OBS has.
#[test]
fn the_scenes_panel_title_reads_as_shown_out_of_total() {
    let model = model_with_scene_profiles();
    assert_eq!(model.scenes().len(), 2);
    assert_eq!(model.all_scenes().len(), 3);

    let out = buf_string(&draw_scenes(&model, 100));
    assert!(
        out.contains(" 02 "),
        "the count badge is how many rows are listed; got:\n{out}"
    );
    assert!(
        out.contains("1 hidden"),
        "and the profile badge is the rest of the total; got:\n{out}"
    );
}
