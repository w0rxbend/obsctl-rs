//! The stats poller's share of the snapshot.

use crate::obs::state::{ObsSnapshot, ObsStats};

/// The snapshot fields the stats poller owns, as one value.
///
/// They are written by `spawn_stats_poller` on its own schedule and must
/// survive a full refresh, which knows nothing about them. Before this type
/// they were four fields listed by hand in `update_stats` and again in
/// `apply_full_refresh`; that has already gone wrong once (9a22423 added the
/// carry-over because a refresh was blanking them mid-stream), and the two
/// `Option<u64>` durations sat adjacent in a positional argument list where
/// swapping them would have compiled.
///
/// `read_from` is written as an exhaustive struct literal on purpose: adding a
/// field to this type without teaching it how to be read is a compile error
/// there rather than a metric that silently stops surviving refreshes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PolledMetrics {
    pub stats: Option<ObsStats>,
    pub stream_bitrate_kbps: Option<f64>,
    pub stream_duration_ms: Option<u64>,
    pub record_duration_ms: Option<u64>,
}

impl PolledMetrics {
    /// A fresh reading. `stats` is not optional here: the poller only reports
    /// when it has one, so there is no way to pass `None` by accident.
    pub fn new(
        stats: ObsStats,
        stream_bitrate_kbps: Option<f64>,
        stream_duration_ms: Option<u64>,
        record_duration_ms: Option<u64>,
    ) -> Self {
        Self {
            stats: Some(stats),
            stream_bitrate_kbps,
            stream_duration_ms,
            record_duration_ms,
        }
    }

    pub(super) fn read_from(snapshot: &ObsSnapshot) -> Self {
        Self {
            stats: snapshot.stats,
            stream_bitrate_kbps: snapshot.stream_bitrate_kbps,
            stream_duration_ms: snapshot.stream_duration_ms,
            record_duration_ms: snapshot.record_duration_ms,
        }
    }

    pub(super) fn write_into(self, snapshot: &mut ObsSnapshot) {
        snapshot.stats = self.stats;
        snapshot.stream_bitrate_kbps = self.stream_bitrate_kbps;
        snapshot.stream_duration_ms = self.stream_duration_ms;
        snapshot.record_duration_ms = self.record_duration_ms;
    }
}
