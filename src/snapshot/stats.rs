//! OBS performance counters as `GetStats` reports them.

use serde::{Deserialize, Serialize};

/// Point-in-time performance stats from OBS's `GetStats` request.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
pub struct ObsStats {
    pub cpu_usage_percent: f64,
    pub memory_usage_mb: f64,
    pub available_disk_space_mb: f64,
    pub active_fps: f64,
    pub average_frame_render_time_ms: f64,
    pub render_skipped_frames: u64,
    pub render_total_frames: u64,
    pub output_skipped_frames: u64,
    pub output_total_frames: u64,
}
