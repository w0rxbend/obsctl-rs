//! The log pane: the newest lines that fit, with resource names and keywords
//! tinted (see `highlight`).

mod highlight;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem};
use rust_i18n::t;

use self::highlight::highlight_message;
use crate::ipc::protocol::LogLevel;
use crate::tui::model::{ResourceIndex, TuiLogEntry, TuiModel};
use crate::tui::theme::Theme;
use crate::tui::widgets::chrome;

pub fn render(f: &mut Frame, area: Rect, model: &TuiModel) {
    // Scrolling back pauses the tail, so say so rather than leaving the pane
    // looking like a live feed that stopped updating.
    let hint = if model.logs.scroll() > 0 {
        chrome::phrase(
            model,
            "tui.panels.logs.hint_scrolled_back",
            "tui.panels.logs.hint_scrolled_back_ascii",
        )
    } else {
        t!("tui.panels.logs.hint_following").to_string()
    };
    let title = t!("tui.panels.logs.title");
    let block = chrome::panel(
        model.symbol("📡", "L"),
        &title,
        &hint,
        model.logs.entries().len(),
        false,
        model,
    );
    let Some(inner) = chrome::frame(f, area, block) else {
        return;
    };

    let height = usize::from(inner.height);
    let skip = model.log_view_start(height);
    let resources = model.resource_index();

    let items: Vec<ListItem> = model
        .logs
        .entries()
        .iter()
        .skip(skip)
        .take(height)
        .map(|entry| ListItem::new(log_line(entry, model, resources)))
        .collect();

    f.render_widget(List::new(items), inner);
}

fn log_line<'a>(entry: &'a TuiLogEntry, model: &TuiModel, resources: &ResourceIndex) -> Line<'a> {
    let theme = model.appearance.theme;
    let time = format!(
        "{:02}:{:02}:{:02}",
        entry.timestamp.hour(),
        entry.timestamp.minute(),
        entry.timestamp.second()
    );
    let marker = match entry.level {
        LogLevel::Trace => model.symbol("·", "."),
        LogLevel::Debug => model.symbol("◦", "."),
        LogLevel::Info => model.symbol("●", "i"),
        LogLevel::Warn => model.symbol("▲", "!"),
        LogLevel::Error => model.symbol("◆", "x"),
    };
    let style = style_for_level(entry.level, theme);
    // Warn and Error are states that demand attention, so they wear the
    // inverted pill; the quieter levels stay as colored text.
    let label_span = match entry.level {
        LogLevel::Warn => chrome::badge(
            model,
            &format!("{:<5}", level_label(entry.level)),
            theme.warning,
        ),
        LogLevel::Error => chrome::badge(
            model,
            &format!("{:<5}", level_label(entry.level)),
            theme.danger,
        ),
        _ => Span::styled(
            format!(" {:<5} ", level_label(entry.level)),
            style.add_modifier(ratatui::style::Modifier::BOLD),
        ),
    };
    let mut spans: Vec<Span<'a>> = vec![
        Span::styled(format!(" {marker} "), style),
        Span::styled(time, Style::default().fg(theme.muted)),
        label_span,
    ];
    if let Some(target) = entry.target.as_deref().filter(|target| !target.is_empty()) {
        spans.push(Span::styled(
            format!("{target}  "),
            Style::default().fg(theme.accent_alt),
        ));
    }
    spans.extend(highlight_message(&entry.message, model, resources));
    Line::from(spans)
}

fn style_for_level(level: LogLevel, theme: Theme) -> Style {
    match level {
        LogLevel::Trace => Style::default().fg(theme.muted),
        LogLevel::Debug => Style::default().fg(theme.muted),
        LogLevel::Info => Style::default().fg(theme.fg),
        LogLevel::Warn => Style::default().fg(theme.warning),
        LogLevel::Error => Style::default().fg(theme.danger),
    }
}

fn level_label(level: LogLevel) -> String {
    let key = match level {
        LogLevel::Trace => "tui.log_level.trace",
        LogLevel::Debug => "tui.log_level.debug",
        LogLevel::Info => "tui.log_level.info",
        LogLevel::Warn => "tui.log_level.warn",
        LogLevel::Error => "tui.log_level.error",
    };
    t!(key).into_owned()
}

#[cfg(test)]
mod tests {
    use ratatui::text::Span;

    use crate::tui::model::TuiModel;

    use super::*;
    use crate::snapshot::{AudioState, ObsSnapshot, SceneState};

    fn semantic_model() -> TuiModel {
        let mut model = TuiModel::default();
        model.set_snapshot(ObsSnapshot {
            scenes: vec![SceneState {
                name: "Main Scene".into(),
                alias: Some("main".into()),
                ..SceneState::default()
            }],
            audio_inputs: vec![AudioState {
                name: "Desktop Audio".into(),
                alias: Some("desk".into()),
                ..AudioState::default()
            }],
            profiles: vec!["Streaming".into()],
            scene_collections: vec!["Podcast".into()],
            ..ObsSnapshot::default()
        });
        model
    }

