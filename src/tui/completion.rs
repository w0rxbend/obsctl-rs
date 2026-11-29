use crate::domain::parser::{self, ArgumentKind, CANONICAL_PALETTE_COMMANDS, PALETTE_PREFIXES};

/// Split a leading palette prefix off `input`, if it has one.
fn split_prefix(input: &str) -> (&str, &str) {
    match input.chars().next() {
        Some(c) if PALETTE_PREFIXES.contains(&c) => input.split_at(c.len_utf8()),
        _ => ("", input),
    }
}

fn sort_candidates(candidates: &mut Vec<String>, prefix: &str) {
    let prefix_lower = prefix.to_ascii_lowercase();
    candidates.sort_by_cached_key(|candidate| {
        let candidate_lower = candidate.to_ascii_lowercase();
        (
            candidate_lower != prefix_lower,
            candidate_lower,
            candidate.clone(),
        )
    });
    candidates.dedup();
}

/// The names a palette argument can complete to, as the model knows them.
pub struct CompletionSource<'a> {
    /// Each scene's OBS name and its configured alias, if any.
    pub scenes: Vec<(&'a str, Option<&'a str>)>,
    /// Each audio input's OBS name and its configured alias, if any.
    pub audio: Vec<(&'a str, Option<&'a str>)>,
    pub profiles: &'a [String],
    pub collections: &'a [String],
    /// obsctl scene profiles, which the daemon publishes in the same snapshot
    /// as the OBS profiles and which are a different thing.
    pub scene_profiles: Vec<String>,
}

pub fn compute(input: &str, source: &CompletionSource) -> Vec<String> {
    let (prefix, body) = split_prefix(input);

    // No space yet means the user is still naming the command; once there is
    // one, the word before it picks which pool of arguments to complete from.
    match body.split_once(' ') {
        None => complete_command(prefix, body, input),
        Some((typed_cmd, raw_arg_prefix)) => {
            complete_argument(prefix, typed_cmd, raw_arg_prefix, source)
        }
    }
}

/// Complete the command word itself, e.g. `/sc` -> `/scene`.
///
/// `input` is the full raw text including the palette prefix: candidates are
/// `{prefix}{cmd}`, so the exact-match sort has to compare against the raw
/// input, not the prefix-stripped `body`.
fn complete_command(prefix: &str, body: &str, input: &str) -> Vec<String> {
    let lower = body.to_ascii_lowercase();
    let mut matches: Vec<String> = CANONICAL_PALETTE_COMMANDS
        .iter()
        .filter(|cmd| cmd.starts_with(lower.as_str()))
        .map(|cmd| format!("{prefix}{cmd}"))
        .collect();
    sort_candidates(&mut matches, input);
    matches
}

/// Complete the argument after a command word, e.g. `/scene m` -> `/scene main`.
fn complete_argument(
    prefix: &str,
    typed_cmd: &str,
    raw_arg_prefix: &str,
    source: &CompletionSource,
) -> Vec<String> {
    let typed_cmd = typed_cmd.trim_end();
    // Candidates echo back exactly what the user typed, prefix and casing
    // included; only the lookup key is normalized.
    let cmd = format!("{prefix}{typed_cmd}");
    let cmd_key = typed_cmd.to_ascii_lowercase();
    let arg_prefix = raw_arg_prefix.trim_start();
    // A typed opening quote is punctuation, not part of the name being
    // filtered: `:scene "C` is still completing `C`.
    let filter = arg_prefix.strip_prefix(['"', '\'']).unwrap_or(arg_prefix);
    let arg_lower = filter.to_ascii_lowercase();

    // Each arm answers only "what could the user be naming here?"; the
    // filtering, sorting, and re-attaching of the command word are the same
    // for all of them and happen once, below.
    let pool: Vec<String> = match parser::argument_kind(&cmd_key) {
        ArgumentKind::Scene => source
            .scenes
            .iter()
            .flat_map(|&(name, alias)| name_and_alias(name, alias))
            .collect(),
        ArgumentKind::Profile => source.profiles.to_vec(),
        ArgumentKind::SceneProfile => source.scene_profiles.clone(),
        ArgumentKind::SceneCollection => source.collections.to_vec(),
        ArgumentKind::AudioInput => source
            .audio
            .iter()
            .flat_map(|&(name, alias)| name_and_alias(name, alias))
            .collect(),
        ArgumentKind::None => return vec![],
    };

    let mut candidates: Vec<String> = pool
        .into_iter()
        .filter(|n| n.to_ascii_lowercase().starts_with(arg_lower.as_str()))
        .collect();
    sort_candidates(&mut candidates, filter);
    candidates
        .into_iter()
        .map(|c| format!("{cmd} {}", quote_argument(&c)))
        .collect()
}

