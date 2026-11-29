//! The scenes panel: markers, selection tint, profile badge.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;

use obsctl_rs::snapshot::SceneState;
use obsctl_rs::tui::model::TuiModel;
use obsctl_rs::tui::widgets;

use crate::scene_profile::model_with_scene_profiles;
use crate::support::render::{buf_string, render_to_string, row_foregrounds, term};
use crate::support::tui_models::{model_connected, model_daemon_disconnected};

/// The Scenes panel hint is arrows and a middot rather than emoji, so it is
/// an `advanced_ui` question: switching icons off on a Unicode terminal must
/// not fall the hint back to its ASCII spelling.
#[test]
fn scenes_hint_follows_unicode_support_rather_than_the_icon_switch() {
    let mut model = model_connected();
    model.appearance.advanced_ui = true;
    model.appearance.show_icons = false;
    let out = render_to_string(60, 10, |f| {
        let _ = widgets::scenes::render(f, Rect::new(0, 0, 60, 10), &model);
    });
    assert!(
        out.contains("↵ switch"),
        "the hint stays Unicode when only icons are off; got: {out}"
    );
    assert!(
        !out.contains("Enter switch"),
        "the ASCII hint belongs to advanced_ui, not show_icons; got: {out}"
    );
}

#[test]
fn scenes_renders_active_scene_marker() {
    let model = model_connected();
    let out = render_to_string(60, 10, |f| {
        let _ = widgets::scenes::render(f, Rect::new(0, 0, 60, 10), &model);
    });
    assert!(out.contains("Scenes"), "should show Scenes title");
    assert!(out.contains("Main"), "should show scene name");
    assert!(out.contains("▶"), "should show active marker");
}

#[test]
fn selected_scene_is_tinted_rather_than_painted_over() {
    use obsctl_rs::tui::model::FocusPanel;

    let mut model = model_connected();
    model.focus = FocusPanel::Scenes;
    model.set_panel_cursor(FocusPanel::Scenes, 0);
    let theme = model.appearance.theme;

    let mut t = term(60, 10);
    t.draw(|f| {
        let _ = widgets::scenes::render(f, Rect::new(0, 0, 60, 10), &model);
    })
    .unwrap();

    // Row 1 is the first list entry (row 0 is the panel border).
    let buf = t.backend().buffer().clone();
    let selected_bg = buf.cell((2, 1)).unwrap().style().bg;
    let expected = theme.selection_style(true).bg;

    assert_eq!(
        selected_bg, expected,
        "selected row should carry the blended tint"
    );
    assert_ne!(
        selected_bg,
        Some(theme.highlight_bg),
        "selected row must not be the solid highlight bar"
    );

    // The whole point of tinting: the row keeps its own span colors instead
    // of every cell being repainted to one foreground.
    let foregrounds: std::collections::HashSet<_> = row_foregrounds(&t, 1)
        .into_iter()
        .flatten()
        .filter(|c| *c != theme.border)
        .collect();
    assert!(
        foregrounds.len() > 1,
        "selected row was flattened to a single foreground: {foregrounds:?}"
    );
    assert!(
        foregrounds.contains(&theme.success),
        "the active-scene marker should keep its color under the selection; got {foregrounds:?}"
    );
}

#[test]
fn unfocused_scene_selection_is_fainter_than_focused() {
    use obsctl_rs::tui::model::FocusPanel;

    let mut model = model_connected();
    model.set_panel_cursor(FocusPanel::Scenes, 0);

    let render_bg = |model: &TuiModel| {
        let mut t = term(60, 10);
        t.draw(|f| {
            let _ = widgets::scenes::render(f, Rect::new(0, 0, 60, 10), model);
        })
        .unwrap();
        t.backend()
            .buffer()
            .clone()
            .cell((2, 1))
            .unwrap()
            .style()
            .bg
    };

    model.focus = FocusPanel::Scenes;
    let focused = render_bg(&model);
    model.focus = FocusPanel::Audio;
    let unfocused = render_bg(&model);

    assert_ne!(
        focused, unfocused,
        "losing focus should soften the selection"
    );
    assert_eq!(focused, model.appearance.theme.selection_style(true).bg);
}

