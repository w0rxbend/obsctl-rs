//! Frame counters for the render-rate readout.

use crate::snapshot::ObsStats;
use crate::tui::series::RollingSeries;

/// The four cumulative frame counters `GetStats` reports.
///
/// OBS counts these since *it* launched, not since the stream started, so
/// the stats pane subtracts a per-stream baseline (see
/// [`StreamMetrics::frame_baseline`]) to show what the current broadcast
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

/// Short rolling histories for the status sparklines and the braille meters
/// (which need a peak to scale and mark against), plus the per-stream frame
/// baseline.
#[derive(Debug, Clone, Default)]
pub struct StreamMetrics {
    pub cpu: RollingSeries,
    pub memory: RollingSeries,
    pub bitrate: RollingSeries,
    pub fps: RollingSeries,
    /// Lifetime frame counters as of the moment the current stream started,
    /// used to report per-stream drops in the stats pane. `None` while not
    /// streaming; set on the first stats sample after streaming begins.
    pub frame_baseline: Option<FrameCounters>,
    /// The stats and bitrate last folded into the histories. Every state
    /// push re-sends the last poll's numbers, so only a change is a sample.
    last_sample: Option<(ObsStats, Option<f64>)>,
}

impl StreamMetrics {
    /// Fold a new stats poll into the histories; the same poll seen again
    /// (another state push carrying it) adds nothing.
    pub fn record(&mut self, stats: Option<ObsStats>, bitrate_kbps: Option<f64>, streaming: bool) {
        if let Some(stats) = stats
            && self.last_sample != Some((stats, bitrate_kbps))
        {
            self.last_sample = Some((stats, bitrate_kbps));
            self.cpu.push(stats.cpu_usage_percent);
            self.memory.push(stats.memory_usage_mb);
            self.fps.push(stats.active_fps);
            if let Some(bitrate) = bitrate_kbps {
                self.bitrate.push(bitrate);
            }
        }
        // Latch the per-stream frame baseline on the first sample of a
        // stream and drop it when the stream ends, so drops are always
        // reported relative to the broadcast currently on air.
        match (streaming, stats) {
            (true, Some(stats)) => {
                self.frame_baseline
                    .get_or_insert_with(|| FrameCounters::from_stats(&stats));
            }
            (false, _) => self.frame_baseline = None,
            (true, None) => {}
        }
    }

    /// Frames rendered and dropped since the current stream started.
    ///
    /// `None` when not streaming, and also on the sample that establishes
    /// the baseline — at that point no frames have been counted *since* it,
    /// so the deltas are all zero and a caller would be dividing by a zero
    /// total. Callers fall back to OBS's lifetime counters until the next
    /// poll gives this something to measure.
    pub fn frame_drops(&self, stats: Option<&ObsStats>) -> Option<FrameCounters> {
        let baseline = self.frame_baseline?;
        let drops = FrameCounters::from_stats(stats?).since(baseline);
        (drops.render_total > 0 || drops.output_total > 0).then_some(drops)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::ObsStats;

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
