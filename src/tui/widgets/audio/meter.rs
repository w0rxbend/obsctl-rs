//! The dB policy: the meter floor, the colour zones, the scale and the
//! per-column sub-cell marks.

use ratatui::style::{Color, Style};
use ratatui::text::Span;

use crate::tui::color;
use crate::tui::theme::Theme;

/// Quietest level the meter shows; below this the input reads as silent.
/// OBS's meter bottoms out at the same -60 dBFS. Kept as both a positive
/// depth (for counting whole-decibel scale ticks) and the signed value the
/// meter maths uses, so the two can never drift apart.
const FLOOR_DEPTH_DB: u32 = 60;

pub(super) const FLOOR_DB: f32 = -(FLOOR_DEPTH_DB as f32);

/// Zone boundaries in dBFS, matching OBS's default "error" and "warning"
/// meter levels.
pub(super) const RED_DB: f32 = -9.0;

pub(super) const YELLOW_DB: f32 = -20.0;

/// Columns reserved on the right of a strip for the dB scale (`-20`), plus
/// the blank column before it. Dropped entirely on strips too narrow to
/// afford both a scale and a meter worth looking at.
const SCALE_WIDTH: usize = 3;

/// Convert a linear magnitude (0-1, what OBS sends) into dBFS, floored at
/// [`FLOOR_DB`]. Silence is `log10(0)`, i.e. negative infinity, so anything
/// below a hair above zero is snapped to the floor instead.
pub(super) fn linear_to_db(level: f32) -> f32 {
    if level < 1e-7 {
        FLOOR_DB
    } else {
        (20.0 * level.log10()).clamp(FLOOR_DB, 0.0)
    }
}

/// Zone color for a point on the meter at `db`.
pub(super) fn zone_color(db: f32, theme: Theme) -> Color {
    if db >= RED_DB {
        theme.danger
    } else if db >= YELLOW_DB {
        theme.warning
    } else {
        theme.success
    }
}

/// The unlit version of a zone color — the meter's own background, so an
/// idle strip still shows where its zones are, the way OBS's does.
///
/// Blending needs truecolor on both sides. The `mono` theme uses named
/// terminal colors (and `Color::Reset` for its background), which have no
/// channels to mix, so those fall back to the plain border color.
pub(super) fn unlit_color(zone: Color, theme: Theme) -> Color {
    // Blend toward the strip's surface fill, not the backdrop, so the unlit
    // cells sit flush with the card they are drawn on.
    match (zone, theme.bg) {
        (Color::Rgb(..), Color::Rgb(..)) => color::blend(zone, theme.surface(), 0.72),
        _ => theme.border,
    }
}

/// Everything the fader and meter of one strip need in order to color
/// themselves, hoisted out of the per-row arguments.
#[derive(Debug, Clone, Copy)]
pub(super) struct MeterColumn {
    /// Peak program level in dBFS — how far up the bar reaches.
    pub(super) bar_db: f32,
    /// Peak hold marker in dBFS.
    pub(super) hold_db: f32,
    /// Fader position, when OBS has reported a volume for this input.
    pub(super) volume_percent: Option<u8>,
    pub(super) muted: bool,
}

/// How a strip's interior splits sideways.
pub(super) struct MeterColumns {
    pub(super) meter: usize,
    /// Zero on strips too narrow to afford both a scale and a meter worth
    /// looking at, in which case the meter takes those columns instead.
    pub(super) scale: usize,
}

/// fader (1) + gap (1) + meter + gap (1) + scale (3)
pub(super) fn meter_columns(width: usize) -> MeterColumns {
    let scale = if width >= SCALE_WIDTH + 5 {
        SCALE_WIDTH
    } else {
        0
    };
    let reserved = 2 + if scale > 0 { scale + 1 } else { 0 };
    MeterColumns {
        meter: width.saturating_sub(reserved),
        scale,
    }
}

/// dB range one sub-row of the meter covers, top edge first.
fn sub_bounds(sub: usize, subs: usize) -> (f32, f32) {
    (
        FLOOR_DB * (sub as f32 / subs.max(1) as f32),
        FLOOR_DB * ((sub + 1) as f32 / subs.max(1) as f32),
    )
}

/// What one sub-row of the meter is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MeterMark {
    /// The peak-hold marker, parked at the loudest recent level.
    Peak,
    /// Inside the bar.
    Lit,
    /// Above the bar — the meter's own dimmed background.
    Unlit,
}

pub(super) fn meter_mark(sub: usize, subs: usize, column: MeterColumn) -> MeterMark {
    let (top, bottom) = sub_bounds(sub, subs);
    if column.hold_db > FLOOR_DB && column.hold_db <= top && column.hold_db > bottom {
        MeterMark::Peak
    } else if column.bar_db > bottom {
        MeterMark::Lit
    } else {
        MeterMark::Unlit
    }
}

pub(super) fn meter_color(
    mark: MeterMark,
    sub: usize,
    subs: usize,
    muted: bool,
    theme: Theme,
) -> Color {
    let (top, bottom) = sub_bounds(sub, subs);
    let zone = zone_color((top + bottom) / 2.0, theme);
    match mark {
        MeterMark::Unlit => unlit_color(zone, theme),
        _ if muted => theme.muted,
        MeterMark::Peak => theme.fg,
        MeterMark::Lit => zone,
    }
}

/// One cell of a vertical bar with the rich UI on: a half-block showing two
/// independent sub-rows, `top` in the foreground and `bottom` behind it.
/// This is what doubles the vertical resolution a short pane can express.
pub(super) fn stacked_cell(top: Color, bottom: Color) -> Span<'static> {
    Span::styled("▀", Style::default().fg(top).bg(bottom))
}

/// This row's dB tick, right-aligned so the scale reads as a ruled column.
pub(super) fn scale_span(label: Option<&str>, width: usize, theme: Theme) -> Span<'static> {
    let text = label.unwrap_or("");
    Span::styled(format!("{text:>width$}"), Style::default().fg(theme.muted))
}

/// dB tick label for each meter row, or `None` for rows that get none.
///
/// The step widens on short panes so the few rows available do not all end
/// up labelled — six rows get `0 / -20 / -40 / -60`, a tall pane gets every
/// 6 dB, the way OBS's own scale is ruled.
pub(super) fn scale_labels(rows: usize) -> Vec<Option<String>> {
    let mut labels = vec![None; rows];
    if rows == 0 {
        return labels;
    }
    // Whole decibels, counted rather than accumulated: stepping a float down
    // to the floor would decide how many ticks there are by rounding error.
    let step: u32 = match rows {
        0..=1 => FLOOR_DEPTH_DB,
        2..=3 => 30,
        4..=6 => 20,
        7..=10 => 12,
        _ => 6,
    };
    for tick in 0..=(FLOOR_DEPTH_DB / step) {
        let depth = tick * step;
        let row = ((depth as f32 / FLOOR_DEPTH_DB as f32) * rows as f32).floor() as usize;
        let row = row.min(rows - 1);
        if labels[row].is_none() {
            labels[row] = Some(if depth == 0 {
                "0".to_string()
            } else {
                format!("-{depth}")
            });
        }
    }
    labels
}
