//! Drawing one channel strip: name, tag, gain, fader, meter and footer.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use rust_i18n::t;

use super::meter::{
    MeterColumn, MeterMark, linear_to_db, meter_color, meter_columns, meter_mark, scale_labels,
    scale_span, stacked_cell, unlit_color,
};
use crate::snapshot::AudioState;
use crate::tui::model::{MeterReading, TuiModel};
use crate::tui::widgets::chrome;

/// Rows a channel strip spends on its own top and bottom border, drawn inside
/// the pane interior `chrome::frame` already returned.
pub(super) const STRIP_BORDER_ROWS: u16 = 2;

/// How a strip's interior height is divided up.
///
/// The name and the mute/volume readout live on the strip's own border, top
/// and bottom, so every interior row is available to the meter and its two
/// optional companions. Those go out by priority — the gain readout first,
/// then the alias/shortcut tag — and only while the meter would still keep a
/// usable number of rows. Whatever is left is the meter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RowPlan {
    pub(super) tag: bool,
    pub(super) gain: bool,
    pub(super) meter: usize,
}

impl RowPlan {
    pub(super) fn for_height(height: usize, any_tag: bool) -> Self {
        let gain = height >= 5;
        let mut spare = height - usize::from(gain);
        let tag = any_tag && spare >= 6;
        spare -= usize::from(tag);
        Self {
            tag,
            gain,
            meter: spare,
        }
    }
}

pub(super) fn render_strip(
    f: &mut Frame,
    rect: Rect,
    input: &AudioState,
    plan: RowPlan,
    selected: bool,
    model: &TuiModel,
) {
    let theme = model.appearance.theme;
    let (border_type, border_color) = chrome::focus_frame(model, selected);
    let mut name_style = Style::default().fg(if selected { theme.accent } else { theme.fg });
    if selected {
        name_style = name_style.add_modifier(Modifier::BOLD);
    }
    // Ratatui clips an over-long title from the left, which would leave a
    // name reading as "…r Capture"; trim it to what the border can hold
    // (two corners and a space either side) before handing it over.
    let name = chrome::truncate_to_cells(&input.name, usize::from(rect.width).saturating_sub(4));

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(Style::default().fg(border_color))
        // Each strip is its own card on the pane's surface.
        .style(Style::default().bg(theme.surface()))
        .title_top(Line::from(Span::styled(format!(" {name} "), name_style)).centered())
        .title_bottom(footer_line(input, model).centered());
    let block = chrome::ascii_aware_focus(block, model, selected);

    let Some(inner) = chrome::frame(f, rect, block) else {
        return;
    };

    let lines = strip_lines(
        input,
        model.meter(&input.name),
        usize::from(inner.width),
        plan,
        model,
    );
    f.render_widget(Paragraph::new(lines), inner);
}

/// Build the strip's contents for an interior `width` cells wide, laid out
/// according to the matrix-wide [`RowPlan`].
fn strip_lines(
    input: &AudioState,
    meter: Option<MeterReading>,
    width: usize,
    plan: RowPlan,
    model: &TuiModel,
) -> Vec<Line<'static>> {
    let theme = model.appearance.theme;
    let muted = input.muted.unwrap_or(false);
    let meter_rows = plan.meter;
    let mut lines: Vec<Line<'static>> = Vec::new();

    if plan.tag {
        // An input with no alias or shortcut still spends the row, so the
        // strips beside it keep their meters at the same height.
        let tag = strip_tag(input).unwrap_or_default();
        lines.push(Line::from(Span::styled(
            chrome::pad_center(&tag, width),
            Style::default().fg(theme.muted),
        )));
    }

    if plan.gain {
        lines.push(Line::from(Span::styled(
            chrome::pad_center(&gain_text(input), width),
            Style::default().fg(if muted { theme.muted } else { theme.info }),
        )));
    }

    let reading = meter.unwrap_or_default();
    let column = MeterColumn {
        bar_db: linear_to_db(reading.peak_program),
        hold_db: linear_to_db(reading.peak_hold),
        volume_percent: input.volume_percent,
        muted,
    };
    for (row, label) in scale_labels(meter_rows).iter().enumerate() {
        lines.push(meter_line(
            row,
            meter_rows,
            width,
            column,
            label.as_deref(),
            model,
        ));
    }

    lines
}

/// The alias/shortcut row, e.g. `mic [1]`, or `None` when the input has
/// neither. These are obsctl's own naming shortcuts, not anything OBS knows
/// about, so they are the first thing dropped when a strip is short.
pub(super) fn strip_tag(input: &AudioState) -> Option<String> {
    match (input.alias.as_deref(), input.shortcut.as_deref()) {
        (Some(alias), Some(shortcut)) => Some(format!("{alias} [{shortcut}]")),
        (Some(alias), None) => Some(alias.to_string()),
        (None, Some(shortcut)) => Some(format!("[{shortcut}]")),
        (None, None) => None,
    }
}

