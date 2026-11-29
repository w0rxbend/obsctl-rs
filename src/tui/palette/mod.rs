//! The command palette's language: the words it accepts, how a line is
//! tokenized and parsed into a `Command`, and what completion offers.

mod arguments;
pub mod command;
pub mod completion;
mod error;
mod parse;
mod tokenizer;
mod vocabulary;

pub use self::error::PaletteParseError;
pub use self::parse::parse;
pub use self::vocabulary::{ArgumentKind, CANONICAL_PALETTE_COMMANDS, argument_kind};

#[cfg(test)]
mod tests {
    use super::arguments::parse_volume_percent;
    use super::parse::parse;
    use super::vocabulary::{
        ArgumentKind, CANONICAL_PALETTE_COMMANDS, PALETTE_COMMANDS, argument_kind,
    };

    use crate::support::validation::MAX_TARGET_TOKEN_LENGTH;
    use crate::tui::palette::command::Command;

    /// A command line that satisfies `spec`: the name followed by as many
    /// plausible arguments as its arity calls for. Derived from the table
    /// rather than written per command, so a new row needs no new case here.
    fn example_input(name: &str, arity: usize) -> String {
        match arity {
            0 => name.to_string(),
            1 => format!("{name} Main"),
            // Only `vol` takes two, and its second argument is a percentage.
            _ => format!("{name} Mic 50"),
        }
    }

    /// Every name the palette offers must be one `parse` accepts. The two used
    /// to be separate lists that had already diverged; the list is now derived
    /// from the parser's own table, and this pins that the derivation holds.
    #[test]
    fn every_canonical_command_parses() {
        for spec in PALETTE_COMMANDS {
            let input = example_input(spec.canonical, spec.arity);
            assert!(
                parse(&input).is_ok(),
                "`{input}` is offered by the palette but rejected by the parser"
            );
        }
    }

    /// The published list is exactly the table's canonical names, in the
    /// table's order. The TUI reads it for completion, so a reordered or
    /// renamed row is a user-visible change.
    #[test]
    fn canonical_commands_match_the_table() {
        let from_table: Vec<&str> = PALETTE_COMMANDS.iter().map(|spec| spec.canonical).collect();
        assert_eq!(CANONICAL_PALETTE_COMMANDS, from_table.as_slice());
    }

    /// An alias is another spelling of the same command, never a different
    /// one. When aliases lived inside `match` patterns nothing could check
    /// that; now they are data and this walks all of them.
    #[test]
    fn every_alias_parses_to_its_canonical_command() {
        for spec in PALETTE_COMMANDS {
            let canonical = parse(&example_input(spec.canonical, spec.arity)).unwrap();
            for alias in spec.aliases {
                let aliased = parse(&example_input(alias, spec.arity)).unwrap();
                assert_eq!(
                    aliased, canonical,
                    "`{alias}` should mean the same as `{}`",
                    spec.canonical
                );
            }
        }
    }

    /// A command that names something in its first argument must have one.
    #[test]
    fn every_command_with_an_argument_has_arity_at_least_one() {
        for spec in PALETTE_COMMANDS {
            if spec.argument != ArgumentKind::None {
                assert!(
                    spec.arity >= 1,
                    "`{}` describes a first argument but takes none",
                    spec.canonical
                );
            }
        }
    }

    /// And the converse: a command that takes no arguments cannot describe one,
    /// or completion would offer a list for a word that accepts nothing.
    #[test]
    fn zero_arity_commands_take_no_argument_kind() {
        for spec in PALETTE_COMMANDS {
            if spec.arity == 0 {
                assert_eq!(
                    spec.argument,
                    ArgumentKind::None,
                    "`{}` takes no arguments but describes one",
                    spec.canonical
                );
            }
        }
    }