#[test]
fn scenes_renders_empty_list_without_panic() {
    let mut model = model_connected();
    model.update_snapshot(|snap| {
        snap.scenes.clear();
    });
    let out = render_to_string(60, 10, |f| {
        let _ = widgets::scenes::render(f, Rect::new(0, 0, 60, 10), &model);
    });
    assert!(out.contains("Scenes"), "should still render block title");
}

#[test]
fn scenes_renders_long_name_without_panic() {
    let mut model = model_connected();
    model.update_snapshot(|snap| {
        snap.scenes = vec![SceneState {
            name: "A".repeat(200),
            active: true,
            ..Default::default()
        }];
    });
    let mut t = term(40, 8);
    // This must not panic on narrow terminals.
    t.draw(|f| {
        let _ = widgets::scenes::render(f, Rect::new(0, 0, 40, 8), &model);
    })
    .unwrap();
}

/// Draw only the Scenes panel, wide enough that nothing in the title has to
/// be truncated.
pub(crate) fn draw_scenes(model: &TuiModel, width: u16) -> Terminal<TestBackend> {
    let mut t = term(width, 10);
    t.draw(|f| {
        let _ = widgets::scenes::render(f, Rect::new(0, 0, width, 10), model);
    })
    .unwrap();
    t
}

/// A scene profile that is working and an OBS that has lost half its scenes
/// both show up as a short list. The panel title is the only place on the
/// dashboard that can tell the two apart, so it names the profile and says how
/// many scenes that profile is holding back.
#[test]
fn scenes_panel_names_the_active_profile_and_what_it_hides() {
    let model = model_with_scene_profiles();
    assert_eq!(model.scenes().len(), 2, "one of the three is hidden");

    let out = buf_string(&draw_scenes(&model, 100));
    assert!(
        out.contains("streaming"),
        "the title names the profile doing the filtering; got:\n{out}"
    );
    assert!(
        out.contains("1 hidden"),
        "and says how many scenes it is holding back; got:\n{out}"
    );
    assert!(
        out.contains("P profile"),
        "the hint names the key that switches profiles; got:\n{out}"
    );
}

/// The badge is only worth its width when something is missing from the list.
/// With no profile on and nothing hidden, the panel is what it always was.
#[test]
fn scenes_panel_carries_no_badge_when_nothing_is_filtered() {
    let model = model_connected();
    assert_eq!(model.scenes().len(), model.all_scenes().len());

    let out = buf_string(&draw_scenes(&model, 100));
    assert!(
        !out.contains("hidden"),
        "an unfiltered list gets no badge; got:\n{out}"
    );
    assert!(
        out.contains("Scenes"),
        "and still draws its title; got:\n{out}"
    );
}

/// A scene hidden by its own `hidden:` flag rather than by a profile still
/// shortens the list, and an unexplained gap between what OBS has and what the
/// panel lists is the thing to avoid — so it gets a count even with no profile
/// to name.
#[test]
fn scenes_panel_counts_scenes_hidden_without_a_profile() {
    let mut model = model_with_scene_profiles();
    model.update_snapshot(|snapshot| snapshot.active_scene_profile = None);

    let out = buf_string(&draw_scenes(&model, 100));
    assert!(
        out.contains("1 hidden"),
        "the count survives without a profile to name; got:\n{out}"
    );
    assert!(
        !out.contains("streaming"),
        "but no profile is named, because none is on; got:\n{out}"
    );
}

/// A profile that is switched on but hiding nothing right now is the state a
/// user most needs explained — every entry it lists names a scene OBS has
/// since renamed, say — and it used to render exactly like no profile at all,
/// because the badge was decided by the count alone.
#[test]
fn scenes_panel_names_an_active_profile_that_is_hiding_nothing() {
    let mut model = model_with_scene_profiles();
    // "recording" is defined with an empty hidden list, so switching to it
    // leaves every scene on the list.
    model.update_snapshot(|snapshot| {
        snapshot.active_scene_profile = Some("recording".into());
        for scene in &mut snapshot.scenes {
            scene.hidden = false;
        }
    });
    assert_eq!(
        model.scenes().len(),
        model.all_scenes().len(),
        "nothing is being held back"
    );

    let out = buf_string(&draw_scenes(&model, 100));
    assert!(
        out.contains("recording"),
        "the badge still names the profile in effect; got:\n{out}"
    );
    assert!(
        out.contains("nothing hidden"),
        "and says it is hiding nothing, rather than vanishing; got:\n{out}"
    );
}

