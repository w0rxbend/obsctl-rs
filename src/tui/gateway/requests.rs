//! Sending one command to the daemon and phrasing the reply, and the checks a
//! target passes before it goes on the wire.

use std::path::Path;

use rust_i18n::t;
use serde_json::Value;

use super::replies::{reply_payload, summarize_json};
use super::session::send_command;
use crate::domain::names::checked_name;
use crate::domain::volume::VolumePercent;
use crate::error::Result;
use crate::ipc::protocol::{CommandPayload, ServerCommand, ServerMessage};

pub(super) fn sanitize_target_arg(value: &str) -> std::result::Result<String, String> {
    checked_name(value).map_err(|error| format!("{error}"))
}

/// How to describe a successful reply that carried no human-readable
/// `message` field.
#[derive(Clone, Copy)]
pub(in crate::tui) enum ReplyStyle {
    /// Commands whose worth is that they succeeded — say so and stop.
    Acknowledge,
    /// Query commands whose worth is in the payload; a bare acknowledgement
    /// would throw away the very thing the user asked for, so render the
    /// payload instead.
    ShowPayload,
}

impl ReplyStyle {
    pub(in crate::tui) async fn send(self, socket_path: &Path, command: ServerCommand) -> String {
        let payload = CommandPayload::simple(command);
        self.format(send_command(socket_path, payload).await)
    }

    /// Turn a daemon reply into the one status line the TUI has room for.
    pub(super) fn format(self, res: Result<ServerMessage>) -> String {
        self.format_with(res, &t!("tui.daemon.ok"))
    }

    /// Same as [`ReplyStyle::format`], but with the caller's own wording for a
    /// success the daemon described with neither a `message` nor a payload.
    pub(super) fn format_with(self, res: Result<ServerMessage>, line: &str) -> String {
        match reply_payload(res) {
            Ok(result) => self.describe_success_with(result.as_ref(), line),
            Err(line) => line,
        }
    }

    pub(super) fn describe_success_with(self, result: Option<&Value>, ok_fallback: &str) -> String {
        result
            .and_then(|v| v.get("message"))
            .and_then(|m| m.as_str())
            .map(str::to_string)
            .or_else(|| match self {
                ReplyStyle::Acknowledge => None,
                ReplyStyle::ShowPayload => result.map(summarize_json),
            })
            .unwrap_or_else(|| ok_fallback.to_string())
    }
}

pub(in crate::tui) async fn send_simple_with_target(
    socket_path: &Path,
    command: ServerCommand,
    target: &str,
) -> String {
    let target = match checked_target(target) {
        Ok(target) => target,
        Err(message) => return message,
    };

    let payload = CommandPayload::with_target(command, &target);
    ReplyStyle::Acknowledge.format(send_command(socket_path, payload).await)
}

/// Validate a target name, returning the status line to show on rejection.
pub(super) fn checked_target(target: &str) -> std::result::Result<String, String> {
    sanitize_target_arg(target)
        .map_err(|error| t!("tui.daemon.invalid_target", error = error).into_owned())
}

/// Validate a volume percentage, returning the message to show on rejection.
///
/// The daemon enforces the same 0-100 range; checking here reports the
/// mistake without spending a round-trip on a payload that cannot be
/// accepted.
pub(super) fn checked_volume(percent: u8) -> std::result::Result<u8, String> {
    if VolumePercent::new(percent).is_none() {
        return Err(t!("tui.daemon.volume_out_of_range").into_owned());
    }
    Ok(percent)
}

pub(in crate::tui) async fn send_set_volume(
    socket_path: &Path,
    target: &str,
    percent: u8,
) -> String {
    let target = match checked_target(target) {
        Ok(target) => target,
        Err(message) => return message,
    };
    let percent = match checked_volume(percent) {
        Ok(percent) => percent,
        Err(error) => return t!("tui.daemon.reply_error", error = error).into_owned(),
    };

    let payload = CommandPayload::set_volume(&target, percent);
    ReplyStyle::Acknowledge.format_with(
        send_command(socket_path, payload).await,
        &t!("tui.daemon.volume_set", percent = percent.to_string()),
    )
}
