use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{BorderType, Paragraph},
};
use rust_i18n::t;

use crate::tui::color;
use crate::tui::{anim, model::TuiModel, widgets::chrome};

pub fn render(f: &mut Frame, area: Rect, model: &TuiModel) {
    let theme = model.appearance.theme;
    // A slower beat than `anim::PULSE_PERIOD_TICKS`, deliberately: the header
    // is always on screen, so it drifts against the live bar and status pane
    // rather than throbbing in lockstep with them.
    let pulse = model.anim.pulse(30);
    let border = if model.appearance.advanced_ui {
        color::blend(theme.border, theme.accent, pulse * 0.45)
    } else {
        theme.border
    };
    let title_text = chrome::phrase(model, "tui.header.title", "tui.header.title_ascii");
    let title = chrome::heading(model, title_text, theme.accent, theme.accent_alt);
    let block = chrome::bordered(model, BorderType::Rounded, border, title);
    let Some(inner) = chrome::frame(f, area, block) else {
        return;
    };

    let brand_icon = model.symbol("⚡", "#");
    let mut brand = vec![Span::styled(
        format!("{brand_icon} "),
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD),
    )];
    // The wordmark rides the theme gradient; the plain fallback is one bold
    // accent span, which is the same color story told without truecolor.
    if model.appearance.advanced_ui {
        brand.extend(
            anim::gradient_line(
                "obsctl",
                theme.accent,
                theme.accent_alt,
                model.anim.frame,
                true,
            )
            .spans,
        );
    } else {
        brand.push(Span::styled(
            "obsctl",
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ));
    }
    let first = Line::from({
        brand.extend([
            Span::styled(
                format!(" {}", t!("tui.header.subtitle")),
                Style::default().fg(theme.muted),
            ),
            Span::styled(
                chrome::glyph(model, "  •  ", "  |  "),
                Style::default().fg(theme.border),
            ),
            Span::styled(
                t!(
                    "tui.header.frame_counter",
                    frame = format!("{:06}", model.anim.frame)
                )
                .into_owned(),
                Style::default().fg(theme.info),
            ),
        ]);
        brand
    });

    let daemon_text = if model.connected_to_daemon() {
        t!("tui.header.daemon_connected").into_owned()
    } else {
        t!("tui.header.daemon_disconnected").into_owned()
    };
    let daemon = status_chip(
        &daemon_text,
        model.connected_to_daemon(),
        model,
        theme.success,
        theme.danger,
    );

    let obs_text = if model.obs_connected() {
        let version = model
            .snapshot()
            .and_then(|snapshot| snapshot.obs_studio_version.as_deref())
            .unwrap_or("?");
        t!("tui.header.obs_connected", version = version).into_owned()
    } else {
        t!("tui.header.obs_disconnected").into_owned()
    };
    let obs = status_chip(
        &obs_text,
        model.obs_connected(),
        model,
        theme.success,
        theme.warning,
    );

    let mut status = vec![daemon, Span::raw("  "), obs];
    if let Some(scene) = model.current_scene() {
        status.extend([
            Span::styled(
                chrome::glyph(model, "  ◆ ", "  > "),
                Style::default().fg(theme.accent_alt),
            ),
            Span::styled(
                t!("tui.header.scene", scene = scene).into_owned(),
                Style::default().fg(theme.fg),
            ),
        ]);
    }
    if let Some(profile) = model.current_profile() {
        status.extend([
            Span::styled(
                chrome::glyph(model, "  ◇ ", "  - "),
                Style::default().fg(theme.info),
            ),
            Span::styled(
                t!("tui.header.profile", profile = profile).into_owned(),
                Style::default().fg(theme.muted),
            ),
        ]);
    }

    f.render_widget(Paragraph::new(vec![first, Line::from(status)]), inner);
}

fn status_chip(
    text: &str,
    active: bool,
    model: &TuiModel,
    active_color: ratatui::style::Color,
    inactive_color: ratatui::style::Color,
) -> Span<'static> {
    let color = if active { active_color } else { inactive_color };
    // A state chip reads as a pill, not a sentence: solid color, readable
    // neutral text, the status dot inside it.
    chrome::badge(
        model,
        &format!("{} {text}", chrome::status_dot(active, model.rich_ui())),
        color,
    )
}
