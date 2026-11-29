//! `GetStats`: OBS performance counters.

use serde_json::Value;

use crate::snapshot::stats::ObsStats;

/// Parse a `GetStats` `responseData` JSON value; missing/malformed fields
/// default to `0.0`/`0` rather than failing the whole snapshot.
pub fn decode_stats(v: &Value) -> ObsStats {
    let f = |key: &str| v.get(key).and_then(|x| x.as_f64()).unwrap_or(0.0);
    let u = |key: &str| v.get(key).and_then(|x| x.as_u64()).unwrap_or(0);
    ObsStats {
        cpu_usage_percent: f("cpuUsage"),
        memory_usage_mb: f("memoryUsage"),
        available_disk_space_mb: f("availableDiskSpace"),
        active_fps: f("activeFps"),
        average_frame_render_time_ms: f("averageFrameRenderTime"),
        render_skipped_frames: u("renderSkippedFrames"),
        render_total_frames: u("renderTotalFrames"),
        output_skipped_frames: u("outputSkippedFrames"),
        output_total_frames: u("outputTotalFrames"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_stats_parses_all_fields() {
        let v = serde_json::json!({
            "cpuUsage": 12.5,
            "memoryUsage": 512.0,
            "availableDiskSpace": 100_000.0,
            "activeFps": 59.94,
            "averageFrameRenderTime": 3.2,
            "renderSkippedFrames": 4,
            "renderTotalFrames": 10_000,
            "outputSkippedFrames": 1,
            "outputTotalFrames": 9_999,
        });
        let stats = decode_stats(&v);
        assert_eq!(stats.cpu_usage_percent, 12.5);
        assert_eq!(stats.memory_usage_mb, 512.0);
        assert_eq!(stats.active_fps, 59.94);
        assert_eq!(stats.render_skipped_frames, 4);
        assert_eq!(stats.output_total_frames, 9_999);
    }

    #[test]
    fn decode_stats_defaults_missing_fields() {
        assert_eq!(decode_stats(&serde_json::json!({})), ObsStats::default());
    }
}
