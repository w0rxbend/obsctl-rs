//! The command palette: help, prompt, completions, last result.

use ratatui::layout::Rect;

use obsctl_rs::tui::widgets;

use crate::support::render::{buf_string, render_to_string, term};
use crate::support::tui_models::model_connected;

#[test]
fn command_palette_renders_help_text_when_inactive() {
    let model = model_connected();
    let out = render_to_string(80, 5, |f| {
        widgets::command_palette::render(f, Rect::new(0, 0, 80, 5), &model);
    });
    assert!(
        out.contains("Command Palette"),
        "should show palette title; got: {out}"
    );
}

#[test]
fn command_palette_renders_prompt_when_active() {
    let mut model = model_connected();
    model.command_palette.active = true;
    model.command_palette.input = "/scene main".into();
    let out = render_to_string(80, 5, |f| {
        widgets::command_palette::render(f, Rect::new(0, 0, 80, 5), &model);
    });
    assert!(
        out.contains("/scene main"),
        "should show the typed input; got: {out}"
    );
}

#[test]
fn command_palette_renders_completion_chips_in_five_line_area() {
    let mut model = model_connected();
    model.command_palette.active = true;
    model.command_palette.input = "/scene".into();
    model.command_palette.completions = vec!["/scene main".into(), "/scene cam".into()];
    model.command_palette.completion_idx = Some(1);

    let mut t = term(80, 5);
    t.draw(|f| {
        widgets::command_palette::render(f, Rect::new(0, 0, 80, 5), &model);
    })
    .unwrap();

    let out = buf_string(&t);
    assert!(
        out.contains("[/scene main]"),
        "should show bracketed completion candidate; got: {out}"
    );
    assert!(
        out.contains("[/scene cam]"),
        "should show selected bracketed completion candidate; got: {out}"
    );
}

#[test]
fn command_palette_renders_empty_completion_hint_in_five_line_area() {
    let mut model = model_connected();
    model.command_palette.active = true;
    model.command_palette.input = "/unknown".into();
    model.command_palette.completions.clear();
    model.command_palette.completion_idx = None;

    let mut t = term(80, 5);
    t.draw(|f| {
        widgets::command_palette::render(f, Rect::new(0, 0, 80, 5), &model);
    })
    .unwrap();

    let out = buf_string(&t);
    assert!(
        out.contains("no completions"),
        "should show empty completion hint; got: {out}"
    );
}

#[test]
fn command_palette_renders_last_result() {
    let mut model = model_connected();
    model.set_last_result("scene set: Main");
    // Let the typewriter reveal animation finish before asserting the
    // final rendered text.
    for _ in 0..20 {
        model.anim.tick();
    }
    let out = render_to_string(80, 5, |f| {
        widgets::command_palette::render(f, Rect::new(0, 0, 80, 5), &model);
    });
    assert!(
        out.contains("scene set"),
        "should show last result; got: {out}"
    );
}

/// In ASCII mode the result line must be ASCII too, including the
/// typographic arrow and dash that daemon reply lines carry ("volume → 70%").
#[test]
fn command_palette_result_is_ascii_in_ascii_mode() {
    let mut model = model_connected();
    model.appearance.advanced_ui = false;
    model.appearance.show_icons = false;
    model.set_last_result("volume → 70%  —  ok");
    for _ in 0..40 {
        model.anim.tick();
    }
    let out = render_to_string(80, 5, |f| {
        widgets::command_palette::render(f, Rect::new(0, 0, 80, 5), &model);
    });
    assert!(out.contains("volume -> 70%"), "got: {out}");
    assert!(out.is_ascii(), "non-ASCII in ASCII mode: {out}");
}
