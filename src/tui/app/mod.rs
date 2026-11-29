//! The TUI process: terminal setup, the splash, then the event loop until
//! the user quits.

mod event_loop;
mod frame_scheduler;
mod options;
mod splash;
mod tasks;
mod terminal;

pub use options::*;

use std::io::stdout;
use std::path::Path;

use crossterm::event::EventStream;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use self::event_loop::run_loop;
use self::splash::run_splash;
use self::terminal::TerminalGuard;
use crate::error::Result;

pub async fn run(socket_path: &Path, options: TuiOptions) -> Result<i32> {
    let _terminal_guard = TerminalGuard::acquire(options.mouse)?;

    let backend = CrosstermBackend::new(stdout());
    let mut terminal = Terminal::new(backend)?;

    {
        let mut splash_events = EventStream::new();
        run_splash(
            &mut terminal,
            &mut splash_events,
            options.theme,
            options.show_icons,
            options.advanced_ui,
        )
        .await?;
    }

    run_loop(&mut terminal, socket_path, &options).await
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::tui::model::DEFAULT_PALETTE_PREFIX;

    use super::*;
    use crate::config::model::{Config, CustomThemeConfig};

    #[test]
    fn from_config_defaults_match_option_defaults() {
        let options = TuiOptions::from_config(&Config::default(), None);
        let defaults = TuiOptions::default();
        assert_eq!(options.refresh_ms, defaults.refresh_ms);
        assert_eq!(options.show_icons, defaults.show_icons);
        assert_eq!(options.advanced_ui, defaults.advanced_ui);
        assert_eq!(options.mouse, defaults.mouse);
        assert_eq!(options.palette_prefix, defaults.palette_prefix);
        assert_eq!(options.config_path, None);
    }

    #[test]
    fn from_config_resolves_custom_theme_palette() {
        let mut config = Config::default();
        config.ui.theme = "custom".to_string();
        config.ui.custom_theme = Some(CustomThemeConfig {
            accent: Some("#abcdef".to_string()),
            ..Default::default()
        });
        let options = TuiOptions::from_config(&config, None);
        assert_eq!(
            options.theme.accent,
            ratatui::style::Color::Rgb(0xab, 0xcd, 0xef)
        );
    }

    #[test]
    fn from_config_falls_back_on_unsupported_palette_prefix() {
        for value in ["x", "", ":x"] {
            let mut config = Config::default();
            config.ui.command_palette_prefix = value.to_string();
            let expected = if value == ":x" {
                ':'
            } else {
                DEFAULT_PALETTE_PREFIX
            };
            assert_eq!(
                TuiOptions::from_config(&config, None).palette_prefix,
                expected,
                "prefix {value:?}"
            );
        }
    }

    #[test]
    fn from_config_carries_refresh_interval_and_path() {
        let mut config = Config::default();
        config.ui.refresh_interval_ms = 1234;
        let path = PathBuf::from("/tmp/obsctl-test-config.yml");
        let options = TuiOptions::from_config(&config, Some(path.clone()));
        assert_eq!(options.refresh_ms, 1234);
        assert_eq!(options.config_path, Some(path));
    }

    #[test]
    fn an_unknown_theme_id_is_reported_and_known_ones_are_not() {
        let mut config = Config::default();
        config.ui.theme = "no-such-theme".to_string();
        let options = TuiOptions::from_config(&config, None);
        assert_eq!(options.unknown_theme.as_deref(), Some("no-such-theme"));
        assert_eq!(options.theme, crate::tui::theme::Theme::default_theme());

        for known in ["nord", "NORD", "default", "custom"] {
            config.ui.theme = known.to_string();
            assert_eq!(
                TuiOptions::from_config(&config, None).unknown_theme,
                None,
                "{known}"
            );
        }
    }
}
