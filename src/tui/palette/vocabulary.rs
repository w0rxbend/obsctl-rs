//! The palette's command words: their spellings, aliases and what their first
//! argument names.

use super::arguments::{build_set_volume, target_of};
use super::command::Command;
use super::error::{PaletteParseError, ParseResult};
use super::tokenizer::Token;
use crate::domain::names::normalized_name;
use crate::error::ObsctlError;

/// What the first argument of a palette command names, so that completion can
/// offer the right list without keeping its own copy of the command spellings.
///
/// Only the *first* argument is described: `vol` takes two, but the second is a
/// percentage, which there is nothing to complete against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgumentKind {
    /// The command takes no completable argument.
    None,
    /// An OBS scene.
    Scene,
    /// An OBS profile.
    Profile,
    /// An obsctl scene profile — a saved set of scene-visibility choices, which
    /// is a different thing from the OBS profile above even though the daemon
    /// publishes both in the same snapshot.
    SceneProfile,
    /// An OBS scene collection.
    SceneCollection,
    /// An audio input.
    AudioInput,
}

/// One word of the palette's vocabulary: what it is called, what else it
/// answers to, how many arguments it takes, and what it builds.
///
/// The alternative — and what this replaced — was a `match` on the command
/// name with the alternative spellings written into the arm patterns and the
/// argument count repeated in every arm. Because the alias list only existed
/// inside those patterns, nothing could read it: the completion menu and the
/// `:help` text each kept their own copy of the vocabulary, and all three had
/// drifted apart. Here the vocabulary is data, so the list the palette offers
/// is derived from it rather than maintained beside it.
///
/// This mirrors the `CommandSpec` table `crate::ipc::protocol` uses for the
/// IPC command names, deliberately: the two are the same kind of thing seen
/// from two sides.
pub(super) struct PaletteCommandSpec {
    /// The spelling shown in menus and used in error messages.
    pub(super) canonical: &'static str,
    /// Other spellings accepted for the same command. Not offered by
    /// completion — see [`CANONICAL_PALETTE_COMMANDS`].
    pub(super) aliases: &'static [&'static str],
    /// How many arguments follow the command name. Checked once, in [`parse`],
    /// before `build` runs, so `build` can index its arguments directly.
    pub(super) arity: usize,
    /// What the first argument names, if anything, so completion can offer the
    /// matching list. See [`ArgumentKind`].
    pub(super) argument: ArgumentKind,
    /// Turns the already-counted arguments into a [`Command`].
    pub(super) build: fn(&[Token]) -> ParseResult<Command>,
}

/// Every command the palette understands, in the order the completion menu
/// offers them.
pub(super) const PALETTE_COMMANDS: &[PaletteCommandSpec] = &[
    PaletteCommandSpec {
        canonical: "help",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::Help),
    },
    PaletteCommandSpec {
        canonical: "themes",
        aliases: &["theme", "settings"],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::Themes),
    },
    PaletteCommandSpec {
        canonical: "scene",
        aliases: &["set-scene"],
        arity: 1,
        argument: ArgumentKind::Scene,
        build: |args| {
            Ok(Command::SetScene {
                target: target_of(args)?,
            })
        },
    },
    PaletteCommandSpec {
        canonical: "profile",
        aliases: &["set-profile"],
        arity: 1,
        argument: ArgumentKind::Profile,
        build: |args| {
            Ok(Command::SetProfile {
                target: target_of(args)?,
            })
        },
    },
    PaletteCommandSpec {
        canonical: "collection",
        aliases: &["set-collection", "scene-collection"],
        arity: 1,
        argument: ArgumentKind::SceneCollection,
        build: |args| {
            Ok(Command::SetSceneCollection {
                target: target_of(args)?,
            })
        },
    },
    PaletteCommandSpec {
        canonical: "scene-profile",
        aliases: &["set-scene-profile"],
        arity: 1,
        argument: ArgumentKind::SceneProfile,
        build: |args| {
            Ok(Command::SetSceneProfile {
                target: target_of(args)?,
            })
        },
    },
    PaletteCommandSpec {
        canonical: "scene-profile-off",
        aliases: &["scene-profile-clear"],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::ClearSceneProfile),
    },
    // Removing a scene profile is its own word rather than a flag on
    // `scene-profile`, because the palette has no flags: every command here is
    // a name followed by a fixed number of arguments.
    PaletteCommandSpec {
        canonical: "scene-profile-delete",
        aliases: &["delete-scene-profile"],
        arity: 1,
        argument: ArgumentKind::SceneProfile,
        build: |args| {
            Ok(Command::DeleteSceneProfile {
                target: target_of(args)?,
            })
        },
    },
    PaletteCommandSpec {
        canonical: "mute",
        aliases: &[],
        arity: 1,
        argument: ArgumentKind::AudioInput,
        build: |args| {
            Ok(Command::Mute {
                target: target_of(args)?,
            })
        },
    },
    PaletteCommandSpec {
        canonical: "unmute",
        aliases: &[],
        arity: 1,
        argument: ArgumentKind::AudioInput,
        build: |args| {
            Ok(Command::Unmute {
                target: target_of(args)?,
            })
        },
    },
    PaletteCommandSpec {
        canonical: "toggle-mute",
        aliases: &[],
        arity: 1,
        argument: ArgumentKind::AudioInput,
        build: |args| {
            Ok(Command::ToggleMute {
                target: target_of(args)?,
            })
        },
    },
    PaletteCommandSpec {
        canonical: "vol",
        aliases: &["volume"],
        arity: 2,
        argument: ArgumentKind::AudioInput,
        build: build_set_volume,
    },
    PaletteCommandSpec {
        canonical: "stream",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::ToggleStream),
    },
    PaletteCommandSpec {
        canonical: "rec",
        aliases: &["record"],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::ToggleRecord),
    },
    PaletteCommandSpec {
        canonical: "status",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::Status),
    },
    PaletteCommandSpec {
        canonical: "obs-status",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::ObsStatus),
    },
    PaletteCommandSpec {
        canonical: "server-status",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::ServerStatus),
    },
    PaletteCommandSpec {
        canonical: "reload-config",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::ReloadConfig),
    },
    PaletteCommandSpec {
        canonical: "dump-config",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::DumpConfig),
    },
    PaletteCommandSpec {
        canonical: "validate-config",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::ValidateConfig),
    },
    PaletteCommandSpec {
        canonical: "reconnect",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::Reconnect),
    },
    PaletteCommandSpec {
        canonical: "connect",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::Connect),
    },
    PaletteCommandSpec {
        canonical: "shutdown-server",
        aliases: &[],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::ShutdownServer),
    },
    PaletteCommandSpec {
        canonical: "quit",
        aliases: &["exit"],
        arity: 0,
        argument: ArgumentKind::None,
        build: |_| Ok(Command::Quit),
    },
];