/// The fader's gain, preferring OBS's own dB value and falling back to the
/// percentage when the snapshot has not carried one yet.
pub(super) fn gain_text(input: &AudioState) -> String {
    match (input.volume_db, input.volume_percent) {
        // OBS reports -inf dB for a fader pulled all the way down.
        (Some(db), _) if db.is_finite() && db > -100.0 => format!("{db:.1} dB"),
        (Some(_), _) => t!("tui.audio.gain_silent").into_owned(),
        (None, Some(percent)) => format!("{percent}%"),
        (None, None) => String::new(),
    }
}

/// Mute state and volume, drawn along the strip's bottom border where OBS
/// puts its own speaker toggle.
fn footer_line(input: &AudioState, model: &TuiModel) -> Line<'static> {
    let theme = model.appearance.theme;
    let (icon, color) = match input.muted {
        Some(true) => (model.symbol("🔇", "M"), theme.danger),
        Some(false) => (model.symbol("🔊", "A"), theme.success),
        // OBS has not told us whether this input is muted yet.
        None => (model.symbol("〰", "-"), theme.muted),
    };
    let value = match (input.muted, input.volume_percent) {
        (Some(true), _) => t!("tui.audio.muted").into_owned(),
        (_, Some(percent)) => format!("{percent}%"),
        (_, None) => String::new(),
    };
    let text = if value.is_empty() {
        format!(" {icon} ")
    } else {
        format!(" {icon} {value} ")
    };
    Line::from(Span::styled(text, Style::default().fg(color)))
}

/// One row of the fader / meter / scale block.
///
/// `row` counts down from the top, where 0 dBFS lives; `rows` is how many
/// rows the whole -60..0 dBFS range is spread across.
fn meter_line(
    row: usize,
    rows: usize,
    width: usize,
    column: MeterColumn,
    label: Option<&str>,
    model: &TuiModel,
) -> Line<'static> {
    let columns = meter_columns(width);
    // Each cell covers two sub-rows when half-blocks are available.
    let subs = if model.appearance.advanced_ui {
        rows * 2
    } else {
        rows
    };
    let (top_sub, bottom_sub) = if model.appearance.advanced_ui {
        (row * 2, row * 2 + 1)
    } else {
        (row, row)
    };

    let mut spans = Vec::with_capacity(4 + columns.meter);
    spans.push(fader_span(top_sub, bottom_sub, subs, column, model));
    spans.push(Span::raw(" "));
    spans.extend(meter_spans(
        columns.meter,
        top_sub,
        bottom_sub,
        subs,
        column,
        model,
    ));
    if columns.scale > 0 {
        spans.push(Span::raw(" "));
        spans.push(scale_span(label, columns.scale, model.appearance.theme));
    }
    Line::from(spans)
}

/// The vertical volume slider down the left of the strip, with its knob
/// parked at the input's current volume.
fn fader_span(
    top_sub: usize,
    bottom_sub: usize,
    subs: usize,
    column: MeterColumn,
    model: &TuiModel,
) -> Span<'static> {
    let theme = model.appearance.theme;
    let knob = column.volume_percent.map(|percent| {
        let travel = subs.saturating_sub(1) as f32;
        ((1.0 - f32::from(percent) / 100.0) * travel).round() as usize
    });
    let color = |sub| {
        if knob == Some(sub) {
            theme.fg
        } else {
            unlit_color(theme.info, theme)
        }
    };
    if model.appearance.advanced_ui {
        stacked_cell(color(top_sub), color(bottom_sub))
    } else if knob == Some(top_sub) {
        Span::styled("#", Style::default().fg(theme.fg))
    } else {
        Span::styled("|", Style::default().fg(theme.info))
    }
}

/// The meter itself. Every cell of a row shows the same thing, so the row is
/// one span repeated across the meter's width.
fn meter_spans(
    cells: usize,
    top_sub: usize,
    bottom_sub: usize,
    subs: usize,
    column: MeterColumn,
    model: &TuiModel,
) -> Vec<Span<'static>> {
    let theme = model.appearance.theme;
    let color = |sub| {
        meter_color(
            meter_mark(sub, subs, column),
            sub,
            subs,
            column.muted,
            theme,
        )
    };
    let cell = if model.appearance.advanced_ui {
        stacked_cell(color(top_sub), color(bottom_sub))
    } else {
        let mark = meter_mark(top_sub, subs, column);
        let glyph = match mark {
            MeterMark::Peak => "=",
            MeterMark::Lit => "#",
            MeterMark::Unlit => ".",
        };
        Span::styled(glyph, Style::default().fg(color(top_sub)))
    };
    vec![cell; cells]
}
