//! How a live stream or recording is described: elapsed time and detail.

use ratatui::style::Color;

use crate::tui::color;
use crate::tui::model::TuiModel;
use crate::tui::spinner::BroadcastState;
use crate::tui::theme::Theme;

/// Elapsed stream/record time as `mm:ss`, widening to `hh:mm:ss` only once
/// the session passes an hour so short sessions stay narrow. `None` (OBS has
/// not reported a duration yet) renders as a placeholder of the same width.
///
/// Shared by the live bar and the top-right status pane so both spell a
/// running broadcast the same way.
pub fn format_duration(ms: Option<u64>) -> String {
    let Some(ms) = ms else {
        return "--:--".to_string();
    };
    let total_secs = ms / 1000;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// What a broadcast state's readout says next to its spinner: the elapsed
/// stream or record time, or `idle` — which the status pane spells as its
/// "standing by" hint and the live bar leaves empty — when nothing is running.
///
/// Shared by the status pane and the live bar's inline badges so both read
/// the same duration for the same state.
pub fn broadcast_detail(
    state: BroadcastState,
    model: &TuiModel,
    idle: impl Into<String>,
) -> String {
    match state {
        BroadcastState::Idle => idle.into(),
        BroadcastState::Live => format_duration(model.stream_duration_ms()),
        BroadcastState::Rec => format_duration(model.record_duration_ms()),
    }
}

/// The pulsing hue of an active broadcast state: LIVE breathes from danger
/// toward warning, REC the other way round, so the two stay tellable apart.
/// `amount` is how far along the blend the pulse can travel — the status pane
/// and the live bar deliberately breathe by slightly different amounts (0.4
/// vs 0.45). `None` for Idle, whose colouring the two widgets legitimately
/// disagree on.
pub fn broadcast_pulse_color(
    state: BroadcastState,
    theme: Theme,
    pulse: f32,
    amount: f32,
) -> Option<Color> {
    match state {
        BroadcastState::Idle => None,
        BroadcastState::Live => Some(color::blend(theme.danger, theme.warning, pulse * amount)),
        BroadcastState::Rec => Some(color::blend(theme.warning, theme.danger, pulse * amount)),
    }
}
