//! The live bar: badges and meters.

use ratatui::layout::Rect;

use obsctl_rs::tui::widgets;

use crate::support::render::render_to_string;
use crate::support::tui_models::model_connected;

#[test]
fn live_bar_renders_idle_badge_and_stats_placeholder() {
    let model = model_connected();
    let out = render_to_string(100, 3, |f| {
        widgets::live_bar::render(f, Rect::new(0, 0, 100, 3), &model, true);
    });
    assert!(
        out.contains("IDLE"),
        "nothing running should read as IDLE; got: {out}"
    );
    assert!(
        !out.contains("LIVE 0") && !out.contains("REC 0"),
        "idle must not show a running duration; got: {out}"
    );
    assert!(
        out.contains("waiting"),
        "should show stats placeholder when no stats yet; got: {out}"
    );
}

#[test]
fn live_bar_omits_its_badges_when_the_status_pane_is_showing() {
    let model = model_connected();
    let out = render_to_string(100, 3, |f| {
        widgets::live_bar::render(f, Rect::new(0, 0, 100, 3), &model, false);
    });
    assert!(
        !out.contains("IDLE"),
        "state is owned by the status pane here, not the live bar; got: {out}"
    );
    assert!(
        out.contains("Main"),
        "scene should still render; got: {out}"
    );
}

#[test]
fn live_bar_renders_active_stream_and_record_with_stats() {
    let mut model = model_connected();
    model.update_snapshot(|snap| {
        snap.streaming = true;
        snap.recording = true;
        snap.stream_duration_ms = Some(65_000);
        snap.record_duration_ms = Some(5_000);
        snap.stream_bitrate_kbps = Some(4500.0);
        snap.stats = Some(obsctl_rs::obs::state::ObsStats {
            cpu_usage_percent: 12.5,
            active_fps: 60.0,
            memory_usage_mb: 512.0,
            ..Default::default()
        });
    });
    let out = render_to_string(100, 3, |f| {
        widgets::live_bar::render(f, Rect::new(0, 0, 100, 3), &model, true);
    });
    assert!(out.contains("LIVE"), "should show LIVE badge");
    assert!(out.contains("01:05"), "should show stream duration");
    assert!(out.contains("00:05"), "should show record duration");
    assert!(out.contains("4500"), "should show bitrate");
    assert!(out.contains("60.0"), "should show fps");
}

#[test]
fn live_bar_draws_braille_meters_for_cpu_and_memory() {
    let mut model = model_connected();
    model.update_snapshot(|snap| {
        snap.stats = Some(obsctl_rs::obs::state::ObsStats {
            cpu_usage_percent: 42.0,
            active_fps: 60.0,
            memory_usage_mb: 512.0,
            ..Default::default()
        });
    });
    // Two rows of inner height, so the meter row renders.
    let out = render_to_string(100, 4, |f| {
        widgets::live_bar::render(f, Rect::new(0, 0, 100, 4), &model, false);
    });

    assert!(out.contains("CPU"), "CPU meter label; got: {out}");
    assert!(out.contains("42.0%"), "CPU value; got: {out}");
    assert!(out.contains("MEM"), "MEM meter label; got: {out}");
    assert!(out.contains("512MB"), "memory value; got: {out}");
    // The braille bar's body glyph — proof the meters are bars, not text.
    assert!(
        out.contains('\u{28FF}'),
        "expected braille meter cells; got: {out}"
    );
}

#[test]
fn live_bar_meters_fall_back_to_ascii_in_simplified_mode() {
    let mut model = model_connected();
    model.appearance.advanced_ui = false;
    model.update_snapshot(|snap| {
        snap.stats = Some(obsctl_rs::obs::state::ObsStats {
            cpu_usage_percent: 50.0,
            active_fps: 60.0,
            memory_usage_mb: 128.0,
            ..Default::default()
        });
    });
    let out = render_to_string(100, 4, |f| {
        widgets::live_bar::render(f, Rect::new(0, 0, 100, 4), &model, false);
    });
    assert!(out.is_ascii(), "simplified meters must stay ASCII: {out}");
    assert!(
        out.contains("#####-----"),
        "CPU at 50% should be a half-filled ASCII meter; got: {out}"
    );
}
