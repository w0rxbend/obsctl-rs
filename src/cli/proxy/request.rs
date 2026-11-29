//! Turning a proxy subcommand into the IPC payload the daemon runs.

use super::report::{print_result_fields, print_result_message};
use super::transport::sanitize_target_arg;
use crate::cli::args::Commands;
use crate::domain::volume::VolumePercent;
use crate::error::ObsctlError;
use crate::ipc::protocol::CommandPayload;
use rust_i18n::t;

/// What a CLI subcommand turns into on the IPC wire.
///
/// Three outcomes are possible and the compiler makes the caller handle all
/// three, which is why this is an enum rather than an `Option`: a command to
/// send, arguments that failed validation before anything was sent, and the
/// modes the router runs itself and never proxies.
pub(in crate::cli) enum ProxyRequest {
    /// The payload to send, plus how to render a successful result.
    Send(CommandPayload, fn(&serde_json::Value)),
    /// The arguments did not survive validation, so nothing is sent.
    Invalid(ObsctlError),
    /// Handled locally by `run`; it never reaches the daemon.
    NotProxied,
}

/// Map a CLI subcommand onto the daemon command it stands for.
///
/// This replaces a layer of sixteen one-line `ProxyCtx` methods that this same
/// match used to call — each of which only re-stated the name mapping the match
/// already performs. Adding a proxy command now means three edits (the clap
/// `Commands` variant, an arm here, and the `ipc::protocol::ServerCommand`
/// variant) instead of four.
///
/// Argument validation happens here, before a connection is opened, so a bad
/// target or an out-of-range percentage never becomes a request.
pub(in crate::cli) fn proxy_payload(cmd: &Commands) -> ProxyRequest {
    use crate::ipc::protocol::ServerCommand;

    /// Validate a target name, then build whatever payload `make` derives
    /// from it.
    pub(in crate::cli) fn send_with_target(
        target: &str,
        make: impl FnOnce(&str) -> CommandPayload,
    ) -> ProxyRequest {
        match sanitize_target_arg(target) {
            Ok(target) => ProxyRequest::Send(make(&target), print_result_message),
            Err(error) => ProxyRequest::Invalid(error),
        }
    }

    /// Validate a target name, then build a payload that carries it.
    pub(in crate::cli) fn with_target(command: ServerCommand, target: &str) -> ProxyRequest {
        send_with_target(target, |target| {
            CommandPayload::with_target(command, target)
        })
    }

    /// Build a payload with no arguments.
    pub(in crate::cli) fn simple(command: ServerCommand) -> ProxyRequest {
        ProxyRequest::Send(CommandPayload::simple(command), print_result_message)
    }

    /// Ask the daemon which scene profiles are configured and which is active.
    ///
    /// Two subcommands reach it — `scene-profiles`, and `scene-profile` with
    /// nothing else on the line — so it is written once here.
    pub(in crate::cli) fn list_scene_profiles() -> ProxyRequest {
        ProxyRequest::Send(
            CommandPayload::simple(ServerCommand::ListSceneProfiles),
            print_result_fields,
        )
    }

    match cmd {
        Commands::Status => ProxyRequest::Send(
            CommandPayload::simple(ServerCommand::GetSnapshot),
            print_result_fields,
        ),
        Commands::ObsStatus => simple(ServerCommand::GetObsStatus),
        Commands::ServerStatus => simple(ServerCommand::GetServerStatus),
        Commands::Reconnect => simple(ServerCommand::ReconnectObs),
        Commands::ShutdownServer => simple(ServerCommand::ShutdownServer),
        Commands::DumpConfig => simple(ServerCommand::DumpConfig),
        Commands::ReloadConfig => simple(ServerCommand::ReloadConfig),
        Commands::ToggleStream => simple(ServerCommand::ToggleStream),
        Commands::ToggleRecord => simple(ServerCommand::ToggleRecord),
        Commands::Scene { target } => with_target(ServerCommand::SetScene, target),
        Commands::Profile { target } => with_target(ServerCommand::SetProfile, target),
        Commands::Collection { target } => with_target(ServerCommand::SetSceneCollection, target),
        Commands::Mute { target } => with_target(ServerCommand::Mute, target),
        Commands::Unmute { target } => with_target(ServerCommand::Unmute, target),
        Commands::ToggleMute { target } => with_target(ServerCommand::ToggleMute, target),
        // One subcommand, four daemon commands. clap has already guaranteed
        // that at most one of the name, `--off` and `--delete` is present, so
        // these branches are alternatives rather than a precedence order, and
        // the remaining case — nothing given at all — is the read-only one.
        //
        // Activate, clear and delete are three distinct daemon commands rather
        // than one command with a special target, because a blank target is
        // rejected by name validation before it could ever mean "clear".
        Commands::SceneProfile {
            target,
            off,
            delete,
        } => {
            if let Some(target) = target {
                with_target(ServerCommand::SetSceneProfile, target)
            } else if let Some(name) = delete {
                with_target(ServerCommand::DeleteSceneProfile, name)
            } else if *off {
                simple(ServerCommand::ClearSceneProfile)
            } else {
                list_scene_profiles()
            }
        }
        Commands::SceneProfiles => list_scene_profiles(),
        Commands::Vol { target, percent } => {
            // clap already limits this argument to 0..=100, but
            // `CommandPayload::set_volume` is reachable from tests and from any
            // future caller, so the range is checked here as well rather than
            // being trusted to the parser.
            if VolumePercent::new(*percent).is_none() {
                return ProxyRequest::Invalid(ObsctlError::CommandParseError(
                    t!("cli.proxy.percent_out_of_range").into_owned(),
                ));
            }
            send_with_target(target, |target| {
                CommandPayload::set_volume(target, *percent)
            })
        }
        // Listed rather than caught by a wildcard: these are the modes the
        // router handles itself before it gets here, so a newly added
        // subcommand fails to compile until it is routed somewhere, instead of
        // silently reaching users as "unsupported command".
        Commands::Init
        | Commands::ValidateConfig
        | Commands::Server { .. }
        | Commands::Tui
        | Commands::Service { .. } => ProxyRequest::NotProxied,
    }
}
