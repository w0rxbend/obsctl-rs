//! The scene-profile editor with a profile that names scenes OBS no longer has.

use obsctl_rs::tui::model::TuiModel;

use crate::scene_profile::{draw_scene_profile, model_with_scene_profiles};
use crate::support::render::buf_string;

/// A model whose third scene profile still names a scene OBS no longer has —
/// what a rename in OBS leaves behind in the config. `Old Intro` is in the
/// profile's `hidden` list and in no snapshot scene, so nothing disappears on
/// its account.
fn model_with_a_stale_scene_profile() -> TuiModel {
    use obsctl_rs::obs::state::SceneProfileState;

    let mut model = model_with_scene_profiles();
    model.update_snapshot(|snapshot| {
        snapshot.scene_profiles.push(SceneProfileState {
            name: "archive".into(),
            hidden: vec!["Utility BG".into(), "Old Intro".into()],
        });
    });
    model
}

/// Move the picker cursor onto the row for `profile`.
fn select_scene_profile_row(model: &mut TuiModel, profile: &str) {
    let row = model
        .scene_profiles()
        .iter()
        .position(|p| p.name == profile)
        .expect("profile in the snapshot");
    // Row 0 of the picker is "new scene profile", so profile n sits at n + 1.
    model.scene_profile_set_cursor(row + 1);
}

/// The count beside a profile has to be checkable against the dashboard. A
/// profile listing two names of which only one is a scene hides one scene, and
/// saying "2 hidden" would promise a row that is never going to disappear.
#[test]
fn a_profile_naming_a_scene_that_is_gone_says_how_many_of_its_entries_land() {
    let mut model = model_with_a_stale_scene_profile();
    model.open_scene_profiles();

    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.contains("1 of 2 hidden"),
        "the partial count names both numbers; got:\n{out}"
    );
    assert!(
        out.contains("archive"),
        "beside the profile it belongs to; got:\n{out}"
    );
    // The profile whose every entry lands keeps the plain count, so the longer
    // wording is a signal rather than the norm.
    assert!(
        out.contains("1 hidden"),
        "a profile with nothing stale still reads plainly; got:\n{out}"
    );
}

/// The leftover entry itself needs a row, or it can neither be seen nor
/// deleted: the toggle stage draws its rows from the scenes OBS has, and a
/// name that matches none of them had nowhere to appear — while still being
/// written back to the config on every save.
#[test]
fn a_scene_profile_entry_that_names_no_scene_is_listed_as_one_to_drop() {
    let mut model = model_with_a_stale_scene_profile();
    model.open_scene_profiles();
    select_scene_profile_row(&mut model, "archive");
    model.scene_profile_confirm_picker();

    let out = buf_string(&draw_scene_profile(&model));
    assert!(
        out.contains("Old Intro"),
        "the leftover entry gets a row of its own; got:\n{out}"
    );
    assert!(
        out.contains("not a scene OBS has"),
        "and says why it is not a scene to hide or show; got:\n{out}"
    );
    assert!(
        out.contains("press t to drop it"),
        "and which key removes it; got:\n{out}"
    );
    assert!(
        out.contains("Utility BG"),
        "the entries that do name a scene are still ordinary rows; got:\n{out}"
    );

    // The row it points at is the one that goes away, and taking the last
    // leftover entry out takes its row with it.
    let last = model.scene_profile_rows().len() - 1;
    model.scene_profile_set_cursor(last);
    model.scene_profile_toggle_hidden();
    let after = buf_string(&draw_scene_profile(&model));
    assert!(
        !after.contains("Old Intro"),
        "dropping the entry removes its row; got:\n{after}"
    );
}

/// Neither the partial count nor the leftover-entry row may reach for a glyph
/// an ASCII-only terminal cannot draw.
#[test]
fn the_stale_entry_row_and_partial_count_stay_ascii_in_simplified_mode() {
    let mut model = model_with_a_stale_scene_profile();
    model.appearance.advanced_ui = false;
    model.appearance.show_icons = false;
    model.open_scene_profiles();

    let picker = buf_string(&draw_scene_profile(&model));
    assert!(
        picker.is_ascii(),
        "simplified picker emitted non-ASCII characters:\n{picker}"
    );
    assert!(
        picker.contains("1 of 2 hidden"),
        "the partial count survives the fallback; got:\n{picker}"
    );

    select_scene_profile_row(&mut model, "archive");
    model.scene_profile_confirm_picker();
    let scenes = buf_string(&draw_scene_profile(&model));
    assert!(
        scenes.is_ascii(),
        "simplified toggle stage emitted non-ASCII characters:\n{scenes}"
    );
    assert!(
        scenes.contains("Old Intro") && scenes.contains("not a scene OBS has"),
        "and the leftover entry still explains itself; got:\n{scenes}"
    );
}
