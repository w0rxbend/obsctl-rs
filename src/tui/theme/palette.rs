//! The colours one theme is made of.

use ratatui::style::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub id: &'static str,
    pub label: &'static str,
    /// Base terminal background, painted behind the whole UI.
    pub bg: Color,
    /// App name / primary brand accent.
    pub accent: Color,
    /// Secondary accent (links, alt highlights).
    pub accent_alt: Color,
    /// Default body text.
    pub fg: Color,
    /// Secondary / dimmed text.
    pub muted: Color,
    /// Unfocused panel border.
    pub border: Color,
    /// Focused panel border.
    pub border_focus: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub info: Color,
    /// Selected-row background/foreground.
    pub highlight_bg: Color,
    pub highlight_fg: Color,
}
