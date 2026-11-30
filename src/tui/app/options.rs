//! What the TUI is started with: refresh rate, appearance and config path.

use std::path::PathBuf;

use crate::tui::model::DEFAULT_PALETTE_PREFIX;
use crate::tui::theme::Theme;

/// Everything the TUI needs from the config to start up. Bundled rather than
/// passed positionally because the list only grows.
#[derive(Debug, Clone)]
pub struct TuiOptions {
    pub refresh_ms: u64,
    pub theme: Theme,
    pub show_icons: bool,
    pub advanced_ui: bool,
    /// Whether to put the terminal into mouse-reporting mode. Off leaves the
    /// terminal's own click-to-select working (see `ui.mouse`).
    pub mouse: bool,
    /// Character the command line opens with (`ui.command_palette_prefix`).
    pub palette_prefix: char,
    /// The file this TUI was started from. The TUI does not write it; a theme
    /// change is the `set_ui_theme` command.
    pub config_path: Option<PathBuf>,
    /// The configured `ui.theme` when it names no theme, so the TUI can say
    /// so once instead of silently drawing with the default.
    pub unknown_theme: Option<String>,
}

impl TuiOptions {
    /// Translate the `ui` section of an already-loaded config into the TUI's
    /// appearance and input options: refresh interval, built-in theme id or
    /// the `ui.custom_theme` palette, icons, mouse, command-palette prefix.
    ///
    /// A plain transformation with no I/O: the caller has already read the
    /// file once and reported any problem, and passes in the path it used.
    /// Reading the file again here would add another read of the same file in
    /// one launch, with a failure handled in a way that could disagree with
    /// what the rest of the launch had decided.
    pub fn from_config(
        config: &crate::config::model::Config,
        config_path: Option<PathBuf>,
    ) -> Self {
        Self {
            refresh_ms: config.ui.refresh_interval_ms,
            theme: Theme::resolve(&config.ui.theme, config.ui.custom_theme.as_ref()),
            show_icons: config.ui.show_icons,
            advanced_ui: config.ui.advanced_ui,
            mouse: config.ui.mouse,
            palette_prefix: crate::config::ui::palette_prefix_or_default(
                &config.ui.command_palette_prefix,
            ),
            config_path,
            unknown_theme: unknown_theme_id(&config.ui.theme),
        }
    }
}

/// `id`, when it is neither the custom theme nor a built-in one.
fn unknown_theme_id(id: &str) -> Option<String> {
    let known = id.eq_ignore_ascii_case(crate::tui::theme::CUSTOM_ID) || Theme::by_id(id).is_some();
    (!known).then(|| id.to_string())
}

impl Default for TuiOptions {
    fn default() -> Self {
        Self {
            refresh_ms: 250,
            theme: Theme::default_theme(),
            show_icons: true,
            advanced_ui: true,
            mouse: true,
            palette_prefix: DEFAULT_PALETTE_PREFIX,
            config_path: None,
            unknown_theme: None,
        }
    }
}
