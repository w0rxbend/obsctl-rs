//! Tinting a log message: resource names by kind, then keywords by class.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use crate::tui::model::{LogResourceKind, ResourceIndex, TuiModel};
use crate::tui::theme::Theme;

pub(super) fn highlight_message<'a>(
    message: &'a str,
    model: &TuiModel,
    resources: &ResourceIndex,
) -> Vec<Span<'a>> {
    let theme = model.appearance.theme;
    let mut spans = Vec::new();
    let mut cursor = 0;
    while cursor < message.len() {
        let rest = &message[cursor..];
        let (len, style) = next_styled(rest, theme, resources);
        debug_assert!(len > 0);
        spans.push(Span::styled(&rest[..len], style));
        cursor += len;
    }
    spans
}

fn next_styled(rest: &str, theme: Theme, resources: &ResourceIndex) -> (usize, Style) {
    if let Some(styled) = non_plain(rest, theme, resources) {
        return styled;
    }
    plain_run(rest, theme, resources)
}

fn non_plain(rest: &str, theme: Theme, resources: &ResourceIndex) -> Option<(usize, Style)> {
    if let Some((len, kind)) = matched_resource(rest, resources) {
        return Some((len, resource_style(kind, theme)));
    }
    if let Some(styled) = quoted_span(rest, theme, resources) {
        return Some(styled);
    }
    if let Some(len) = arrow_len(rest) {
        return Some((
            len,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ));
    }
    token_len(rest).map(|len| (len, token_style(&rest[..len], theme)))
}

fn matched_resource(rest: &str, resources: &ResourceIndex) -> Option<(usize, LogResourceKind)> {
    let first = *rest.as_bytes().first()?;
    resources
        .candidates(first)
        .find(|(name, _)| resource_matches(rest, name))
        .map(|(name, kind)| (name.len(), *kind))
}

fn quoted_span(rest: &str, theme: Theme, resources: &ResourceIndex) -> Option<(usize, Style)> {
    let delimiter = rest.chars().next()?;
    if !matches!(delimiter, '\'' | '"' | '`') {
        return None;
    }
    let delimiter_len = delimiter.len_utf8();
    let len = rest[delimiter_len..]
        .find(delimiter)
        .map(|offset| delimiter_len + offset + delimiter_len)
        .unwrap_or(rest.len());
    let quoted = &rest[..len];
    let inner = quoted
        .strip_prefix(delimiter)
        .and_then(|value| value.strip_suffix(delimiter));
    let style = inner
        .and_then(|value| exact_resource_kind(value, resources))
        .map(|kind| resource_style(kind, theme))
        .unwrap_or_else(|| {
            Style::default()
                .fg(theme.accent_alt)
                .add_modifier(Modifier::ITALIC)
        });
    Some((len, style))
}

fn arrow_len(rest: &str) -> Option<usize> {
    (rest.starts_with("->") || rest.starts_with("=>")).then_some(2)
}

fn token_len(rest: &str) -> Option<usize> {
    let ch = rest.chars().next()?;
    if !is_token_char(ch) {
        return None;
    }
    Some(
        rest.char_indices()
            .find(|(_, candidate)| !is_token_char(*candidate))
            .map(|(index, _)| index)
            .unwrap_or(rest.len()),
    )
}

fn plain_run(rest: &str, theme: Theme, resources: &ResourceIndex) -> (usize, Style) {
    let mut end = 0;
    for (index, ch) in rest.char_indices() {
        if index > 0 && non_plain(&rest[index..], theme, resources).is_some() {
            break;
        }
        end = index + ch.len_utf8();
    }
    (end, Style::default().fg(theme.fg))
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
    let first = *candidate.as_bytes().first()?;
    resources
        .candidates(first)
        .find(|(name, _)| candidate.eq_ignore_ascii_case(name))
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
/// predicate functions and an `else if` ladder calling them: adding a word means
/// editing one row, and the order the classes are tried is the order of the
/// rows, right where the words live.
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
