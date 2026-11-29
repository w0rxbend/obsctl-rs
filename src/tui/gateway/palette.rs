//! Running a line typed into the command palette.

use std::path::Path;

use rust_i18n::t;

use super::requests::{ReplyStyle, checked_volume, sanitize_target_arg};
use super::scene_profiles::{activate_scene_profile, clear_scene_profile};
use super::session::send_command;
use crate::ipc::protocol::{CommandPayload, ServerCommand};
use crate::tui::palette;
use crate::tui::palette::command::Command;

/// The `:help` one-liner, built from the same list the completion menu uses so
/// the two cannot come to disagree about what exists.
fn help_line() -> String {
    let commands: Vec<String> = palette::CANONICAL_PALETTE_COMMANDS
        .iter()
        .map(|name| format!(":{name}"))
        .collect();
    t!("tui.daemon.help_line", commands = commands.join(" ")).into_owned()
}

/// What the event loop should do about a command typed into the palette.
///
/// Two of these used to be signalled by returning the literal strings "quit"
/// and "themes" for the caller to compare against — in the same return value
/// that otherwise carries the daemon's own reply text. A daemon message of
/// exactly "quit" therefore ended the user's session. Distinct variants make
/// the instruction and the text impossible to confuse.
pub(in crate::tui) enum PaletteOutcome {
    /// Leave the TUI.
    Quit,
    /// Switch to the settings view.
    OpenSettings,
    /// Show this on the status line.
    Status(String),
}

pub(in crate::tui) async fn dispatch_palette_command(
    socket_path: &Path,
    input: &str,
) -> PaletteOutcome {
    let command = match palette::parse(input) {
        Ok(command) => command,
        Err(e) => {
            return PaletteOutcome::Status(t!("tui.daemon.reply_error", error = e).into_owned());
        }
    };

    match command {
        Command::Quit => PaletteOutcome::Quit,
        Command::Themes => PaletteOutcome::OpenSettings,
        Command::Help => PaletteOutcome::Status(help_line()),
        // The two scene-profile commands are answered with the TUI's own
        // sentence rather than the daemon's `message`, so that switching a
        // profile on from the command line says how many scenes it hides —
        // exactly what the picker's `a` reports for the same event. Routing
        // them through the generic path below would throw the reply's `hidden`
        // count and its `warnings` away.
        Command::SetSceneProfile { target } => {
            PaletteOutcome::Status(activate_scene_profile(socket_path, &target).await)
        }
        Command::ClearSceneProfile => {
            PaletteOutcome::Status(clear_scene_profile(socket_path).await)
        }
        command => {
            let payload = match command_to_payload(command) {
                Ok(payload) => payload,
                Err(error) => {
                    return PaletteOutcome::Status(
                        t!("tui.daemon.reply_error", error = error).into_owned(),
                    );
                }
            };
            PaletteOutcome::Status(
                ReplyStyle::Acknowledge.format(send_command(socket_path, payload).await),
            )
        }
    }
}

/// Turn a parsed palette command into the IPC payload that carries it.
///
/// Built through `CommandPayload`'s constructors rather than by writing the
/// `{"target": ...}` envelopes out by hand — seven of them, in a file that
/// already used the constructors correctly two functions further down, and
/// beside a CLI that uses them throughout. Hand-written wire payloads are how
/// a key gets misspelled in one command and not the others.
pub(super) fn command_to_payload(cmd: Command) -> std::result::Result<CommandPayload, String> {
    let with_target = |command, target: String| {
        sanitize_target_arg(&target).map(|target| CommandPayload::with_target(command, &target))
    };

    match cmd {
        Command::Status => Ok(CommandPayload::simple(ServerCommand::GetSnapshot)),
        Command::ServerStatus => Ok(CommandPayload::simple(ServerCommand::GetServerStatus)),
        Command::ObsStatus => Ok(CommandPayload::simple(ServerCommand::GetObsStatus)),
        Command::ValidateConfig => Ok(CommandPayload::simple(ServerCommand::ValidateConfig)),
        Command::Reconnect | Command::Connect => {
            Ok(CommandPayload::simple(ServerCommand::ReconnectObs))
        }
        Command::ShutdownServer => Ok(CommandPayload::simple(ServerCommand::ShutdownServer)),
        Command::DumpConfig => Ok(CommandPayload::simple(ServerCommand::DumpConfig)),
        Command::ReloadConfig => Ok(CommandPayload::simple(ServerCommand::ReloadConfig)),
        Command::ToggleStream => Ok(CommandPayload::simple(ServerCommand::ToggleStream)),
        Command::ToggleRecord => Ok(CommandPayload::simple(ServerCommand::ToggleRecord)),

        Command::SetScene { target } => with_target(ServerCommand::SetScene, target),
        Command::SetProfile { target } => with_target(ServerCommand::SetProfile, target),
        Command::SetSceneCollection { target } => {
            with_target(ServerCommand::SetSceneCollection, target)
        }
        Command::SetSceneProfile { target } => with_target(ServerCommand::SetSceneProfile, target),
        Command::ClearSceneProfile => Ok(CommandPayload::simple(ServerCommand::ClearSceneProfile)),
        Command::DeleteSceneProfile { target } => {
            with_target(ServerCommand::DeleteSceneProfile, target)
        }
        Command::Mute { target } => with_target(ServerCommand::Mute, target),
        Command::Unmute { target } => with_target(ServerCommand::Unmute, target),
        Command::ToggleMute { target } => with_target(ServerCommand::ToggleMute, target),

        Command::SetVolume { target, percent } => {
            // Checked before the target so an out-of-range percentage is
            // reported as such even when the target is also wrong.
            let percent = checked_volume(percent)?;
            let target = sanitize_target_arg(&target)?;
            Ok(CommandPayload::set_volume(&target, percent))
        }

        // `dispatch_palette_command` acts on these itself and never reaches
        // here. An `Err` rather than a panic: a future caller that does reach
        // it gets a status line, not a dead TUI.
        Command::Help | Command::Quit | Command::Themes => {
            Err(t!("tui.daemon.not_a_daemon_command").into_owned())
        }
    }
}
