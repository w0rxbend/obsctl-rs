//! Saving the theme picked in the settings view to the config file.

use std::path::Path;

use rust_i18n::t;

use crate::config::store::{self, EditError};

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
    // Locked read-modify-write on a blocking thread: the event loop keeps
    // drawing while the file is read, rewritten and fsynced.
    let (path, id) = (path.to_path_buf(), theme_id.to_string());
    let outcome = tokio::task::spawn_blocking(move || {
        store::edit_config_file(&path, |config| config.ui.theme = id)
    })
    .await;
    match outcome {
        Ok(Ok(_)) => t!("tui.actions.theme_set", theme = theme_id).into_owned(),
        Ok(Err(EditError::Read(e))) => {
            t!("tui.actions.theme_applied_read_failed", error = e).into_owned()
        }
        Ok(Err(EditError::Write(e))) => {
            t!("tui.actions.theme_applied_save_failed", error = e).into_owned()
        }
        Err(e) => t!("tui.actions.theme_applied_save_failed", error = e).into_owned(),
    }
}