/// The state that reads as a broken dashboard: every scene filtered out, and
/// an empty pane that says nothing about why. It names the profile responsible
/// and the key that moves off it.
#[test]
fn scenes_panel_explains_a_profile_that_hides_everything() {
    let mut model = model_with_scene_profiles();
    model.update_snapshot(|snapshot| {
        for scene in &mut snapshot.scenes {
            scene.hidden = true;
        }
    });
    assert!(model.scenes().is_empty(), "nothing is left to list");

    let out = buf_string(&draw_scenes(&model, 120));
    assert!(
        out.contains("hides every scene"),
        "the empty pane says a profile is responsible; got:\n{out}"
    );
    assert!(out.contains("streaming"), "and which one; got:\n{out}");
    assert!(
        out.contains("press P"),
        "and the key that moves off it; got:\n{out}"
    );

    // The same state on a pane too narrow to hold the sentence must wrap
    // rather than panic.
    let _ = draw_scenes(&model, 24);
}

/// Neither the badge nor the empty-pane note may reach for a character an
/// ASCII-only terminal cannot draw.
#[test]
fn simplified_scenes_panel_stays_ascii() {
    let mut model = model_with_scene_profiles();
    model.appearance.advanced_ui = false;
    model.appearance.show_icons = false;

    let badged = buf_string(&draw_scenes(&model, 100));
    assert!(
        badged.is_ascii(),
        "simplified scenes panel emitted non-ASCII characters:\n{badged}"
    );
    assert!(
        badged.contains("streaming") && badged.contains("1 hidden"),
        "the badge survives the fallback; got:\n{badged}"
    );

    model.update_snapshot(|snapshot| {
        for scene in &mut snapshot.scenes {
            scene.hidden = true;
        }
    });
    let empty = buf_string(&draw_scenes(&model, 120));
    assert!(
        empty.is_ascii(),
        "simplified empty pane emitted non-ASCII characters:\n{empty}"
    );
    assert!(
        empty.contains("hides every scene"),
        "and still explains itself; got:\n{empty}"
    );
}

/// Before the daemon answers there is no snapshot at all: no scenes, nothing
/// hidden, and therefore nothing to badge or explain.
#[test]
fn scenes_panel_without_a_snapshot_has_no_badge() {
    let model = model_daemon_disconnected();
    let out = buf_string(&draw_scenes(&model, 100));
    assert!(out.contains("Scenes"), "the panel still draws; got:\n{out}");
    assert!(
        !out.contains("hidden"),
        "an empty OBS is not a filtered one; got:\n{out}"
    );
}

#[test]
fn scenes_renders_alias_and_shortcut() {
    let model = model_connected();
    let out = render_to_string(80, 10, |f| {
        let _ = widgets::scenes::render(f, Rect::new(0, 0, 80, 10), &model);
    });
    assert!(out.contains("(m)"), "should render alias; got:\n{out}");
    assert!(out.contains("[1]"), "should render shortcut; got:\n{out}");
}

/// In ASCII mode every border is `+-|`, so the focused panel needs a
/// border of its own: colour alone does not show focus on a monochrome
/// terminal.
#[test]
fn ascii_mode_marks_the_focused_panel_by_its_border_not_only_its_colour() {
    use obsctl_rs::tui::model::FocusPanel;
    let render = |focus: FocusPanel| {
        let mut model = model_connected();
        model.appearance.advanced_ui = false;
        model.appearance.show_icons = false;
        model.focus = focus;
        render_to_string(40, 8, |f| {
            let _ = widgets::scenes::render(f, Rect::new(0, 0, 40, 8), &model);
        })
    };
    let focused = render(FocusPanel::Scenes);
    let unfocused = render(FocusPanel::Audio);
    assert_ne!(
        focused.chars().next(),
        unfocused.chars().next(),
        "focused:\n{focused}\nunfocused:\n{unfocused}"
    );
    assert!(focused.is_ascii() && unfocused.is_ascii());
}
