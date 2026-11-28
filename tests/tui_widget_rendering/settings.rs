//! The theme picker.

use ratatui::layout::Rect;

use obsctl_rs::tui::widgets;

use crate::support::render::{buf_string, term};
use crate::support::tui_models::model_connected;

#[test]
fn settings_renders_theme_list_and_preview() {
    let model = model_connected();
    let mut t = term(100, 20);
    t.draw(|f| {
        let _ = widgets::settings::render(f, Rect::new(0, 0, 100, 20), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.contains("Settings"), "should show settings title");
    assert!(out.contains("Themes"), "should show theme list title");
    assert!(out.contains("Claude"), "should list the claude preset");
    assert!(out.contains("Preview"), "should show a live preview panel");
}

#[test]
fn settings_scrolls_to_the_last_theme() {
    let mut model = model_connected();
    let last = obsctl_rs::tui::theme::ALL.len() - 1;
    model.settings_cursor = last;
    model.theme = obsctl_rs::tui::theme::ALL[last];

    let mut t = term(100, 20);
    t.draw(|f| {
        let _ = widgets::settings::render(f, Rect::new(0, 0, 100, 20), &model);
    })
    .unwrap();

    let out = buf_string(&t);
    assert!(out.contains("Mono (TTY-safe)"));
    assert!(out.contains("Preview: Mono (TTY-safe)"));
}

#[test]
fn settings_survives_minimum_terminal_size() {
    let model = model_connected();
    let mut t = term(20, 6);
    t.draw(|f| {
        let _ = widgets::settings::render(f, Rect::new(0, 0, 20, 6), &model);
    })
    .unwrap();
}
