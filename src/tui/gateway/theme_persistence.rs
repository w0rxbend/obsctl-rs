//! Asking the daemon to save the theme picked in the settings view.

use std::path::Path;

use rust_i18n::t;

use super::replies::reply_payload;
use super::session::send_command;
use crate::ipc::protocol::CommandPayload;

/// Ask the daemon to write `ui.theme`. The TUI never touches the config file:
/// a failure is a status line, and the theme already chosen stays on screen.
pub(in crate::tui) async fn persist_theme_choice(socket_path: &Path, theme_id: &str) -> String {
    let payload = CommandPayload::set_ui_theme(theme_id);
    match reply_payload(send_command(socket_path, payload).await) {
        Ok(_) => t!("tui.actions.theme_set", theme = theme_id).into_owned(),
        Err(line) => line,
    }
}
