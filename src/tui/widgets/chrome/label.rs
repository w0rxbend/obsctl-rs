//! Headings, badges and placeholder text.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::tui::anim;
use crate::tui::model::TuiModel;

/// A panel or view heading: an animated per-character gradient when the model
/// is drawing the advanced UI, and a plain bold line in `from` when it is not.
///
/// Six headings — the panel titles, the live bar, the settings view, the
/// header and the connection notice — each wrote this `if` out themselves,
/// with only the two colours differing. Writing it once means a change to how
/// a heading looks lands on all of them instead of on whichever five the
/// author remembered.
pub fn heading(model: &TuiModel, text: impl Into<String>, from: Color, to: Color) -> Line<'static> {
    heading_inner(model, text.into(), from, to, true)
}

/// [`heading`] without the bold on the non-animated fallback.
///
/// This exists for exactly one caller — the settings preview heading — which
/// has always drawn its fallback at the lighter weight. Whether that was
/// intended or an oversight is not recorded anywhere, so it is preserved
/// rather than quietly normalised; see the comment at that call site.
pub fn heading_unbolded(
    model: &TuiModel,
    text: impl Into<String>,
    from: Color,
    to: Color,
) -> Line<'static> {
    heading_inner(model, text.into(), from, to, false)
}

fn heading_inner(
    model: &TuiModel,
    text: String,
    from: Color,
    to: Color,
    bold: bool,
) -> Line<'static> {
    if model.appearance.advanced_ui {
        anim::gradient_line(&text, from, to, model.anim.frame, true)
    } else {
        let mut style = Style::default().fg(from);
        if bold {
            style = style.add_modifier(Modifier::BOLD);
        }
        // A span rather than a styled `Line`, so callers that take the line
        // apart — `panel` appends its count badge to these spans — carry the
        // styling with them. Both render identically.
        Line::from(Span::styled(text, style))
    }
}

/// An inverted pill: ` text ` in a readable neutral on a solid `color`, bold.
/// The calling convention for "this is a state, not a sentence" — broadcast
/// badges, log levels, selected completions.
///
/// With the advanced UI off there is no guarantee the terminal can paint the
/// fill readably, so the badge degrades to bracketed colored text.
pub fn badge(model: &TuiModel, text: &str, color: Color) -> Span<'static> {
    if model.appearance.advanced_ui {
        Span::styled(
            format!(" {text} "),
            Style::default()
                .fg(model.appearance.theme.on_color(color))
                .bg(color)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(
            format!("[{text}]"),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        )
    }
}

/// The warning pill a panel's title carries when its list is filtered —
/// inverted in the advanced UI, bracketed where it is not.
pub(super) fn self_badge(model: &TuiModel, text: &str) -> Span<'static> {
    self::badge(model, text, model.appearance.theme.warning)
}

/// The muted one-liner a panel shows in place of content it does not have:
/// no audio inputs, no metrics from OBS yet, nothing to complete.
///
/// Five panels each built this line themselves, and had already drifted apart
/// on styling. The wording — and the indentation baked into it, which lines
/// the text up with whatever else that panel draws — stays with the caller,
/// because that part legitimately differs; the colour is decided here so an
/// empty pane reads the same wherever the user meets one.
pub fn placeholder(model: &TuiModel, text: impl Into<String>) -> Paragraph<'static> {
    Paragraph::new(placeholder_line(model, text))
}

/// [`placeholder`] as a bare [`Line`], for the panels that fold their empty
/// state into a paragraph they are already assembling line by line.
pub fn placeholder_line(model: &TuiModel, text: impl Into<String>) -> Line<'static> {
    Line::from(placeholder_span(model, text))
}

/// [`placeholder`] as a bare [`Span`], for the two spots where the empty
/// state is one phrase inside a row that also carries other things — the live
/// bar's throughput slot and its compact single-line fallback.
pub fn placeholder_span(model: &TuiModel, text: impl Into<String>) -> Span<'static> {
    Span::styled(
        text.into(),
        Style::default().fg(model.appearance.theme.muted),
    )
}
