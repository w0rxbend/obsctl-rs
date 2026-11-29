use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem},
};

use rust_i18n::t;

use crate::{
    ipc::protocol::LogLevel,
    tui::{
        model::{LogResourceKind, ResourceIndex, TuiLogEntry, TuiModel},
        theme::Theme,
        widgets::chrome,
    },
};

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

fn log_line(entry: &TuiLogEntry, model: &TuiModel, resources: &ResourceIndex) -> Line<'static> {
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
    let mut spans = vec![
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

fn highlight_message(
    message: &str,
    model: &TuiModel,
    resources: &ResourceIndex,
) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut cursor = 0;

    while cursor < message.len() {
        let rest = &message[cursor..];

        if let Some((name, kind)) = resources
            .entries()
            .iter()
            .find(|(name, _)| resource_matches(rest, name.as_str()))
        {
            spans.push(Span::styled(
                rest[..name.len()].to_string(),
                resource_style(*kind, model.appearance.theme),
            ));
            cursor += name.len();
            continue;
        }

        let Some(ch) = rest.chars().next() else {
            break;
        };
        if matches!(ch, '\'' | '"' | '`') {
            let delimiter_len = ch.len_utf8();
            let closing = rest[delimiter_len..]
                .find(ch)
                .map(|offset| delimiter_len + offset + delimiter_len)
                .unwrap_or(rest.len());
            let quoted = &rest[..closing];
            let inner = quoted
                .strip_prefix(ch)
                .and_then(|value| value.strip_suffix(ch));
            let style = inner
                .and_then(|value| exact_resource_kind(value, resources))
                .map(|kind| resource_style(kind, model.appearance.theme))
                .unwrap_or_else(|| {
                    Style::default()
                        .fg(model.appearance.theme.accent_alt)
                        .add_modifier(Modifier::ITALIC)
                });
            spans.push(Span::styled(quoted.to_string(), style));
            cursor += closing;
            continue;
        }

        if rest.starts_with("->") || rest.starts_with("=>") {
            spans.push(Span::styled(
                rest[..2].to_string(),
                Style::default()
                    .fg(model.appearance.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ));
            cursor += 2;
            continue;
        }

        if is_token_char(ch) {
            let token_len = rest
                .char_indices()
                .find(|(_, candidate)| !is_token_char(*candidate))
                .map(|(index, _)| index)
                .unwrap_or(rest.len());
            let token = &rest[..token_len];
            spans.push(Span::styled(
                token.to_string(),
                token_style(token, model.appearance.theme),
            ));
            cursor += token_len;
            continue;
        }

        spans.push(Span::styled(
            ch.to_string(),
            Style::default().fg(model.appearance.theme.fg),
        ));
        cursor += ch.len_utf8();
    }

    spans
}

fn resource_matches(candidate: &str, name: &str) -> bool {
    let Some(prefix) = candidate.get(..name.len()) else {
        return false;
    };
    if !prefix.eq_ignore_ascii_case(name) {
        return false;
    }
    candidate[name.len()..]
        .chars()
        .next()
        .is_none_or(|ch| !is_boundary_word_char(ch))
}

fn exact_resource_kind(candidate: &str, resources: &ResourceIndex) -> Option<LogResourceKind> {
    resources
        .entries()
        .iter()
        .find(|(name, _)| candidate.eq_ignore_ascii_case(name.as_str()))
        .map(|(_, kind)| *kind)
}

fn is_boundary_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn is_token_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-' | '/' | ':' | '.' | '%' | '#')
}

fn resource_style(kind: LogResourceKind, theme: Theme) -> Style {
    let color = match kind {
        LogResourceKind::Scene => theme.accent,
        LogResourceKind::Audio => theme.info,
        LogResourceKind::Profile => theme.warning,
        LogResourceKind::Collection => theme.accent_alt,
    };
    Style::default().fg(color).add_modifier(Modifier::BOLD)
}

/// The four families of word the log view tints, in the order they are
/// tried — a word in more than one list takes the first that claims it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeywordClass {
    Danger,
    Warning,
    Success,
    Subject,
}

impl KeywordClass {
    fn color(self, theme: Theme) -> Color {
        match self {
            KeywordClass::Danger => theme.danger,
            KeywordClass::Warning => theme.warning,
            KeywordClass::Success => theme.success,
            KeywordClass::Subject => theme.accent_alt,
        }
    }
}

/// The word lists, in precedence order. A table rather than four near-identical
/// predicate functions and the `else if` ladder that called them: adding a word
/// used to mean finding the right one of five functions, and the order the
/// classes are tried was spelled out in a place other than where the words
/// live.
const KEYWORDS: &[(KeywordClass, &[&str])] = &[
    (
        KeywordClass::Danger,
        &[
            "error",
            "failed",
            "failure",
            "disconnected",
            "unavailable",
            "denied",
            "invalid",
            "malformed",
            "timeout",
            "dropped",
            "closed",
            "fatal",
        ],
    ),
    (
        KeywordClass::Warning,
        &[
            "warning",
            "warn",
            "retry",
            "reconnect",
            "reconnecting",
            "muted",
            "stopped",
            "shutdown",
            "stale",
        ],
    ),
    (
        KeywordClass::Success,
        &[
            "connected",
            "ready",
            "started",
            "active",
            "switched",
            "reloaded",
            "success",
            "enabled",
            "unmuted",
            "streaming",
            "recording",
            "complete",
        ],
    ),
    (
        KeywordClass::Subject,
        &[
            "obs",
            "scene",
            "profile",
            "collection",
            "audio",
            "input",
            "source",
            "stream",
            "record",
            "config",
            "daemon",
            "server",
            "command",
            "websocket",
        ],
    ),
];

/// Which family `word` belongs to, ignoring case, or `None` for a word no
/// list claims.
fn keyword_class(word: &str) -> Option<KeywordClass> {
    KEYWORDS
        .iter()
        .find(|(_, words)| {
            words
                .iter()
                .any(|candidate| word.eq_ignore_ascii_case(candidate))
        })
        .map(|(class, _)| *class)
}

fn token_style(token: &str, theme: Theme) -> Style {
    let normalized = token.trim_matches(|ch: char| matches!(ch, '.' | ':' | '/'));
    let color = if token.starts_with('/') {
        Some(theme.accent)
    } else if let Some(class) = keyword_class(normalized) {
        Some(class.color(theme))
    } else if token.chars().any(|ch| ch.is_ascii_digit()) {
        Some(theme.info)
    } else {
        None
    };
    color.map_or_else(
        || Style::default().fg(theme.fg),
        |color| Style::default().fg(color).add_modifier(Modifier::BOLD),
    )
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

fn level_label(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Trace => "TRACE",
        LogLevel::Debug => "DEBUG",
        LogLevel::Info => "INFO",
        LogLevel::Warn => "WARN",
        LogLevel::Error => "ERROR",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obs::state::{AudioState, ObsSnapshot, SceneState};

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

    fn span_for<'a>(spans: &'a [Span<'static>], content: &str) -> &'a Span<'static> {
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
    fn resource_matching_respects_word_boundaries() {
        let model = semantic_model();
        let resources = model.resource_index();
        let spans = highlight_message("Mainframe and Sceneography", &model, resources);
        assert_eq!(spans[0].content, "Mainframe");
        assert_eq!(spans[0].style.fg, Some(model.appearance.theme.fg));
        assert!(spans.iter().all(|span| span.content != "Main Scene"));
    }
}
