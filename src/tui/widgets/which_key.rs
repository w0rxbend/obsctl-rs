use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
};

use rust_i18n::t;
use unicode_width::UnicodeWidthChar;

use crate::tui::{keymap, model::TuiModel, widgets::chrome};

/// Columns the key part of a cell takes: ` key ` with the key right-aligned
/// in three columns.
const KEY_COLS: u16 = 5;
/// Columns the `→ ` arrow between key and label takes.
const ARROW_COLS: u16 = 2;
/// Columns a label is padded to; a group's `+` prefix counts as one of them.
const LABEL_COLS: u16 = 16;
/// Columns one `key → label` cell occupies, including its gutter.
///
/// Not derived from the parts on purpose: the difference is the gutter
/// between neighbouring cells, and shrinking it would repack every row.
const CELL_WIDTH: u16 = 26;
// The parts must fit inside the cell, gutter included.
const _: () = assert!(KEY_COLS + ARROW_COLS + LABEL_COLS <= CELL_WIDTH);
/// Widest the popup grows, however much room the terminal has.
const MAX_WIDTH: u16 = 78;

/// Cut `label` to at most `cols` terminal columns, then pad it back out to
/// exactly `cols`.
///
/// Padding with `{:<width$}` would count `char`s, not display columns, so a
/// translated label (Ukrainian labels are longer than the English ones, and a
/// wide glyph occupies two columns) would push the cell past `CELL_WIDTH` and
/// shift the whole popup grid. Measuring in columns keeps every cell the same
/// width whatever the locale.
fn fit_to_columns(label: &str, cols: usize) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for ch in label.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > cols {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.extend(std::iter::repeat_n(' ', cols - used));
    out
}

/// AstroNvim-style which-key popup: whenever a key sequence is half-typed,
/// show what the next keystroke can be. Rendered last so it floats over the
/// dashboard, anchored above the command bar.
///
/// Draws nothing when no sequence is pending, or when the terminal is too
/// small for the popup to say anything useful.
pub fn render(f: &mut Frame, area: Rect, model: &TuiModel) {
    let Some((title, entries)) = keymap::menu(model.pending) else {
        return;
    };
    if area.width < CELL_WIDTH + 4 || area.height < 6 {
        return;
    }

    let theme = model.appearance.theme;
    let columns = ((area.width.min(MAX_WIDTH).saturating_sub(2)) / CELL_WIDTH).max(1) as usize;
    let rows = entries.len().div_ceil(columns);

    let lines: Vec<Line> = (0..rows)
        .map(|row| {
            let mut spans = Vec::new();
            for column in 0..columns {
                let Some(e) = entries.get(row * columns + column) else {
                    break;
                };
                spans.push(Span::styled(
                    format!(" {:>3} ", e.key),
                    // The key is the actionable part of the cell, so it sits
                    // on a chip of track color rather than as bare text.
                    if model.appearance.advanced_ui {
                        Style::default()
                            .fg(theme.accent)
                            .bg(theme.track())
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                            .fg(theme.accent)
                            .add_modifier(Modifier::BOLD)
                    },
                ));
                spans.push(Span::styled(
                    model.symbol("→ ", "> "),
                    Style::default().fg(theme.muted),
                ));
                // which-key marks a prefix that opens another menu with a
                // leading `+`; keep that vocabulary so muscle memory carries.
                let text = t!(e.label_key);
                let (label, style) = if e.is_group() {
                    (
                        format!("+{}", fit_to_columns(&text, LABEL_COLS as usize - 1)),
                        Style::default().fg(theme.accent_alt),
                    )
                } else {
                    (
                        fit_to_columns(&text, LABEL_COLS as usize),
                        Style::default().fg(theme.fg),
                    )
                };
                spans.push(Span::styled(label, style));
            }
            Line::from(spans)
        })
        .collect();

    let width = (columns as u16 * CELL_WIDTH + 2).min(area.width);
    let height = (rows as u16 + 2).min(area.height);
    // Centred across, but parked just above the command bar rather than
    // centred down.
    let popup = Rect {
        y: area.y
            + area
                .height
                .saturating_sub(height + crate::tui::layout::PALETTE_ROW_HEIGHT),
        ..crate::tui::layout::centered_rect(area, width, height)
    };

    let heading_text = match title.title_key {
        Some(key) => format!(" {}  {} ", title.prefix, t!(key)),
        None => format!(" {} ", title.prefix),
    };
    let mut heading = vec![Span::styled(
        heading_text,
        Style::default()
            .fg(theme.highlight_fg)
            .bg(theme.highlight_bg)
            .add_modifier(Modifier::BOLD),
    )];
    if let Some(count) = model.pending_count {
        heading.push(Span::styled(
            format!(" {count} "),
            Style::default().fg(theme.warning),
        ));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border_focus))
        // The popup floats above the dashboard, so it draws on the raised
        // overlay fill rather than the backdrop the panels sit on.
        .style(Style::default().bg(theme.surface_hi()))
        .title(Line::from(heading));
    let block = chrome::ascii_aware(block, model);

    // The popup overlays live panels, so clear what is underneath first —
    // otherwise the dashboard bleeds through the gaps between cells.
    f.render_widget(Clear, popup);
    f.render_widget(Paragraph::new(lines).block(block), popup);
}
