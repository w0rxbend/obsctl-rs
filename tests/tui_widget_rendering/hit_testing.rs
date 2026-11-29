//! Mouse clicks resolved against what was drawn.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;

use obsctl_rs::snapshot::SceneState;
use obsctl_rs::tui::action::TuiAction;
use obsctl_rs::tui::model::FocusPanel;
use obsctl_rs::tui::widgets;

use crate::scene_profile::model_with_scene_profiles;
use crate::support::render::buf_string;
use crate::support::tui_models::model_connected;

/// Clicking a row in a scrolled panel must select the item actually drawn
/// there.
///
/// The mouse code used to answer "which item is at the top?" with its own copy
/// of Ratatui's list-scrolling arithmetic, checked only against hand-written
/// expectations — so it validated the copy against itself, and a Ratatui
/// version that scrolled differently would have shifted every click in a
/// scrolled panel by a row with the suite still green. This renders a real
/// `List`, takes the offset Ratatui reports, and checks the mapping end to
/// end against the text on screen.
#[test]
fn clicks_map_to_the_rows_ratatui_actually_drew() {
    use obsctl_rs::tui::hitboxes::{HitView, Hitboxes, ListOffsets};
    use obsctl_rs::tui::mouse::handle_mouse;
    use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

    let area = Rect::new(0, 0, 40, 8);
    let mut model = model_connected();
    model.update_snapshot(|snapshot| {
        snapshot.scenes = (0..40)
            .map(|i| SceneState {
                name: format!("Scene {i:02}"),
                ..Default::default()
            })
            .collect();
    });
    // Selection near the end, so the list must have scrolled.
    model.set_panel_cursor(FocusPanel::Scenes, 39);

    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    let mut offset = 0;
    terminal
        .draw(|f| {
            offset = widgets::scenes::render(f, area, &model);
        })
        .unwrap();

    assert!(offset > 0, "a 40-item list in 8 rows must have scrolled");

    let rendered = buf_string(&terminal);
    let hits = Hitboxes {
        view: HitView::Main,
        scenes: area,
        offsets: ListOffsets {
            scenes: offset,
            ..ListOffsets::default()
        },
        ..Hitboxes::default()
    };

    // Row 1 is the first row inside the border.
    let first_row = 1;
    let action = handle_mouse(
        &model,
        &hits,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 5,
            row: first_row,
            modifiers: KeyModifiers::NONE,
        },
    );

    let Some(TuiAction::SelectIndex(FocusPanel::Scenes, index)) = action else {
        panic!("expected a scene selection, got {action:?}");
    };

    // The name that click selected must be the one printed on that row.
    let drawn = rendered
        .lines()
        .nth(first_row as usize)
        .expect("row inside the border");
    assert!(
        drawn.contains(&format!("Scene {index:02}")),
        "click on row {first_row} selected index {index}, but that row reads: {drawn}"
    );
}

/// The modal is not mouse-inert, but it is modal: nothing that lands on it
/// reaches the dashboard rects still sitting underneath.
#[test]
fn clicking_a_row_in_the_scene_profile_editor_moves_its_cursor() {
    use obsctl_rs::tui::action::{SceneProfileAction, TuiAction};
    use obsctl_rs::tui::hitboxes::{HitView, Hitboxes};
    use obsctl_rs::tui::mouse::handle_mouse;
    use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

    let mut model = model_with_scene_profiles();
    model.open_scene_profiles();
    // The panels keep the rects the frame drew them at; the view says the
    // modal is on top of them, and `scene_profile_list` is where its rows are.
    let hits = Hitboxes {
        view: HitView::SceneProfile,
        scenes: Rect::new(0, 0, 40, 10),
        scene_profile_list: Rect::new(10, 2, 30, 6),
        ..Hitboxes::default()
    };
    let at = |kind, column, row| {
        handle_mouse(
            &model,
            &hits,
            MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            },
        )
    };

    // Row 2 of the list is the third row: "new scene profile", then the two
    // profiles the snapshot defines.
    assert_eq!(
        at(MouseEventKind::Down(MouseButton::Left), 15, 4),
        Some(TuiAction::SceneProfile(SceneProfileAction::Select(2)))
    );
    assert_eq!(
        at(MouseEventKind::ScrollDown, 15, 4),
        Some(TuiAction::SceneProfile(SceneProfileAction::NavDown(3)))
    );
    // Right-click is Esc, which on the picker closes the editor.
    assert_eq!(
        at(MouseEventKind::Down(MouseButton::Right), 15, 4),
        Some(TuiAction::CloseSceneProfiles)
    );

    // Outside the list: the border, the hint line, and the dashboard behind
    // the popup all swallow the event rather than acting on the panel the
    // frame drew there.
    assert_eq!(at(MouseEventKind::Down(MouseButton::Left), 5, 3), None);
    assert_eq!(at(MouseEventKind::ScrollUp, 5, 3), None);
}

/// A click while a name is being typed does not drag the scene cursor out
/// from under the half-typed name.
#[test]
fn clicking_during_the_naming_stage_does_nothing() {
    use obsctl_rs::tui::hitboxes::{HitView, Hitboxes};
    use obsctl_rs::tui::mouse::handle_mouse;
    use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

    let mut model = model_with_scene_profiles();
    model.open_scene_profiles();
    // Row 0 is "new scene profile", which opens straight onto the naming
    // stage because a profile that does not exist yet has no name. The picker
    // opens on the active profile, so aim at row 0 first.
    model.scene_profile_set_cursor(0);
    model.scene_profile_confirm_picker();

    let hits = Hitboxes {
        view: HitView::SceneProfile,
        scene_profile_list: Rect::new(10, 2, 30, 6),
        ..Hitboxes::default()
    };
    let action = handle_mouse(
        &model,
        &hits,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 15,
            row: 3,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert_eq!(action, None);
}
