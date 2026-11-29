//! How the TUI draws itself: the theme and the two rendering switches.

use crate::tui::anim::AnimClock;
use crate::tui::theme::Theme;

/// The user's appearance choices, from `ui.*` in the config and the theme
/// picker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppearancePrefs {
    /// Active color theme, chosen via config or the settings view.
    pub theme: Theme,
    /// Whether rich Unicode icons/emoji are enabled. When false, widgets use
    /// compact ASCII fallbacks for restricted terminals.
    pub show_icons: bool,
    /// Whether rich borders, Unicode charts, gradients, and terminal art are
    /// enabled. False selects the simplified ASCII-safe rendering path.
    pub advanced_ui: bool,
}

impl Default for AppearancePrefs {
    fn default() -> Self {
        Self {
            theme: Theme::default_theme(),
            show_icons: true,
            advanced_ui: true,
        }
    }
}

impl AppearancePrefs {
    /// Whether the rich rendering path is on: icons *and* advanced UI.
    pub fn rich_ui(&self) -> bool {
        self.show_icons && self.advanced_ui
    }
}

/// What a widget needs to draw in the current style: the user's choices and
/// the animation clock. Cheap to copy; the model hands one out per frame, so
/// the shared presentation helpers never see the rest of the model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Appearance {
    pub prefs: AppearancePrefs,
    pub anim: AnimClock,
}

impl Appearance {
    /// Whether the rich rendering path is on: icons *and* advanced UI.
    pub fn rich_ui(&self) -> bool {
        self.prefs.rich_ui()
    }

    /// `rich` on the rich rendering path, `ascii` otherwise.
    pub fn symbol(&self, rich: &'static str, ascii: &'static str) -> &'static str {
        if self.rich_ui() { rich } else { ascii }
    }
}
