//! The connection widget and the daemon-unavailable view.

use ratatui::layout::Rect;

use obsctl_rs::tui::widgets;

use crate::support::render::{buf_string, term};
use crate::support::tui_models::{
    model_connected, model_daemon_disconnected, snap_disconnected_with_error,
};

#[test]
fn connection_renders_not_connected_to_daemon() {
    let model = model_daemon_disconnected();
    let mut t = term(60, 6);
    t.draw(|f| {
        widgets::connection::render(f, Rect::new(0, 0, 60, 6), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains("Not connected"),
        "should show not connected message; got: {out}"
    );
}

#[test]
fn connection_renders_obs_disconnected_with_error() {
    let mut model = model_connected();
    model.set_snapshot(snap_disconnected_with_error());
    let mut t = term(60, 6);
    t.draw(|f| {
        widgets::connection::render(f, Rect::new(0, 0, 60, 6), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains("connection refused"),
        "should show last error; got: {out}"
    );
}

#[test]
fn connection_renders_waiting_when_no_snapshot() {
    let mut model = model_connected();
    model.clear_snapshot();
    let mut t = term(60, 6);
    t.draw(|f| {
        widgets::connection::render(f, Rect::new(0, 0, 60, 6), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains("Waiting"),
        "should show waiting message; got: {out}"
    );
}
