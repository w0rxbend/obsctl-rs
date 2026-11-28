//! The status pane: LIVE/REC/IDLE block letters and durations.

use ratatui::layout::Rect;

use obsctl_rs::tui::model::TuiModel;
use obsctl_rs::tui::widgets;

use crate::support::render::{block_top_row, buf_string, term};
use crate::support::tui_models::model_connected;

#[test]
fn status_pane_shows_idle_when_nothing_is_running() {
    let model = model_connected();
    let mut t = term(32, 8);
    t.draw(|f| {
        widgets::status::render(f, Rect::new(0, 0, 32, 8), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains(&block_top_row("IDLE")),
        "idle state should render IDLE in block letters; got: {out}"
    );
    assert!(out.contains("standing by"), "idle hint; got: {out}");
    assert!(
        !out.contains(&block_top_row("LIVE")),
        "nothing is streaming; got: {out}"
    );
}

#[test]
fn status_pane_shows_live_and_rec_side_by_side_with_durations() {
    let mut model = model_connected();
    model.update_snapshot(|snap| {
        snap.streaming = true;
        snap.recording = true;
        snap.stream_duration_ms = Some(65_000);
        snap.record_duration_ms = Some(5_000);
    });
    let mut t = term(32, 8);
    t.draw(|f| {
        widgets::status::render(f, Rect::new(0, 0, 32, 8), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains(&block_top_row("LIVE")),
        "LIVE block letters; got: {out}"
    );
    assert!(
        out.contains(&block_top_row("REC")),
        "REC block letters; got: {out}"
    );
    assert!(out.contains("01:05"), "stream duration; got: {out}");
    assert!(out.contains("00:05"), "record duration; got: {out}");
    assert!(
        !out.contains(&block_top_row("IDLE")),
        "not idle while on air; got: {out}"
    );
}

#[test]
fn status_pane_shows_rec_alone_while_only_recording() {
    let mut model = model_connected();
    model.update_snapshot(|snap| {
        snap.recording = true;
        snap.record_duration_ms = Some(3_600_000);
    });
    let mut t = term(32, 8);
    t.draw(|f| {
        widgets::status::render(f, Rect::new(0, 0, 32, 8), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.contains(&block_top_row("REC")), "REC art; got: {out}");
    assert!(
        !out.contains(&block_top_row("LIVE")),
        "not streaming; got: {out}"
    );
    assert!(out.contains("01:00:00"), "hour-long record; got: {out}");
}

#[test]
fn status_pane_spinner_distinguishes_live_from_idle_at_the_same_tick() {
    use obsctl_rs::tui::spinner::{self, BroadcastState};

    let idle = spinner::frame(BroadcastState::Idle, true, 7);
    let live = spinner::frame(BroadcastState::Live, true, 7);
    let rec = spinner::frame(BroadcastState::Rec, true, 7);

    let mut model = model_connected();
    let mut t = term(32, 8);
    t.draw(|f| widgets::status::render(f, Rect::new(0, 0, 32, 8), &model))
        .unwrap();
    let idle_out = buf_string(&t);

    model.update_snapshot(|snap| {
        snap.streaming = true;
    });
    let mut t = term(32, 8);
    t.draw(|f| widgets::status::render(f, Rect::new(0, 0, 32, 8), &model))
        .unwrap();
    let live_out = buf_string(&t);

    assert_ne!(
        idle, live,
        "idle and live must not share a spinner frame at tick 7"
    );
    assert_ne!(live, rec);
    assert_ne!(idle_out, live_out, "the pane should look different on air");
}

#[test]
fn status_pane_degrades_to_a_single_line_when_too_small_for_block_letters() {
    let mut model = model_connected();
    model.update_snapshot(|snap| {
        snap.streaming = true;
        snap.stream_duration_ms = Some(65_000);
    });
    // Three rows total leaves one inner row — no room for the 3-row font.
    let mut t = term(24, 3);
    t.draw(|f| {
        widgets::status::render(f, Rect::new(0, 0, 24, 3), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains("LIVE"),
        "compact form still names the state; got: {out}"
    );
    assert!(
        !out.contains(&block_top_row("LIVE")),
        "block art must not be attempted at this size; got: {out}"
    );
}

#[test]
fn status_pane_renders_without_a_snapshot() {
    // No OBS data at all (daemon up, OBS not connected yet) must still paint
    // a state rather than panicking on a missing snapshot.
    let mut model = TuiModel::default();
    model.connected_to_daemon = true;
    let mut t = term(32, 8);
    t.draw(|f| {
        widgets::status::render(f, Rect::new(0, 0, 32, 8), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains(&block_top_row("IDLE")),
        "no snapshot reads as idle; got: {out}"
    );
    assert!(out.contains("standing by"), "the idle hint; got: {out}");
    assert!(!out.contains("--:--"), "no timer while idle; got: {out}");
}

#[test]
fn status_pane_is_ascii_in_simplified_mode() {
    let mut model = model_connected();
    model.advanced_ui = false;
    model.show_icons = true;
    model.update_snapshot(|snap| {
        snap.streaming = true;
        snap.recording = true;
        snap.stream_duration_ms = Some(1_000);
        snap.record_duration_ms = Some(1_000);
    });
    let mut t = term(32, 8);
    t.draw(|f| {
        widgets::status::render(f, Rect::new(0, 0, 32, 8), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.is_ascii(),
        "simplified status pane must be ASCII: {out}"
    );
    assert!(
        out.contains(&obsctl_rs::tui::spinner::block_word("LIVE", '#')[0]),
        "ASCII block letters; got: {out}"
    );
}

/// The two appearance switches are independent: `show_icons` turns off emoji
/// and pictograms, `advanced_ui` turns off Unicode box drawing and shading.
/// A solid block is the second kind, so turning icons off on a terminal that
/// still handles Unicode must leave every block glyph on screen alone — the
/// status pane's big letters included, the settings colour swatches and the
/// stats budget bar beside them having always behaved this way.
#[test]
fn block_glyphs_follow_unicode_support_rather_than_the_icon_switch() {
    let mut model = model_connected();
    model.advanced_ui = true;
    model.show_icons = false;
    let mut t = term(32, 8);
    t.draw(|f| {
        widgets::status::render(f, Rect::new(0, 0, 32, 8), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains(&block_top_row("IDLE")),
        "block letters stay Unicode when only icons are switched off; got: {out}"
    );
    assert!(
        !out.contains(&obsctl_rs::tui::spinner::block_word("IDLE", '#')[0]),
        "the ASCII fallback belongs to advanced_ui, not show_icons; got: {out}"
    );
}

#[test]
fn status_pane_survives_a_degenerate_area() {
    let model = model_connected();
    let mut t = term(4, 2);
    t.draw(|f| {
        widgets::status::render(f, Rect::new(0, 0, 4, 2), &model);
    })
    .unwrap();
}