const PALETTE_COMMAND_COUNT: usize = PALETTE_COMMANDS.len();

/// Copies the canonical spelling out of every row of [`PALETTE_COMMANDS`].
///
/// Written as a `const fn` with an index loop because iterators are not
/// available in a constant, and the list has to be a constant: it is published
/// as [`CANONICAL_PALETTE_COMMANDS`] and read by the TUI at startup.
const fn canonical_names() -> [&'static str; PALETTE_COMMAND_COUNT] {
    let mut names = [""; PALETTE_COMMAND_COUNT];
    let mut index = 0;
    while index < PALETTE_COMMAND_COUNT {
        names[index] = PALETTE_COMMANDS[index].canonical;
        index += 1;
    }
    names
}

const CANONICAL_NAMES: [&str; PALETTE_COMMAND_COUNT] = canonical_names();

/// Every command the palette offers, in the canonical spelling.
///
/// Derived from [`PALETTE_COMMANDS`] rather than written out, because three
/// copies of this vocabulary had already drifted apart: the completion list,
/// the `:help` text, and the parser itself. `connect` and `shutdown-server`
/// are real commands that neither of the other two mentioned, so users had no
/// way to discover them.
///
/// Aliases (`set-scene`, `theme`, `settings`, `volume`, `record`, `exit`) are
/// deliberately absent. They stay accepted by [`parse`]; listing them as well
/// would double the length of every completion menu without offering anything
/// new.
pub const CANONICAL_PALETTE_COMMANDS: &[&str] = &CANONICAL_NAMES;

/// The row of [`PALETTE_COMMANDS`] that `name` spells, whether it spells the
/// canonical name or one of the aliases. `name` is expected to be lowercase.
pub(super) fn find_spec(name: &str) -> Option<&'static PaletteCommandSpec> {
    PALETTE_COMMANDS
        .iter()
        .find(|spec| spec.canonical == name || spec.aliases.contains(&name))
}

/// What the first argument of `name` names, for completion.
///
/// Deliberately does not go through `normalize_command_name`: that one
/// validates and returns an error for oversize or control-character input,
/// while this is fed raw keystrokes and must simply say "nothing to complete".
pub fn argument_kind(name: &str) -> ArgumentKind {
    find_spec(&name.to_ascii_lowercase()).map_or(ArgumentKind::None, |spec| spec.argument)
}

pub(super) fn normalize_command_name(value: &str) -> ParseResult<String> {
    normalized_name(value).map_err(|error| {
        PaletteParseError::from(ObsctlError::CommandParseError(format!("command {error}")))
    })
}
