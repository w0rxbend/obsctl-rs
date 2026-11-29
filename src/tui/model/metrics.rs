//! Frame counters for the render-rate readout.

use crate::obs::state::ObsStats;

/// The four cumulative frame counters `GetStats` reports.
///
/// OBS counts these since *it* launched, not since the stream started, so
/// the stats pane subtracts a per-stream baseline (see
/// [`TuiModel::stream_frame_baseline`]) to show what the current broadcast
/// actually dropped — a stream that starts on an hours-old OBS session
/// would otherwise inherit every frame that machine has ever missed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameCounters {
    pub render_skipped: u64,
    pub render_total: u64,
    pub output_skipped: u64,
    pub output_total: u64,
}

impl FrameCounters {
    pub fn from_stats(stats: &ObsStats) -> Self {
        Self {
            render_skipped: stats.render_skipped_frames,
            render_total: stats.render_total_frames,
            output_skipped: stats.output_skipped_frames,
            output_total: stats.output_total_frames,
        }
    }

    /// Counters accumulated since `baseline`. Saturating, so an OBS restart
    /// mid-stream (which resets the counters) reads as zero drops rather
    /// than wrapping to a huge number.
    pub fn since(self, baseline: Self) -> Self {
        Self {
            render_skipped: self.render_skipped.saturating_sub(baseline.render_skipped),
            render_total: self.render_total.saturating_sub(baseline.render_total),
            output_skipped: self.output_skipped.saturating_sub(baseline.output_skipped),
            output_total: self.output_total.saturating_sub(baseline.output_total),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obs::state::ObsStats;

    #[test]
    fn frame_counters_copy_the_four_frame_fields() {
        let counters = FrameCounters::from_stats(&ObsStats {
            render_skipped_frames: 1,
            render_total_frames: 2,
            output_skipped_frames: 3,
            output_total_frames: 4,
            ..ObsStats::default()
        });

        assert_eq!(
            counters,
            FrameCounters {
                render_skipped: 1,
                render_total: 2,
                output_skipped: 3,
                output_total: 4,
            }
        );
    }
}