    /// Aliases share their command's argument kind, so completion works for
    /// every spelling the parser accepts.
    #[test]
    fn argument_kind_is_found_by_alias_and_case_insensitively() {
        assert_eq!(argument_kind("set-scene"), ArgumentKind::Scene);
        assert_eq!(argument_kind("SET-SCENE"), ArgumentKind::Scene);
        assert_eq!(argument_kind("volume"), ArgumentKind::AudioInput);
        assert_eq!(argument_kind("stream"), ArgumentKind::None);
        // Input completion feeds it is arbitrary, and must never error.
        assert_eq!(argument_kind("frobnicate"), ArgumentKind::None);
        assert_eq!(argument_kind(""), ArgumentKind::None);
        assert_eq!(argument_kind("a\0b"), ArgumentKind::None);
        assert_eq!(
            argument_kind(&"a".repeat(MAX_TARGET_TOKEN_LENGTH + 1)),
            ArgumentKind::None
        );
    }

    /// No duplicates, so a completion menu cannot list the same command twice.
    #[test]
    fn canonical_commands_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for name in CANONICAL_PALETTE_COMMANDS {
            assert!(seen.insert(*name), "duplicate palette command: {name}");
        }
    }

    #[test]
    fn parse_volume_percent_validates_integer_bounds() {
        assert_eq!(parse_volume_percent("42").unwrap(), 42);
        assert_eq!(parse_volume_percent("0").unwrap(), 0);
        assert_eq!(parse_volume_percent("100").unwrap(), 100);
        assert!(parse_volume_percent("101").is_err());
        assert!(parse_volume_percent("-1").is_err());
        assert!(parse_volume_percent("50.5").is_err());
        assert!(parse_volume_percent(" 42").is_err());
        assert!(parse_volume_percent("42 ").is_err());
    }

    /// A scene profile is a set of scene-visibility choices, and `profile` is
    /// the OBS profile: two commands, never one.
    #[test]
    fn scene_profile_commands_are_separate_from_the_obs_profile_command() {
        assert_eq!(
            parse(":scene-profile streaming").unwrap(),
            Command::SetSceneProfile {
                target: "streaming".to_string()
            }
        );
        assert_eq!(
            parse(":set-scene-profile streaming").unwrap(),
            Command::SetSceneProfile {
                target: "streaming".to_string()
            }
        );
        assert_eq!(
            parse(":scene-profile-off").unwrap(),
            Command::ClearSceneProfile
        );
        assert_eq!(
            parse(":scene-profile-clear").unwrap(),
            Command::ClearSceneProfile
        );
        assert_eq!(
            parse(":profile streaming").unwrap(),
            Command::SetProfile {
                target: "streaming".to_string()
            }
        );
        // Switching profiles is not something to do by accident, so neither
        // command guesses at a missing or extra argument.
        assert!(parse(":scene-profile").is_err());
        assert!(parse(":scene-profile-off now").is_err());
    }

    /// Deleting is the third scene-profile verb, and it is deliberately not
    /// reachable by leaving the name off `scene-profile-off`: it needs the name
    /// of the profile to remove, and nothing else can stand in for it.
    #[test]
    fn a_scene_profile_can_be_deleted_by_name_from_the_palette() {
        assert_eq!(
            parse(":scene-profile-delete night").unwrap(),
            Command::DeleteSceneProfile {
                target: "night".to_string()
            }
        );
        assert_eq!(
            parse(":delete-scene-profile night").unwrap(),
            Command::DeleteSceneProfile {
                target: "night".to_string()
            }
        );
        assert!(parse(":scene-profile-delete").is_err());
        assert!(parse(":scene-profile-delete one two").is_err());
    }

    #[test]
    fn parse_accepts_either_palette_prefix() {
        assert_eq!(parse(":help").unwrap(), Command::Help);
        assert_eq!(parse("/help").unwrap(), Command::Help);
        assert_eq!(
            parse(":scene Main").unwrap(),
            Command::SetScene {
                target: "Main".to_string()
            }
        );
        assert!(parse(":").is_err());
    }

    #[test]
    fn parse_simple_commands() {
        assert_eq!(parse("help").unwrap(), Command::Help);
        assert_eq!(parse("/help").unwrap(), Command::Help);
        assert_eq!(parse("quit").unwrap(), Command::Quit);
        assert_eq!(parse("exit").unwrap(), Command::Quit);
        assert_eq!(parse("status").unwrap(), Command::Status);
        assert_eq!(parse("themes").unwrap(), Command::Themes);
        assert_eq!(parse("theme").unwrap(), Command::Themes);
        assert_eq!(parse("settings").unwrap(), Command::Themes);
        assert!(parse("themes extra").is_err());
    }

    #[test]
    fn parse_scene_command() {
        assert_eq!(
            parse("scene main").unwrap(),
            Command::SetScene {
                target: "main".to_string()
            }
        );
        assert_eq!(
            parse(r#"scene "Main Camera""#).unwrap(),
            Command::SetScene {
                target: "Main Camera".to_string()
            }
        );
    }

    #[test]
    fn parse_profile_command() {
        assert_eq!(
            parse("profile Streaming").unwrap(),
            Command::SetProfile {
                target: "Streaming".to_string()
            }
        );
        assert!(parse("profile").is_err());
        assert!(parse("profile a b").is_err());
    }

    #[test]
    fn parse_scene_collection_command() {
        assert_eq!(
            parse("collection Podcast").unwrap(),
            Command::SetSceneCollection {
                target: "Podcast".to_string()
            }
        );
        assert_eq!(
            parse("scene-collection Podcast").unwrap(),
            Command::SetSceneCollection {
                target: "Podcast".to_string()
            }
        );
        assert!(parse("collection").is_err());
        assert!(parse("collection a b").is_err());
    }

    #[test]
    fn parse_rejects_blank_target() {
        assert!(parse("scene").is_err());
        assert!(parse("scene   ").is_err());
        assert!(parse(r#"scene "   ""#).is_err());
    }

    #[test]
    fn parse_rejects_control_characters_in_target() {
        assert!(parse("scene main\tcam").is_err());
    }

    #[test]
    fn parse_rejects_control_characters_in_command_name() {
        assert!(parse("main\0cam").is_err());
    }

    #[test]
    fn parse_rejects_oversize_command_name() {
        let input = format!("{} arg", "a".repeat(MAX_TARGET_TOKEN_LENGTH + 1));
        assert!(parse(&input).is_err());
    }

    #[test]
    fn parse_rejects_oversize_target() {
        let input = format!("scene {}", "a".repeat(MAX_TARGET_TOKEN_LENGTH + 1));
        assert!(parse(&input).is_err());
    }

    #[test]
    fn parse_volume_command() {
        assert_eq!(
            parse("vol mic 70").unwrap(),
            Command::SetVolume {
                target: "mic".to_string(),
                percent: 70
            }
        );
        assert!(parse("vol mic 101").is_err());
        assert!(parse("vol mic abc").is_err());
    }

    #[test]
    fn parse_unterminated_quote() {
        assert!(parse(r#"scene "Main"#).is_err());
    }

    /// Both quote styles name the same scene; the one not open stays literal,
    /// so a name containing a double quote can be written with single quotes.
    #[test]
    fn parse_single_quoted_target() {
        assert_eq!(
            parse(":scene 'Cam 1'").unwrap(),
            Command::SetScene {
                target: "Cam 1".to_string()
            }
        );
        assert_eq!(
            parse("scene 'Cam \"A\"'").unwrap(),
            Command::SetScene {
                target: "Cam \"A\"".to_string()
            }
        );
        // And an escaped quote survives inside single quotes too.
        assert_eq!(
            parse("scene 'Cam \\'1\\''").unwrap(),
            Command::SetScene {
                target: "Cam '1'".to_string()
            }
        );
    }

    /// Unterminated quotes fail in either style.
    #[test]
    fn parse_unterminated_single_quote() {
        assert!(parse("scene 'Main").is_err());
    }

    /// The quoted-percentage rule does not depend on which quote style the
    /// user picked.
    #[test]
    fn parse_volume_rejects_a_single_quoted_percentage() {
        assert!(parse("vol mic '70'").is_err());
    }

    #[test]
    fn parse_unknown_command() {
        assert!(parse("frobnicate").is_err());
    }

    #[test]
    fn parse_empty_command() {
        assert!(parse("").is_err());
        assert!(parse("/").is_err());
    }

    #[test]
    fn parse_escaped_quote_in_name() {
        // A quoted argument with an escaped inner quote
        let result = parse(r#"scene "Main \"Live\" Cam""#).unwrap();
        assert_eq!(
            result,
            Command::SetScene {
                target: r#"Main "Live" Cam"#.to_string()
            }
        );
    }

    #[test]
    fn parse_set_scene_alias() {
        // set-scene is an alias for scene
        assert_eq!(
            parse("set-scene main").unwrap(),
            Command::SetScene {
                target: "main".to_string()
            }
        );
    }

    #[test]
    fn parse_volume_alias() {
        // volume is an alias for vol
        assert_eq!(
            parse("volume mic 50").unwrap(),
            Command::SetVolume {
                target: "mic".to_string(),
                percent: 50
            }
        );
    }

    #[test]
    fn parse_volume_command_rejects_invalid_values() {
        assert!(parse("vol mic 101").is_err());
        assert!(parse("vol mic 50.5").is_err());
        assert!(parse(r#"vol mic "70""#).is_err());
    }

    /// Both of these spell a quoted percentage; they differ only in where the
    /// closing quote sits. Guessing the rule from the raw input line ending in
    /// a quote would accept the second one as `70`.
    #[test]
    fn parse_volume_rejects_a_quoted_percentage_wherever_the_quotes_are() {
        assert!(parse(r#"vol mic "70""#).is_err());
        assert!(parse(r#"vol mic "7"0"#).is_err());
        assert!(parse(r#"vol mic 7"0""#).is_err());
    }

    /// Only the percentage has to be unquoted. A target with spaces in it can
    /// only be written with quotes, so quoting one must stay allowed.
    #[test]
    fn parse_volume_accepts_a_quoted_target() {
        assert_eq!(
            parse(r#"vol "Main Mic" 40"#).unwrap(),
            Command::SetVolume {
                target: "Main Mic".to_string(),
                percent: 40
            }
        );
    }

    #[test]
    fn parse_command_names_case_insensitively() {
        assert_eq!(
            parse("/SCENE Main").unwrap(),
            Command::SetScene {
                target: "Main".to_string()
            }
        );
        assert_eq!(
            parse("MUTE Mic").unwrap(),
            Command::Mute {
                target: "Mic".to_string()
            }
        );
        assert_eq!(
            parse("VoL Mic 50").unwrap(),
            Command::SetVolume {
                target: "Mic".to_string(),
                percent: 50
            }
        );
        assert_eq!(parse("/REC").unwrap(), Command::ToggleRecord);
    }

    #[test]
    fn parse_volume_boundaries() {
        assert!(parse("vol mic 0").is_ok());
        assert!(parse("vol mic 100").is_ok());
        assert!(parse("vol mic 101").is_err());
    }

    #[test]
    fn parse_wrong_arg_count_fails() {
        assert!(parse("scene").is_err());
        assert!(parse("scene a b").is_err());
        assert!(parse("mute").is_err());
        assert!(parse("vol mic").is_err()); // missing percent
        assert!(parse("help extra_arg").is_err());
    }

    #[test]
    fn parse_all_zero_arg_commands() {
        for cmd in &[
            "dump-config",
            "reload-config",
            "server-status",
            "obs-status",
            "validate-config",
            "reconnect",
            "connect",
            "shutdown-server",
        ] {
            assert!(parse(cmd).is_ok(), "command '{cmd}' should parse ok");
        }
    }

    /// The errors are typed now, but the English a user reads is the same
    /// text the parser used to build by hand.
    #[test]
    fn parse_errors_keep_their_english_wording() {
        let message = |input: &str| parse(input).unwrap_err().to_string();
        assert_eq!(
            message("nope"),
            "command parse error: unknown command: nope"
        );
        assert_eq!(
            message("scene"),
            "command parse error: scene expects 1 argument, got 0"
        );
        assert_eq!(
            message(r#"scene "Main"#),
            "command parse error: unterminated quote"
        );
        assert_eq!(
            message("vol Mic 150"),
            "command parse error: volume must be 0-100, got 150"
        );
        assert_eq!(
            message("vol Mic loud"),
            "command parse error: volume must be an integer 0-100, got \"loud\""
        );
        assert_eq!(parse("  "), Err(super::PaletteParseError::Empty));
    }
}