/// A candidate is written back into the command line verbatim (Tab and the
/// arrow keys replace the input with it), so a name containing a space or a
/// quote has to arrive quoted: `:scene Cam 1` parses as two arguments and
/// fails, while `:scene "Cam 1"` names the scene. Inner quotes and
/// backslashes are escaped the way the parser's tokenizer reads them.
fn quote_argument(name: &str) -> String {
    if name
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'))
    {
        let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        name.to_string()
    }
}

/// Both spellings the user may type for one target: the name OBS uses, and
/// the alias the config gave it, if any.
fn name_and_alias(name: &str, alias: Option<&str>) -> Vec<String> {
    let mut names = vec![name.to_string()];
    if let Some(alias) = alias {
        names.push(alias.to_string());
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::test_support::{aliased_audio, aliased_scene};
    use crate::{
        obs::state::{AudioState, ObsSnapshot, SceneState},
        tui::model::TuiModel,
    };

    fn make_model(scenes: Vec<SceneState>, audio: Vec<AudioState>) -> TuiModel {
        let mut model = TuiModel::default();
        model.set_snapshot(ObsSnapshot {
            scenes,
            audio_inputs: audio,
            ..Default::default()
        });
        model
    }

    /// Three commands start with `sc`, and all three are offered.
    #[test]
    fn command_prefix_no_space() {
        let model = make_model(vec![], vec![]);
        let result = compute("/sc", &model.completion_source());
        assert_eq!(
            result,
            vec![
                "/scene".to_string(),
                "/scene-profile".to_string(),
                "/scene-profile-delete".to_string(),
                "/scene-profile-off".to_string(),
            ]
        );
    }

    #[test]
    fn candidates_keep_whichever_palette_prefix_was_typed() {
        let model = make_model(vec![aliased_scene("main", None)], vec![]);
        assert_eq!(
            compute(":sc", &model.completion_source()),
            vec![
                ":scene".to_string(),
                ":scene-profile".to_string(),
                ":scene-profile-delete".to_string(),
                ":scene-profile-off".to_string(),
            ]
        );
        assert_eq!(
            compute(":scene m", &model.completion_source()),
            vec![":scene main".to_string()]
        );
        // No prefix at all is still completed, unprefixed.
        assert_eq!(
            compute("sc", &model.completion_source()),
            vec![
                "scene".to_string(),
                "scene-profile".to_string(),
                "scene-profile-delete".to_string(),
                "scene-profile-off".to_string(),
            ]
        );
    }

    #[test]
    fn help_command_prefix() {
        let model = make_model(vec![], vec![]);
        let result = compute("/h", &model.completion_source());
        assert_eq!(result, vec!["/help".to_string()]);
    }

    #[test]
    fn status_exact_prefix() {
        let model = make_model(vec![], vec![]);
        let result = compute("/status", &model.completion_source());
        assert_eq!(result, vec!["/status".to_string()]);
    }

    #[test]
    fn exact_command_match_sorts_before_other_prefix_matches() {
        let model = make_model(vec![], vec![]);
        let result = compute("/REC", &model.completion_source());
        assert_eq!(result, vec!["/rec".to_string(), "/reconnect".to_string()]);
    }

    #[test]
    fn scene_arg_filter() {
        let model = make_model(
            vec![
                aliased_scene("main", None),
                aliased_scene("media", Some("m2")),
                aliased_scene("overlay", None),
            ],
            vec![],
        );
        let result = compute("/scene m", &model.completion_source());
        assert!(result.contains(&"/scene main".to_string()));
        assert!(result.contains(&"/scene media".to_string()));
        assert!(result.contains(&"/scene m2".to_string()));
        assert!(!result.iter().any(|s| s.contains("overlay")));
    }

    #[test]
    fn profile_arg_filter() {
        let mut model = make_model(vec![], vec![]);
        model.set_snapshot(ObsSnapshot {
            profiles: vec!["Default".to_string(), "Streaming".to_string()],
            ..Default::default()
        });
        let result = compute("/profile S", &model.completion_source());
        assert!(result.contains(&"/profile Streaming".to_string()));
        assert!(!result.iter().any(|s| s.contains("Default")));
    }

    #[test]
    fn collection_arg_filter() {
        let mut model = make_model(vec![], vec![]);
        model.set_snapshot(ObsSnapshot {
            scene_collections: vec!["Podcast".to_string(), "Gaming".to_string()],
            ..Default::default()
        });
        let result = compute("/collection G", &model.completion_source());
        assert!(result.contains(&"/collection Gaming".to_string()));
        assert!(!result.iter().any(|s| s.contains("Podcast")));
    }

    #[test]
    fn scene_arg_command_match_is_case_insensitive_and_preserves_typed_command() {
        let model = make_model(
            vec![
                aliased_scene("main", None),
                aliased_scene("media", Some("m2")),
            ],
            vec![],
        );
        let result = compute("/SCENE m", &model.completion_source());
        assert!(result.contains(&"/SCENE main".to_string()));
        assert!(result.contains(&"/SCENE media".to_string()));
        assert!(result.contains(&"/SCENE m2".to_string()));
        assert!(result.iter().all(|s| s.starts_with("/SCENE ")));
    }

    #[test]
    fn set_scene_alias_arg_filter_preserves_typed_command() {
        let model = make_model(
            vec![
                aliased_scene("main", None),
                aliased_scene("media", Some("m2")),
            ],
            vec![],
        );
        let result = compute("/set-scene m", &model.completion_source());
        assert!(result.contains(&"/set-scene main".to_string()));
        assert!(result.contains(&"/set-scene media".to_string()));
        assert!(result.contains(&"/set-scene m2".to_string()));
        assert!(result.iter().all(|s| s.starts_with("/set-scene ")));
    }

    #[test]
    fn mute_arg_filter() {
        let model = make_model(
            vec![],
            vec![
                aliased_audio("mic", None),
                aliased_audio("music", Some("m-bg")),
                aliased_audio("desktop", None),
            ],
        );
        let result = compute("/mute m", &model.completion_source());
        assert!(result.contains(&"/mute mic".to_string()));
        assert!(result.contains(&"/mute music".to_string()));
        assert!(result.contains(&"/mute m-bg".to_string()));
        assert!(!result.iter().any(|s| s.contains("desktop")));
    }

    #[test]
    fn audio_arg_command_match_is_case_insensitive_and_preserves_typed_command() {
        let model = make_model(
            vec![],
            vec![aliased_audio("mic", None), aliased_audio("Mic Aux", None)],
        );
        let result = compute("/MUTE mic", &model.completion_source());
        assert_eq!(
            result,
            // The spaced name arrives quoted: cycled into the input line
            // verbatim, `Mic Aux` bare would parse as two arguments.
            vec!["/MUTE mic".to_string(), "/MUTE \"Mic Aux\"".to_string()]
        );
    }

    #[test]
    fn volume_alias_arg_filter_preserves_typed_command() {
        let model = make_model(
            vec![],
            vec![aliased_audio("mic", None), aliased_audio("Mic Aux", None)],
        );
        let result = compute("/volume mic", &model.completion_source());
        assert_eq!(
            result,
            vec!["/volume mic".to_string(), "/volume \"Mic Aux\"".to_string()]
        );
    }

    #[test]
    fn exact_arg_match_sorts_before_other_prefix_matches() {
        let model = make_model(
            vec![],
            vec![
                aliased_audio("Mic Aux", None),
                aliased_audio("mIc", None),
                aliased_audio("music", None),
            ],
        );
        let result = compute("/mute mic", &model.completion_source());
        assert_eq!(
            result,
            vec!["/mute mIc".to_string(), "/mute \"Mic Aux\"".to_string()]
        );
    }

    /// Argument completion follows the parser's alias table, so every spelling
    /// the parser accepts offers the same list. `set-collection` used to offer
    /// nothing because the completion menu kept its own copy of the aliases.
    #[test]
    fn aliases_complete_the_same_argument_list_as_their_canonical_command() {
        let mut model = make_model(vec![], vec![]);
        model.set_snapshot(ObsSnapshot {
            scene_collections: vec!["Podcast".to_string(), "Gaming".to_string()],
            ..Default::default()
        });
        assert_eq!(
            compute("/set-collection G", &model.completion_source()),
            vec!["/set-collection Gaming".to_string()]
        );
    }

    #[test]
    fn unknown_cmd_with_arg_returns_empty() {
        let model = make_model(vec![], vec![]);
        let result = compute("/stream something", &model.completion_source());
        assert!(result.is_empty());
    }

    /// A name with a space completes quoted, because the candidate replaces
    /// the input line verbatim when cycled to — bare, it would parse as two
    /// arguments and the command would fail.
    #[test]
    fn spaced_names_complete_quoted() {
        let model = make_model(
            vec![aliased_scene("Cam 1", None), aliased_scene("Main", None)],
            vec![],
        );
        assert_eq!(
            compute(":scene C", &model.completion_source()),
            vec![":scene \"Cam 1\"".to_string()]
        );
    }

    /// A typed opening quote is punctuation: it neither filters anything out
    /// nor survives into the candidate.
    #[test]
    fn a_typed_quote_still_filters_by_the_name() {
        let model = make_model(
            vec![aliased_scene("Cam 1", None), aliased_scene("Main", None)],
            vec![],
        );
        assert_eq!(
            compute(":scene \"C", &model.completion_source()),
            vec![":scene \"Cam 1\"".to_string()]
        );
        assert_eq!(
            compute(":scene 'C", &model.completion_source()),
            vec![":scene \"Cam 1\"".to_string()]
        );
    }

    /// Every candidate the palette offers must be a command line the parser
    /// accepts — a completion that fails to parse is how `:scene Cam 1` used
    /// to reach the daemon as an arity error.
    #[test]
    fn every_offered_completion_parses() {
        let model = make_model(
            vec![
                aliased_scene("Cam 1", None),
                aliased_scene("Cam \"A\"", None),
            ],
            vec![aliased_audio("Mic Aux", None)],
        );
        for input in [":scene ", ":mute "] {
            for candidate in compute(input, &model.completion_source()) {
                assert!(
                    parser::parse(&candidate).is_ok(),
                    "offered completion `{candidate}` does not parse"
                );
            }
        }
    }

    /// Names that need quoting are escaped the way the tokenizer reads them
    /// back: a quote and a backslash round-trip through the parser.
    #[test]
    fn quoted_candidates_escape_inner_quotes_and_backslashes() {
        let model = make_model(vec![aliased_scene("Cam \"A\"", None)], vec![]);
        let candidates = compute(":scene ", &model.completion_source());
        assert_eq!(candidates, vec![":scene \"Cam \\\"A\\\"\"".to_string()]);
        assert_eq!(
            parser::parse(&candidates[0]).unwrap(),
            crate::domain::command::Command::SetScene {
                target: "Cam \"A\"".to_string()
            }
        );
    }
}
