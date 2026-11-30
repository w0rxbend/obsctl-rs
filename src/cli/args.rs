use crate::runtime::logger::LogFilterLevel;
use crate::support::fs;
use crate::support::validation::trim_and_validate_path_token;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "obsctl", version, about = "OBS Studio local controller")]
pub struct Cli {
    #[arg(long, global = true, value_parser = non_blank_path, help = "Config file path")]
    pub config: Option<PathBuf>,

    #[arg(
        long,
        global = true,
        value_name = "LEVEL",
        value_parser = parse_log_level,
        help = "Log level: trace|debug|info|warn|error"
    )]
    pub log_level: Option<LogFilterLevel>,

    #[arg(
        short = 'v',
        long,
        global = true,
        help = "Enable debug logging (shorthand for --log-level debug)"
    )]
    pub verbose: bool,

    // Global so `obsctl --force init` parses. Only `init` reads it.
    // Every other command accepts the flag and ignores it.
    #[arg(long, global = true, help = "Overwrite an existing config (init only)")]
    pub force: bool,

    // Global so `obsctl --json <proxy>` parses. Only proxy commands read it.
    #[arg(
        long,
        global = true,
        help = "JSON envelope for proxy commands; other commands ignore it"
    )]
    pub json: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    Init,
    ValidateConfig,
    Server {
        #[arg(long)]
        headless: bool,
    },
    Tui,
    Status,
    ObsStatus,
    ServerStatus,
    Reconnect,
    ShutdownServer,
    // Targets are not checked in clap. A bad one would otherwise exit 2, the
    // config-error code. `checked_target` classifies it as a command-parse
    // error (exit 5) after parse, for every command that carries a target.
    Scene {
        target: String,
    },
    Profile {
        target: String,
    },
    #[command(alias = "scene-collection")]
    Collection {
        target: String,
    },
    Mute {
        target: String,
    },
    Unmute {
        target: String,
    },
    ToggleMute {
        target: String,
    },
    #[command(alias = "volume")]
    Vol {
        target: String,
        #[arg(value_parser = clap::value_parser!(u8).range(0..=100))]
        percent: u8,
    },
    // Work with obsctl scene profiles — named sets of scene-visibility choices.
    //
    // Four forms, one for each thing a user can want:
    //
    //   obsctl scene-profile                 report which one is active
    //   obsctl scene-profile streaming       activate "streaming"
    //   obsctl scene-profile --off           stop filtering (alias: --clear)
    //   obsctl scene-profile --delete night  remove "night" from the config
    //
    // The bare form only reports. It is the most natural spelling of the
    // question "which profile is on?", so it must not destroy the answer:
    // switching off needs the explicit `--off`. Reporting state must never
    // change it.
    //
    // `--off` and `--delete` are flags rather than reserved positional values
    // ("none", "off", ...) because any sentinel could also be a real scene
    // profile name, and a user is entitled to create one.
    //
    // The three are mutually exclusive at the clap level (see
    // `conflicts_with_all` below), so `--off --delete X` is refused before the
    // router ever sees it and the router does not have to invent a precedence
    // rule for a combination that has no sensible meaning.
    //
    // These are plain comments rather than doc comments because clap would turn
    // a doc comment into help text, and help text is a user-facing string that
    // cannot go through `rust_i18n::t!` from an attribute — the locale is not
    // chosen until after the command line has been parsed. No other subcommand
    // carries one.
    SceneProfile {
        #[arg(conflicts_with_all = ["off", "delete"])]
        target: Option<String>,
        #[arg(long, visible_alias = "clear", conflicts_with = "delete")]
        off: bool,
        #[arg(long, value_name = "NAME")]
        delete: Option<String>,
    },
    // List the configured scene profiles and which one is active.
    SceneProfiles,
    DumpConfig,
    ReloadConfig,
    #[command(alias = "stream")]
    ToggleStream,
    #[command(alias = "record")]
    ToggleRecord,
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
}

#[derive(Subcommand, Debug)]
pub enum ServiceAction {
    Install,
    Uninstall,
    Status,
    Start,
    Stop,
    Restart,
}

pub(crate) fn parse_log_level(value: &str) -> Result<LogFilterLevel, String> {
    value.parse()
}

fn non_blank_path(value: &str) -> Result<PathBuf, String> {
    let trimmed =
        trim_and_validate_path_token(value).map_err(|error| format!("config path {error}"))?;
    let path = PathBuf::from(&trimmed);
    if !path.is_absolute() {
        return Err("config path must be an absolute path".to_string());
    }
    if fs::has_path_traversal(std::path::Path::new(&trimmed)) {
        return Err("config path must not include traversal components".to_string());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_blank_path_rejects_empty_or_whitespace() {
        assert!(non_blank_path("   ").is_err());
        assert!(non_blank_path("").is_err());
    }

    #[test]
    fn non_blank_path_rejects_relative_path() {
        assert!(non_blank_path("relative/config.yml").is_err());
    }

    #[test]
    fn non_blank_path_rejects_traversal() {
        assert!(non_blank_path("/tmp/../obsctl.yml").is_err());
    }

    #[test]
    fn non_blank_path_preserves_trimmed_path() {
        assert_eq!(
            non_blank_path("  /tmp/obsctl.yml  ").unwrap(),
            PathBuf::from("/tmp/obsctl.yml")
        );
    }

    #[test]
    fn valid_log_level_normalizes_and_rejects_bad_values() {
        assert_eq!(parse_log_level(" TrAcE ").unwrap(), LogFilterLevel::Trace);
        assert!(parse_log_level("verbose").is_err());
    }

    #[test]
    fn non_blank_path_rejects_control_characters() {
        assert!(non_blank_path("/tmp/\nobsctl.yml").is_err());
        assert!(non_blank_path("/tmp/\tobsctl.yml").is_err());
    }

    #[test]
    fn parse_log_level_rejects_excessive_length() {
        let value = "trace".repeat(100);
        assert!(parse_log_level(&value).is_err());
    }
}
