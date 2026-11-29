//! Bar meters: a ratio drawn in eighth-block cells.

use ratatui::style::{Color, Style};
use ratatui::text::Span;

use super::glyph::glyph_char;
use crate::tui::appearance::Appearance;
use crate::tui::color;

/// A fixed-width filled/empty bar. `None` (nothing measured yet) draws as all
/// empty, so the row keeps its width instead of collapsing.
///
/// The live bar's ASCII meter and the stats pane's frame-budget bar built the
/// same string with the same two glyph pairs; the ratio and the width are the
/// only things that legitimately differ.
pub fn ratio_bar(look: impl Into<Appearance>, ratio: Option<f64>, width: usize) -> String {
    let look: Appearance = look.into();
    let full = glyph_char(look, '█', '#');
    let empty = glyph_char(look, '░', '-');
    let Some(ratio) = ratio else {
        return std::iter::repeat_n(empty, width).collect();
    };
    let filled = (ratio.clamp(0.0, 1.0) * width as f64).round() as usize;
    std::iter::repeat_n(full, filled)
        .chain(std::iter::repeat_n(empty, width - filled))
        .collect()
}

/// The eighth-block glyphs, lowest fill first, for sub-cell meter precision.
const EIGHTHS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// A horizontal meter with sub-cell precision: the fill runs on eighth-block
/// glyphs, tinted cell-by-cell along the `from` → `to` gradient, against the
/// theme's track color. `None` (nothing measured) draws a bare track so the
/// row keeps its width. Falls back to [`ratio_bar`] in a single span when the
/// advanced UI is off.
pub fn meter(
    look: impl Into<Appearance>,
    ratio: Option<f64>,
    width: usize,
    from: Color,
    to: Color,
) -> Vec<Span<'static>> {
    let look: Appearance = look.into();
    let theme = look.prefs.theme;
    if !look.prefs.advanced_ui {
        return vec![Span::styled(
            ratio_bar(look, ratio, width),
            Style::default().fg(to),
        )];
    }
    if width == 0 {
        return Vec::new();
    }
    let Some(ratio) = ratio else {
        return vec![Span::styled(
            EIGHTHS[0].to_string().repeat(width),
            Style::default().fg(theme.track()),
        )];
    };
    let ratio = ratio.clamp(0.0, 1.0);
    let mut spans = Vec::with_capacity(width);
    for index in 0..width {
        // Where this cell sits in the bar, 0..1 — the fill level at its left
        // edge and at its right.
        let start = index as f64 / width as f64;
        let end = (index + 1) as f64 / width as f64;
        let position = if width > 1 {
            index as f32 / (width - 1) as f32
        } else {
            0.0
        };
        if ratio >= end {
            spans.push(Span::styled(
                EIGHTHS[8].to_string(),
                Style::default().fg(color::blend(from, to, position)),
            ));
        } else if ratio <= start {
            spans.push(Span::styled(
                EIGHTHS[0].to_string(),
                Style::default().fg(theme.track()),
            ));
        } else {
            // The boundary cell: an eighth-block for the fractional fill,
            // colored where the fill ends.
            let fraction = ((ratio - start) / (end - start) * 8.0).round() as usize;
            spans.push(Span::styled(
                EIGHTHS[fraction.clamp(1, 8)].to_string(),
                Style::default().fg(color::blend(from, to, position)),
            ));
        }
    }
    spans
}
