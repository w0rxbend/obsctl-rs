//! Tinting a log message: resource names by kind, then keywords by class.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use crate::tui::model::{LogResourceKind, ResourceIndex, TuiModel};
use crate::tui::theme::Theme;

pub(super) fn highlight_message(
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
    pub(super) fn color(self, theme: Theme) -> Color {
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
