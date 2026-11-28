//! The header line.

use ratatui::layout::Rect;

use obsctl_rs::tui::widgets;

use crate::support::render::render_to_string;
use crate::support::tui_models::{model_connected, model_daemon_disconnected};

#[test]
fn header_renders_connected_state() {
    let model = model_connected();
    let out = render_to_string(80, 5, |f| {
        widgets::header::render(f, Rect::new(0, 0, 80, 5), &model);
    });
    assert!(out.contains("obsctl"), "should contain app name");
    assert!(out.contains("connected"), "should show connected state");
    assert!(out.contains("OBS:"), "should show OBS status");
}

#[test]
fn header_renders_current_profile() {
    let model = model_connected();
    let out = render_to_string(110, 5, |f| {
        widgets::header::render(f, Rect::new(0, 0, 110, 5), &model);
    });
    assert!(out.contains("profile: Default"), "should show profile name");
}

#[test]
fn header_renders_daemon_disconnected() {
    let model = model_daemon_disconnected();
    let out = render_to_string(80, 5, |f| {
        widgets::header::render(f, Rect::new(0, 0, 80, 5), &model);
    });
    assert!(out.contains("disconnected"), "should show disconnected");
}
