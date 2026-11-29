//! Bordered blocks: panels, focus frames and the ASCII border set.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders};

use super::label::{heading, self_badge};
use crate::tui::anim;
use crate::tui::appearance::Appearance;
use crate::tui::color;

pub const ASCII_BORDER: border::Set = border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "-",
    horizontal_bottom: "-",
};

/// A plain bordered box in the theme's chrome, for the parts of the UI that
/// are not selectable list panels — the header, the status pane, the live bar,
/// the settings view, the connection notice.
///
/// Every one of them built the same `Block` by hand and then remembered to
/// swap in the ASCII border set when the model is in no-icon mode. Forgetting
/// that last step is invisible in a normal terminal and only shows up as
/// mojibake for the users who asked for ASCII output, so it happens here
/// instead of at seven call sites.
/// The ASCII frame of the focused panel or strip: `#` corners and `=` edges,
/// so focus shows on a terminal that cannot show the colour difference.
pub const ASCII_BORDER_FOCUSED: border::Set = border::Set {
    top_left: "#",
    top_right: "#",
    bottom_left: "#",
    bottom_right: "#",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "=",
    horizontal_bottom: "=",
};

pub fn bordered<'a>(
    look: impl Into<Appearance>,
    border_type: BorderType,
    border_color: Color,
    title: impl Into<Line<'a>>,
) -> Block<'a> {
    let look: Appearance = look.into();
    ascii_aware(
        Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(Style::default().fg(border_color))
            // Chrome rows are cards too: the same lifted surface the
            // selectable panels get, so the whole screen sits on one
            // backdrop.
            .style(Style::default().bg(look.prefs.theme.surface()))
            .title(title),
        look,
    )
}

/// Swap a block's box-drawing border for the ASCII one when the model is in
/// no-icon mode. Both [`bordered`] and [`panel`] apply this already; call it
/// directly only for a block built some other way.
pub fn ascii_aware<'a>(block: Block<'a>, look: impl Into<Appearance>) -> Block<'a> {
    let look: Appearance = look.into();
    if look.prefs.advanced_ui {
        block
    } else {
        block.border_set(ASCII_BORDER)
    }
}

/// How far a focused border is tinted toward the theme's secondary accent, so
/// the focused panel reads as warmer rather than merely brighter.
/// [`ascii_aware`] for a block that can hold focus: in ASCII mode a focused
/// block gets [`ASCII_BORDER_FOCUSED`] instead of the plain set.
pub fn ascii_aware_focus<'a>(
    block: Block<'a>,
    look: impl Into<Appearance>,
    focused: bool,
) -> Block<'a> {
    let look: Appearance = look.into();
    match (look.prefs.advanced_ui, focused) {
        (true, _) => block,
        (false, true) => block.border_set(ASCII_BORDER_FOCUSED),
        (false, false) => block.border_set(ASCII_BORDER),
    }
}

const FOCUS_ACCENT_MIX: f32 = 0.25;

/// The border weight and colour that say "this is the panel the keyboard is
/// talking to": a thick frame tinted toward the accent, against the rounded
/// plain frame everything else gets.
///
/// The panel chrome and the audio strips each decided this themselves, which
/// is how the two ended up one edit away from disagreeing about what focus
/// looks like.
pub fn focus_frame(look: impl Into<Appearance>, focused: bool) -> (BorderType, Color) {
    let look: Appearance = look.into();
    let border_type = if focused {
        BorderType::Thick
    } else {
        BorderType::Rounded
    };
    let color = if focused && look.prefs.advanced_ui {
        color::blend(
            look.prefs.theme.border_focus,
            look.prefs.theme.accent_alt,
            FOCUS_ACCENT_MIX,
        )
    } else if focused {
        look.prefs.theme.border_focus
    } else {
        look.prefs.theme.border
    };
    (border_type, color)
}

/// A border colour that breathes on the shared pulse: `base` tinted up to
/// `amount` of the way toward `toward`, and plain `base` when the model is not
/// drawing the advanced UI.
///
/// The live bar, the status pane and the connection notice all animate their
/// frame this way; only the two colours and how far the tint travels differ.
pub fn breathing_border(
    look: impl Into<Appearance>,
    base: Color,
    toward: Color,
    amount: f32,
) -> Color {
    let look: Appearance = look.into();
    if look.prefs.advanced_ui {
        color::blend(
            base,
            toward,
            look.anim.pulse(anim::PULSE_PERIOD_TICKS) * amount,
        )
    } else {
        base
    }
}

