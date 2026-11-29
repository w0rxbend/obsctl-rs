//! Whether the stream is healthy: framerate, frame-time budget and drop rate
//! judged against fixed thresholds. Pure policy; the stats pane draws it.

/// Share of the per-frame time budget that counts as comfortable, then as
/// strained. Past the second threshold OBS is close to missing its frame
/// deadline and the compositor starts dropping.
const FRAME_BUDGET_OK: f64 = 0.5;
const FRAME_BUDGET_WARN: f64 = 0.8;

/// Fraction of the target FPS that still counts as holding the framerate.
const FPS_OK: f64 = 0.95;
const FPS_WARN: f64 = 0.85;

/// Drop rates (skipped / total) that separate a clean stream from a
/// degrading one. Anything past 1% is visible to viewers as stutter.
const DROP_OK: f64 = 0.001;
const DROP_WARN: f64 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Health {
    Good,
    Strained,
    Bad,
    /// Not enough data yet to judge (no samples, or a zero denominator).
    Unknown,
}

impl Health {
    /// Worst of the two, treating `Unknown` as "no opinion" so a metric that
    /// hasn't reported yet never drags the verdict down.
    pub(crate) fn worse(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unknown, other) => other,
            (this, Self::Unknown) => this,
            (this, other) => this.max(other),
        }
    }
}

pub(crate) fn fps_health(current: f64, target: f64) -> Health {
    if target <= 0.0 {
        return Health::Unknown;
    }
    match current / target {
        ratio if ratio >= FPS_OK => Health::Good,
        ratio if ratio >= FPS_WARN => Health::Strained,
        _ => Health::Bad,
    }
}

/// Fraction of the frame's time budget (1s / FPS) spent rendering it.
pub(crate) fn frame_budget_usage(render_ms: f64, fps: f64) -> Option<f64> {
    (fps > 0.0 && render_ms >= 0.0).then(|| render_ms / (1000.0 / fps))
}

pub(crate) fn frame_health(usage: Option<f64>) -> Health {
    match usage {
        None => Health::Unknown,
        Some(usage) if usage < FRAME_BUDGET_OK => Health::Good,
        Some(usage) if usage < FRAME_BUDGET_WARN => Health::Strained,
        Some(_) => Health::Bad,
    }
}

pub(crate) fn drop_rate(skipped: u64, total: u64) -> Option<f64> {
    (total > 0).then(|| skipped as f64 / total as f64)
}

pub(crate) fn drop_health(rate: Option<f64>) -> Health {
    match rate {
        None => Health::Unknown,
        Some(rate) if rate <= DROP_OK => Health::Good,
        Some(rate) if rate <= DROP_WARN => Health::Strained,
        Some(_) => Health::Bad,
    }
}
