//! A small tick-based animation clock. `AnimClock::tick` is advanced once
//! per render tick (see `tui::app::run_loop`'s ticker arm) so animation speed
//! tracks the configured refresh interval rather than raw wall-clock time —
//! this keeps redraw-triggered draws (IPC events) from skewing pulse speed.

use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};

/// The beat the "something is happening" chrome shares: the LIVE badge on the
/// live bar, the broadcast-state pane, the connection notice's border and the
/// stats verdict.
///
/// They are meant to breathe together — a viewer sees the live bar and the
/// status pane stacked on the same screen — but each file used to carry its
/// own copy of the number, so nudging one would have quietly desynchronised
/// the rest. The header deliberately does *not* use this (see its comment).
pub const PULSE_PERIOD_TICKS: u64 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AnimClock {
    pub frame: u64,
}

impl AnimClock {
    pub fn tick(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    /// A smooth 0..1 pulse with the given period (in ticks).
    pub fn pulse(&self, period_ticks: u64) -> f32 {
        let period_ticks = period_ticks.max(1);
        let phase = (self.frame % period_ticks) as f32 / period_ticks as f32;
        (phase * std::f32::consts::TAU).sin() * 0.5 + 0.5
    }
}

/// A smooth 0..1 pulse expressed as radians advanced per tick, for the
/// animations whose speed is not a whole number of ticks.
///
/// [`AnimClock::pulse`] takes an integer period, which cannot express rates
/// like the splash screen's 0.18 rad/tick; those call sites wrote the formula
/// out by hand three times. Same arithmetic, one place.
pub fn pulse_at(frame: u64, radians_per_tick: f32) -> f32 {
    ((frame as f32 * radians_per_tick).sin() * 0.5 + 0.5).clamp(0.0, 1.0)
}

pub use crate::tui::color::blend;

/// Build an animated per-character gradient. The wave makes headings feel
/// alive without changing layout or relying on terminal-specific effects.
pub fn gradient_line(text: &str, from: Color, to: Color, frame: u64, bold: bool) -> Line<'static> {
    let width = text.chars().count().max(1) as f32;
    let spans = text
        .chars()
        .enumerate()
        .map(|(index, ch)| {
            let position = index as f32 / width;
            let wave = ((position * std::f32::consts::TAU) + frame as f32 * 0.12).sin();
            let color = blend(from, to, wave * 0.5 + 0.5);
            let mut style = Style::default().fg(color);
            if bold {
                style = style.add_modifier(Modifier::BOLD);
            }
            Span::styled(ch.to_string(), style)
        })
        .collect::<Vec<_>>();
    Line::from(spans)
}

/// Scale `values` against the peak of the visible window and render one
/// character per column from `ramp`, lowest level first.
fn ramp_line(values: &[f64], width: usize, ramp: &[char]) -> String {
    if width == 0 {
        return String::new();
    }
    if values.is_empty() {
        return ramp[0].to_string().repeat(width);
    }

    let visible = &values[values.len().saturating_sub(width)..];
    let max = visible.iter().copied().fold(0.0_f64, f64::max).max(1.0);
    let mut result = ramp[0]
        .to_string()
        .repeat(width.saturating_sub(visible.len()));
    for value in visible {
        let normalized = (value / max).clamp(0.0, 1.0);
        let index = (normalized * (ramp.len() - 1) as f64).round() as usize;
        result.push(ramp[index]);
    }
    result
}

/// Render numeric history as a compact Unicode sparkline. Empty history is
/// represented by a dim baseline so the dashboard does not jump as data arrives.
pub fn sparkline(values: &[f64], width: usize) -> String {
    ramp_line(values, width, &['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'])
}

/// ASCII-only history graph for terminals without Unicode block support. Uses
/// the same scale as the Unicode sparkline -- absolute against the window peak --
/// so a steady non-zero series reads as a high flat line instead of bottoming
/// out the way the previous min-to-max scaling made it.
pub fn sparkline_ascii(values: &[f64], width: usize) -> String {
    ramp_line(values, width, &['.', '-', '=', '+', '*', '#'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_increments_frame() {
        let mut clock = AnimClock::default();
        assert_eq!(clock.frame, 0);
        clock.tick();
        clock.tick();
        assert_eq!(clock.frame, 2);
    }

    #[test]
    fn pulse_is_bounded_between_zero_and_one() {
        let mut clock = AnimClock::default();
        for _ in 0..40 {
            let p = clock.pulse(10);
            assert!((0.0..=1.0).contains(&p));
            clock.tick();
        }
    }

    #[test]
    fn pulse_returns_to_start_after_full_period() {
        let mut clock = AnimClock::default();
        let start = clock.pulse(8);
        for _ in 0..8 {
            clock.tick();
        }
        assert!((clock.pulse(8) - start).abs() < 1e-6);
    }

    #[test]
    fn blend_interpolates_rgb_colors() {
        let a = Color::Rgb(0, 0, 0);
        let b = Color::Rgb(100, 200, 255);
        assert_eq!(blend(a, b, 0.0), a);
        assert_eq!(blend(a, b, 1.0), b);
        assert_eq!(blend(a, b, 0.5), Color::Rgb(50, 100, 128));
    }

    #[test]
    fn blend_falls_back_to_first_color_for_non_rgb() {
        assert_eq!(blend(Color::Red, Color::Blue, 0.5), Color::Red);
    }

    #[test]
    fn gradient_line_preserves_text() {
        let line = gradient_line("OBS", Color::Rgb(0, 0, 0), Color::Rgb(255, 0, 0), 3, true);
        let rendered: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(rendered, "OBS");
    }

    #[test]
    fn sparkline_is_fixed_width_and_tracks_peaks() {
        assert_eq!(sparkline(&[], 4), "▁▁▁▁");
        let line = sparkline(&[0.0, 5.0, 10.0], 4);
        assert_eq!(line.chars().count(), 4);
        assert!(line.ends_with('█'));
    }

    #[test]
    fn ascii_and_unicode_sparklines_agree_on_shape() {
        let unicode = sparkline(&[0.0, 5.0, 10.0], 3);
        let ascii = sparkline_ascii(&[0.0, 5.0, 10.0], 3);
        assert_eq!(unicode.chars().count(), 3);
        assert_eq!(ascii.chars().count(), 3);
        assert_eq!(
            unicode.chars().position(|c| c == '█'),
            ascii.chars().position(|c| c == '#')
        );
        assert_eq!(sparkline_ascii(&[], 4), "....");
        assert!(sparkline_ascii(&[60.0, 60.0, 60.0], 3).ends_with('#'));
    }
}