/// Shared panel chrome: rounded inactive borders, a heavier focused frame,
/// animated gradient headings, a count badge, and a dim keyboard hint.
pub fn panel<'a>(
    icon: &'a str,
    label: &'a str,
    hint: &'a str,
    count: usize,
    focused: bool,
    look: impl Into<Appearance>,
) -> Block<'a> {
    let look: Appearance = look.into();
    panel_badged(icon, label, None, hint, count, focused, look)
}

/// [`panel`] with one extra phrase in the title, between the count and the
/// hint: a *badge* saying that what the panel lists is not everything there
/// is.
///
/// The Scenes panel is the reason this exists. With a scene profile switched
/// on, a short list is the feature working — but a short list is also what a
/// half-loaded OBS looks like, and nothing outside the scene-profile modal
/// ever named the profile that was doing the filtering. A user who could not
/// tell those two apart reasonably concluded the feature was broken.
///
/// The badge goes before the hint rather than after it because a narrow
/// terminal truncates the title from the right, and the hint only repeats
/// keys the palette and the footer also list, while the badge is shown
/// nowhere else.
pub fn panel_badged<'a>(
    icon: &'a str,
    label: &'a str,
    badge: Option<&str>,
    hint: &'a str,
    count: usize,
    focused: bool,
    look: impl Into<Appearance>,
) -> Block<'a> {
    let look: Appearance = look.into();
    let theme = look.prefs.theme;
    // Keep a full visual gutter after wide emoji glyphs. Some terminals render
    // emoji in two cells, making a single following space appear collapsed.
    let title_text = format!(" {icon}  {label} ");
    let mut title_spans = heading(look, title_text, theme.accent, theme.accent_alt).spans;
    // The count rides the focus state: a focused panel's badge lights up in
    // the accent, an unfocused one's sits on the meter track — so the chrome
    // itself says where the keyboard is, even before the border registers.
    let count_bg = if focused && look.prefs.advanced_ui {
        theme.gradient(0.25)
    } else {
        theme.track()
    };
    let count_fg = if focused && look.prefs.advanced_ui {
        theme.on_color(count_bg)
    } else {
        theme.muted
    };
    title_spans.push(Span::styled(
        format!(" {count:02} "),
        Style::default()
            .fg(count_fg)
            .bg(count_bg)
            .add_modifier(Modifier::BOLD),
    ));
    if let Some(badge) = badge {
        title_spans.push(Span::raw(" "));
        title_spans.push(self_badge(look, badge));
    }
    if !hint.is_empty() {
        title_spans.push(Span::styled(
            format!("  {hint} "),
            Style::default().fg(theme.muted),
        ));
    }

    let (border_type, border_color) = focus_frame(look, focused);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type)
        .border_style(Style::default().fg(border_color))
        // The panel is a card: fill it with the lifted surface so it sits on
        // the backdrop rather than being cut out of it.
        .style(Style::default().bg(theme.surface()))
        .title(Line::from(title_spans));
    ascii_aware_focus(block, look, focused)
}

/// Draw `block` into `area` and hand back the interior left to fill, or
/// `None` when that interior has collapsed to nothing.
///
/// Drawing a panel is always the same three steps: measure the interior of
/// the border, paint the border, then stop if there is no interior left. That
/// last case happens on genuinely tiny terminals, where a pane can be squeezed
/// down to fewer columns than its own border needs. Only four of the eleven
/// panels wrote the check out; the rest were relying on Ratatui quietly
/// clipping whatever they drew, which works but is indistinguishable from
/// having forgotten. Going through here makes the check part of drawing a
/// frame rather than something each panel remembers separately.
///
/// Callers read as `let Some(inner) = chrome::frame(f, area, block) else { return; };`
pub fn frame(f: &mut Frame, area: Rect, block: Block) -> Option<Rect> {
    let inner = block.inner(area);
    f.render_widget(block, area);
    (inner.width > 0 && inner.height > 0).then_some(inner)
}
