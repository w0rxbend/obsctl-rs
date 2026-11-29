//! The theme picker's cursor and the theme to restore on cancel.

use crate::tui::theme::Theme;

/// The settings view's list cursor, plus the theme that was active when the
/// picker opened. `origin` is `Some` exactly while the picker is open.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct ThemePicker {
    /// Index into `theme::ALL`.
    pub(crate) cursor: usize,
    /// Restored on Esc without confirming a new choice
    /// (live-preview-then-cancel, btop-style).
    pub(crate) origin: Option<Theme>,
}
