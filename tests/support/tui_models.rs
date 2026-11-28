//! TUI models and snapshots the widget tests draw from. Fixed timestamps only.

use time::OffsetDateTime;

use obsctl_rs::ipc::protocol::LogLevel;
use obsctl_rs::obs::state::{AudioState, ObsSnapshot, ObsStats, SceneState};
use obsctl_rs::tui::model::{TuiLogEntry, TuiModel};

/// Fixtures never read the wall clock, so no render can depend on "now".
pub const FIXED_TIME: OffsetDateTime = time::macros::datetime!(2026-01-01 00:00:00 UTC);

pub fn snap_connected() -> ObsSnapshot {
    ObsSnapshot {
        connected: true,
        obs_studio_version: Some("30.1.0".into()),
        obs_websocket_version: Some("5.0.0".into()),
        current_scene: Some("Main".into()),
        scenes: vec![
            SceneState {
                name: "Main".into(),
                alias: Some("m".into()),
                shortcut: Some("1".into()),
                group: None,
                active: true,
                hidden: false,
            },
            SceneState {
                name: "Cam".into(),
                alias: None,
                shortcut: None,
                group: None,
                active: false,
                hidden: false,
            },
        ],
        audio_inputs: vec![
            AudioState {
                name: "Mic".into(),
                alias: Some("mic".into()),
                shortcut: None,
                kind: Some("wasapi_input_capture".into()),
                muted: Some(false),
                volume_percent: Some(80),
                volume_mul: None,
                volume_db: None,
            },
            AudioState {
                name: "Desktop".into(),
                alias: None,
                shortcut: None,
                kind: None,
                muted: Some(true),
                volume_percent: Some(0),
                volume_mul: None,
                volume_db: None,
            },
        ],
        streaming: false,
        recording: false,
        profiles: vec!["Default".into(), "Streaming".into()],
        current_profile: Some("Default".into()),
        scene_collections: vec!["Podcast".into(), "Gaming".into()],
        current_scene_collection: Some("Podcast".into()),
        updated_at: FIXED_TIME,
        ..ObsSnapshot::default()
    }
}

pub fn snap_disconnected_with_error() -> ObsSnapshot {
    ObsSnapshot {
        last_error: Some("connection refused".into()),
        updated_at: FIXED_TIME,
        ..ObsSnapshot::default()
    }
}

pub fn log_entry(level: LogLevel, message: &str) -> TuiLogEntry {
    TuiLogEntry {
        level,
        message: message.into(),
        target: Some("obsctl_rs::server".into()),
        timestamp: OffsetDateTime::UNIX_EPOCH,
    }
}

pub fn model_connected() -> TuiModel {
    let mut model = TuiModel::default();
    model.set_snapshot(snap_connected());
    model.logs = vec![
        log_entry(LogLevel::Info, "server started"),
        log_entry(LogLevel::Warn, "reconnect attempt"),
    ];
    model.connected_to_daemon = true;
    model.clamp_cursors();
    model
}

pub fn model_daemon_disconnected() -> TuiModel {
    let mut model = TuiModel::default();
    model.connected_to_daemon = false;
    model
}

pub fn snap_streaming(stats: ObsStats) -> ObsSnapshot {
    ObsSnapshot {
        streaming: true,
        stats: Some(stats),
        stream_bitrate_kbps: Some(6000.0),
        stream_duration_ms: Some(65_000),
        ..snap_connected()
    }
}

pub fn healthy_stats() -> ObsStats {
    ObsStats {
        cpu_usage_percent: 12.5,
        memory_usage_mb: 512.0,
        available_disk_space_mb: 100_000.0,
        active_fps: 60.0,
        average_frame_render_time_ms: 3.2,
        render_skipped_frames: 0,
        render_total_frames: 10_000,
        output_skipped_frames: 0,
        output_total_frames: 9_999,
    }
}

pub fn model_streaming(stats: ObsStats) -> TuiModel {
    let mut model = model_connected();
    model.set_snapshot(snap_streaming(stats));
    model.clamp_cursors();
    model.record_metric_sample();
    model
}