    fn span_for<'a, 's>(spans: &'a [Span<'s>], content: &str) -> &'a Span<'s> {
        spans
            .iter()
            .find(|span| span.content == content)
            .unwrap_or_else(|| panic!("missing highlighted span {content:?} in {spans:?}"))
    }

    #[test]
    fn highlights_resources_keywords_commands_and_numbers() {
        let model = semantic_model();
        let resources = model.resource_index();
        let message =
            "scene Main Scene switched -> profile Streaming via /scene in 42ms; OBS connected";
        let spans = highlight_message(message, &model, resources);
        assert_eq!(
            spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>(),
            message
        );
        assert_eq!(
            span_for(&spans, "Main Scene").style.fg,
            Some(model.appearance.theme.accent)
        );
        assert_eq!(
            span_for(&spans, "Streaming").style.fg,
            Some(model.appearance.theme.warning)
        );
        assert_eq!(
            span_for(&spans, "switched").style.fg,
            Some(model.appearance.theme.success)
        );
        assert_eq!(
            span_for(&spans, "/scene").style.fg,
            Some(model.appearance.theme.accent)
        );
        assert_eq!(
            span_for(&spans, "42ms").style.fg,
            Some(model.appearance.theme.info)
        );
        assert_eq!(
            span_for(&spans, "OBS").style.fg,
            Some(model.appearance.theme.accent_alt)
        );
    }

    #[test]
    fn highlights_quoted_resource_names_and_error_terms() {
        let model = semantic_model();
        let resources = model.resource_index();
        let spans = highlight_message(
            "failed to switch scene 'Main Scene': timeout on Desktop Audio",
            &model,
            resources,
        );
        assert_eq!(
            span_for(&spans, "failed").style.fg,
            Some(model.appearance.theme.danger)
        );
        assert_eq!(
            span_for(&spans, "'Main Scene'").style.fg,
            Some(model.appearance.theme.accent)
        );
        assert_eq!(
            span_for(&spans, "timeout").style.fg,
            Some(model.appearance.theme.danger)
        );
        assert_eq!(
            span_for(&spans, "Desktop Audio").style.fg,
            Some(model.appearance.theme.info)
        );
    }

    #[test]
    fn resource_index_orders_longer_names_before_the_names_that_prefix_them() {
        let mut model = TuiModel::default();
        model.set_snapshot(ObsSnapshot {
            scenes: vec![
                SceneState {
                    name: "main".into(),
                    ..SceneState::default()
                },
                SceneState {
                    name: "main-cam".into(),
                    ..SceneState::default()
                },
            ],
            ..ObsSnapshot::default()
        });
        let names: Vec<&str> = model
            .resource_index()
            .entries()
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(names, ["main-cam", "main"]);

        // The greedy prefix match therefore tints the whole longer name
        // rather than "main" plus a leftover "-cam".
        let spans = highlight_message("main-cam is live", &model, model.resource_index());
        assert_eq!(spans[0].content, "main-cam");
    }

    #[test]
    fn plain_character_runs_share_one_span() {
        let model = TuiModel::default();
        let spans = highlight_message("a  b", &model, model.resource_index());
        let contents: Vec<&str> = spans.iter().map(|span| span.content.as_ref()).collect();
        assert_eq!(contents, ["a", "  ", "b"]);
    }

    #[test]
    fn plain_multibyte_run_stays_one_span_and_arrows_stay_split() {
        let model = TuiModel::default();
        let resources = model.resource_index();
        let plain_spans = highlight_message("a — b", &model, resources);
        let plain: Vec<&str> = plain_spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(plain, ["a", " — ", "b"]);
        let arrow_spans = highlight_message("a -> b", &model, resources);
        let arrow: Vec<&str> = arrow_spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(arrow, ["a", " ", "->", " ", "b"]);
    }

    #[test]
    fn resource_match_ignores_ascii_case_of_the_first_letter() {
        let mut model = TuiModel::default();
        model.set_snapshot(ObsSnapshot {
            scenes: vec![SceneState {
                name: "main-cam".into(),
                ..SceneState::default()
            }],
            ..ObsSnapshot::default()
        });
        let spans = highlight_message("MAIN-CAM is live", &model, model.resource_index());
        assert_eq!(spans[0].content, "MAIN-CAM");
        assert_eq!(spans[0].style.fg, Some(model.appearance.theme.accent));
    }

    #[test]
    fn resource_matching_respects_word_boundaries() {
        let model = semantic_model();
        let resources = model.resource_index();
        let spans = highlight_message("Mainframe and Sceneography", &model, resources);
        assert_eq!(spans[0].content, "Mainframe");
        assert_eq!(spans[0].style.fg, Some(model.appearance.theme.fg));
        assert!(spans.iter().all(|span| span.content != "Main Scene"));
    }
}
