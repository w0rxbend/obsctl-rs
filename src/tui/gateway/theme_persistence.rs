//! Saving the theme picked in the settings view to the config file.

use std::path::Path;

use rust_i18n::t;

use crate::config::{loader, writer};

/// Best-effort write of the chosen theme id into `ui.theme` in the config
/// file, preserving every other setting. Failures are reported to the
/// palette result line but never block applying the theme in-memory.
pub(in crate::tui) async fn persist_theme_choice(
    config_path: Option<&Path>,
    theme_id: &str,
) -> String {
    let Some(path) = config_path else {
        return t!("tui.actions.theme_applied_no_config").into_owned();
    };
    let mut config = match loader::load_or_default(path) {
        Ok(config) => config,
        Err(e) => return t!("tui.actions.theme_applied_read_failed", error = e).into_owned(),
    };
    config.ui.theme = theme_id.to_string();
    match writer::write_atomic(&config, path) {
        Ok(()) => t!("tui.actions.theme_set", theme = theme_id).into_owned(),
        Err(e) => t!("tui.actions.theme_applied_save_failed", error = e).into_owned(),
    }
}
