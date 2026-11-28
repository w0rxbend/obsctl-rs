//! The logs pane and its scrollback.

use ratatui::layout::Rect;
use time::OffsetDateTime;

use obsctl_rs::ipc::protocol::LogLevel;
use obsctl_rs::tui::model::TuiLogEntry;
use obsctl_rs::tui::widgets;

use crate::support::render::{buf_string, term};
use crate::support::tui_models::model_connected;

#[test]
fn logs_renders_recent_entries() {
    let model = model_connected();
    let mut t = term(60, 8);
    t.draw(|f| {
        widgets::logs::render(f, Rect::new(0, 0, 60, 8), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.contains("Logs"), "should show Logs title");
    assert!(out.contains("INFO"), "should show level label");
    assert!(out.contains("server started"), "should show log message");
}

#[test]
fn logs_renders_empty_without_panic() {
    let mut model = model_connected();
    model.logs.clear();
    let mut t = term(60, 8);
    t.draw(|f| {
        widgets::logs::render(f, Rect::new(0, 0, 60, 8), &model);
    })
    .unwrap();
}

#[test]
fn logs_scrolled_back_shows_older_entries_and_says_it_is_not_following() {
    let mut model = model_connected();
    model.logs.clear();
    for i in 0..20 {
        model.push_log(TuiLogEntry {
            level: LogLevel::Info,
            message: format!("entry-{i:02}"),
            target: None,
            timestamp: OffsetDateTime::UNIX_EPOCH,
        });
    }

    // Following the tail: newest visible, oldest scrolled off.
    let mut tail = term(60, 8);
    tail.draw(|f| {
        widgets::logs::render(f, Rect::new(0, 0, 60, 8), &model);
    })
    .unwrap();
    let tail_out = buf_string(&tail);
    assert!(tail_out.contains("entry-19"), "tail shows the newest entry");
    assert!(!tail_out.contains("entry-00"));

    // Scrolled back by six lines: the oldest entries come into view and the
    // pane stops advertising itself as a live feed.
    model.scroll_logs_up(6, 6);
    let mut scrolled = term(60, 8);
    scrolled
        .draw(|f| {
            widgets::logs::render(f, Rect::new(0, 0, 60, 8), &model);
        })
        .unwrap();
    let out = buf_string(&scrolled);
    assert!(out.contains("entry-08"), "scrolled window shows history");
    assert!(!out.contains("entry-19"), "newest entry is scrolled past");
    assert!(!out.contains("live daemon feed"));
}

#[test]
fn logs_handles_small_terminal_height() {
    let model = model_connected();
    let mut t = term(60, 3);
    // Must not panic on very small area.
    t.draw(|f| {
        widgets::logs::render(f, Rect::new(0, 0, 60, 3), &model);
    })
    .unwrap();
}
