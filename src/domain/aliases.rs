use std::collections::HashSet;

use super::errors::{DomainError, Result};
use super::names::{ResourceKind, checked_target, normalized_name};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasEntry {
    pub name: String,
    pub alias: Option<String>,
    pub shortcut: Option<String>,
    /// Left out of the dashboard's list, so it has no row number. Names,
    /// aliases and shortcuts still reach it.
    pub hidden: bool,
}

/// The comparison form of an alias, shortcut, or OBS name stored on an entry.
///
/// A value that fails the name rules here is config text (`InvalidAlias`),
/// not a command the user mistyped. The user's own target is checked with
/// [`checked_target`] instead.
fn normalized_token(value: &str) -> Result<String> {
    normalized_name(value)
        .map_err(|error| DomainError::InvalidAlias(format!("alias or shortcut {error}")))
}

/// The comparison form of an alias or shortcut read out of the config file.
///
/// Same rule as [`normalized_token`]; only the message differs, because here
/// the caller knows whether the offending value sits under `scenes:` or under
/// `audio.inputs:` and saying so is what lets the user find it.
pub fn normalize_alias_or_shortcut(value: &str, kind: ResourceKind) -> Result<String> {
    normalized_name(value).map_err(|error| {
        DomainError::InvalidAlias(format!("{} aliases/shortcuts {error}", kind.label()))
    })
}

/// Refuse a set of entries in which two of them answer to the same alias, or
/// to the same shortcut.
///
/// Values are compared in their normalized form, so ` mAIN ` and `main` are
/// the same alias. Shortcuts are compared that way too: `M` and `m` may mean
/// different things when *resolving* a target, but two entries claiming them
/// as shortcuts is still close enough to be a config mistake.
///
/// This lives next to [`resolve`] because it is the same rule seen from the
/// other side. `resolve` refuses to guess between two entries a target could
/// equally have meant and reports `AliasAmbiguous`; checking
/// uniqueness when a config is loaded or rewritten is what keeps a user from
/// ever reaching that error. Config validation and the dump-config merge both
/// call this one function, so a correction to the check reaches both.
pub fn ensure_unique_aliases_and_shortcuts<'a>(
    kind: ResourceKind,
    entries: impl Iterator<Item = (Option<&'a str>, Option<&'a str>)>,
) -> Result<()> {
    let label = kind.label();
    let mut aliases: HashSet<String> = HashSet::new();
    let mut shortcuts: HashSet<String> = HashSet::new();

    for (alias, shortcut) in entries {
        if let Some(alias) = alias
            && !aliases.insert(normalize_alias_or_shortcut(alias, kind)?)
        {
            return Err(DomainError::InvalidAlias(format!(
                "duplicate {label} alias: '{alias}'"
            )));
        }
        if let Some(shortcut) = shortcut
            && !shortcuts.insert(normalize_alias_or_shortcut(shortcut, kind)?)
        {
            return Err(DomainError::InvalidAlias(format!(
                "duplicate {label} shortcut: '{shortcut}'"
            )));
        }
    }

    Ok(())
}

/// Which spelling of an entry an exact match is tried against, in order: a
/// shortcut is the most deliberate thing a user can type, an alias next, and
/// the OBS name last.
const EXACT_MATCH_ORDER: [fn(&AliasEntry) -> Option<&str>; 3] = [
    |entry| entry.shortcut.as_deref(),
    |entry| entry.alias.as_deref(),
    |entry| Some(entry.name.as_str()),
];

/// The spellings a case-insensitive match may use, in order.
///
/// Shortcuts are deliberately absent. They are single keystrokes whose whole
/// point is to be distinct, so `m` and `M` are allowed to mean two different
/// things; folding their case would quietly merge them.
const CASE_INSENSITIVE_MATCH_ORDER: [fn(&AliasEntry) -> Option<&str>; 2] = [
    |entry| entry.alias.as_deref(),
    |entry| Some(entry.name.as_str()),
];

/// Work out which entry the user meant by `target`.
///
/// Matching runs in two rounds. First an exact, case-sensitive pass over
/// shortcuts, then aliases, then OBS names: an exact hit is unambiguous by
/// definition and wins immediately, which is what lets a one-letter shortcut
/// beat some other entry whose name happens to differ only in case.
///
/// Only if nothing matched exactly does a case-insensitive round run, over
/// aliases and then OBS names. There a second match is a genuine ambiguity and
/// is reported rather than guessed at.
///
/// The caller supplies `kind` because which "not found" error a miss reports
/// ([`ResourceKind::not_found`](super::names::ResourceKind::not_found)) is the
/// only thing that differs between resolving a scene and an audio input.
pub fn resolve<'a>(
    target: &str,
    entries: &'a [AliasEntry],
    kind: ResourceKind,
) -> Result<&'a AliasEntry> {
    // Validated up front, before any match is attempted, so that a target
    // containing control characters is rejected even when some entry would
    // have matched it exactly. A target the user typed is a command they
    // mistyped (`CommandParse`, exit 5). `InvalidAlias` is only for alias
    // and shortcut text stored in the config, which is `CONFIG_INVALID`.
    let trimmed_target = checked_target(target)?;
    let normalized_target = trimmed_target.to_ascii_lowercase();

    for read in EXACT_MATCH_ORDER {
        if let Some(entry) = entries
            .iter()
            .find(|entry| read(entry) == Some(trimmed_target.as_str()))
        {
            return Ok(entry);
        }
    }

    for read in CASE_INSENSITIVE_MATCH_ORDER {
        if let Some(entry) =
            unique_case_insensitive_match(entries, read, &normalized_target, target)?
        {
            return Ok(entry);
        }
    }

    // A bare number names a row: the dashboard numbers its visible scenes from
    // 1, and `:scene 2` (or `:scene 02`) is how a user answers that numbering,
    // so hidden scenes are not counted. It runs last, so a scene literally
    // named `2` still wins by name, and it is scenes-only — the audio matrix
    // numbers nothing, so an index there would point at a strip the user
    // cannot see counted.
    if kind == ResourceKind::Scene
        && !trimmed_target.is_empty()
        && trimmed_target.chars().all(|c| c.is_ascii_digit())
        && let Ok(index) = trimmed_target.parse::<usize>()
        && index >= 1
        && let Some(entry) = entries.iter().filter(|e| !e.hidden).nth(index - 1)
    {
        return Ok(entry);
    }

    Err(kind.not_found(target.to_string()))
}

/// The one entry whose `read` spelling equals `normalized_target` ignoring
/// case, or `None` if there is no such entry.
///
/// More than one is an error rather than a pick: two entries the user could
/// equally have meant is a config mistake, and silently choosing the first
/// would act on the wrong scene or mute the wrong microphone.
fn unique_case_insensitive_match<'a>(
    entries: &'a [AliasEntry],
    read: fn(&AliasEntry) -> Option<&str>,
    normalized_target: &str,
    raw_target: &str,
) -> Result<Option<&'a AliasEntry>> {
    let mut matched: Option<&AliasEntry> = None;

    for entry in entries {
        let Some(value) = read(entry) else { continue };
        if normalized_token(value)? != normalized_target {
            continue;
        }
        if matched.is_some() {
            return Err(DomainError::AliasAmbiguous(raw_target.to_string()));
        }
        matched = Some(entry);
    }

    Ok(matched)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, alias: Option<&str>, shortcut: Option<&str>) -> AliasEntry {
        AliasEntry {
            name: name.to_string(),
            alias: alias.map(String::from),
            shortcut: shortcut.map(String::from),
            hidden: false,
        }
    }

    #[test]
    fn exact_shortcut_wins() {
        let entries = vec![entry("Main Scene", Some("main"), Some("m"))];
        assert_eq!(
            resolve("m", &entries, ResourceKind::Scene).unwrap(),
            &entries[0]
        );
    }

    #[test]
    fn exact_alias_wins() {
        let entries = vec![entry("Main Scene", Some("main"), None)];
        assert_eq!(
            resolve("main", &entries, ResourceKind::Scene).unwrap(),
            &entries[0]
        );
    }

    #[test]
    fn exact_obs_name() {
        let entries = vec![entry("Main Scene", None, None)];
        assert_eq!(
            resolve("Main Scene", &entries, ResourceKind::Scene).unwrap(),
            &entries[0]
        );
    }

    #[test]
    fn case_insensitive_alias_match() {
        let entries = vec![entry("Main Scene", Some("MainCam"), None)];
        assert_eq!(
            resolve("maincam", &entries, ResourceKind::Scene).unwrap(),
            &entries[0]
        );
    }

    #[test]
    fn case_insensitive_obs_name_match() {
        let entries = vec![entry("Main Scene", None, None)];
        assert_eq!(
            resolve("main scene", &entries, ResourceKind::Scene).unwrap(),
            &entries[0]
        );
    }

    #[test]
    fn not_found() {
        let entries = vec![entry("Main Scene", None, None)];
        assert!(matches!(
            resolve("Other", &entries, ResourceKind::Scene),
            Err(DomainError::SceneNotFound(_))
        ));
    }

    /// The dashboard numbers its scene list from 1, and `:scene 2` answers
    /// that numbering directly.
    #[test]
    fn a_bare_number_names_the_row() {
        let entries = vec![
            entry("Main", None, None),
            entry("Cam 1", None, None),
            entry("BRB", None, None),
        ];
        assert_eq!(
            resolve("1", &entries, ResourceKind::Scene).unwrap(),
            &entries[0]
        );
        assert_eq!(
            resolve("2", &entries, ResourceKind::Scene).unwrap(),
            &entries[1]
        );
        // Leading zeros are the same row, spelled the way the list pads them.
        assert_eq!(
            resolve("03", &entries, ResourceKind::Scene).unwrap(),
            &entries[2]
        );
    }

    #[test]
    fn an_out_of_range_row_number_is_not_found() {
        let entries = vec![entry("Main", None, None)];
        assert!(matches!(
            resolve("2", &entries, ResourceKind::Scene),
            Err(DomainError::SceneNotFound(_))
        ));
        assert!(matches!(
            resolve("0", &entries, ResourceKind::Scene),
            Err(DomainError::SceneNotFound(_))
        ));
    }

    /// A scene literally named `2` is still reachable: exact name matching
    /// runs before the row-number fallback.
    #[test]
    fn a_numeric_scene_name_wins_over_the_row_number() {
        // "2" is row 1, so an index-first resolver would return `Other`.
        let entries = vec![entry("2", None, None), entry("Other", None, None)];
        assert_eq!(
            resolve("2", &entries, ResourceKind::Scene).unwrap(),
            &entries[0]
        );
    }

    /// The audio matrix numbers nothing, so an index there must not silently
    /// point at an uncounted strip.
    #[test]
    fn row_numbers_are_scenes_only() {
        let entries = vec![entry("Mic", None, None)];
        assert!(matches!(
            resolve("1", &entries, ResourceKind::AudioInput),
            Err(DomainError::AudioInputNotFound(_))
        ));
    }

    #[test]
    fn ambiguous_alias_fails() {
        // Neither alias matches exactly (case-sensitive), but both match case-insensitively.
        let entries = vec![
            entry("Scene A", Some("CAM"), None),
            entry("Scene B", Some("Cam"), None),
        ];
        assert!(matches!(
            resolve("cam", &entries, ResourceKind::Scene),
            Err(DomainError::AliasAmbiguous(_))
        ));
    }

    #[test]
    fn resolve_allows_target_whitespace_trimming_for_exact_match_fallback() {
        let entries = vec![entry("Main Scene", Some(" main "), None)];
        assert_eq!(
            resolve("main", &entries, ResourceKind::Scene).unwrap(),
            &entries[0]
        );
    }

    #[test]
    fn resolve_case_insensitive_match_uses_trimmed_alias() {
        let entries = vec![entry("Main Scene", Some("MainCam"), None)];
        assert_eq!(
            resolve(" maincam ", &entries, ResourceKind::Scene).unwrap(),
            &entries[0]
        );
    }

    /// A target the user typed is a command they mistyped, not a bad line in
    /// the config. `InvalidAlias` stays reserved for alias and shortcut text
    /// the file itself contains, which maps to `CONFIG_INVALID` (exit 2).
    #[test]
    fn resolve_rejects_target_with_control_characters() {
        let entries = vec![entry("Main Scene", Some("main"), None)];
        let error = resolve("main\t", &entries, ResourceKind::Scene).unwrap_err();
        assert!(
            matches!(error, DomainError::CommandParse(_)),
            "a typed target is a command-parse error, not a config error: {error}"
        );
        let public = crate::error::ObsctlError::from(error);
        assert_eq!(public.exit_code(), 5);
        assert_eq!(
            crate::error::public_error_code(&public),
            crate::ipc::protocol::PublicErrorCode::CommandParseError
        );
    }

    #[test]
    fn reject_alias_with_control_character() {
        assert!(matches!(
            normalize_alias_or_shortcut("bad\talias", ResourceKind::Scene),
            Err(DomainError::InvalidAlias(_))
        ));
    }

    #[test]
    fn reject_alias_with_excessive_length() {
        let value = "a".repeat(crate::support::validation::MAX_TARGET_TOKEN_LENGTH + 1);
        assert!(matches!(
            normalize_alias_or_shortcut(&value, ResourceKind::Scene),
            Err(DomainError::InvalidAlias(_))
        ));
    }

    #[test]
    fn audio_not_found_returns_audio_error() {
        let entries: Vec<AliasEntry> = vec![];
        assert!(matches!(
            resolve("Mic", &entries, ResourceKind::AudioInput),
            Err(DomainError::AudioInputNotFound(_))
        ));
    }

    /// Shortcuts are single keystrokes chosen to be distinct, so `m` and `M`
    /// are allowed to mean two different things. Only aliases and OBS names
    /// are matched ignoring case.
    #[test]
    fn shortcut_matching_is_case_sensitive() {
        let entries = vec![entry("Main Scene", None, Some("m"))];
        assert!(matches!(
            resolve("M", &entries, ResourceKind::Scene),
            Err(DomainError::SceneNotFound(_))
        ));
        assert_eq!(
            resolve("m", &entries, ResourceKind::Scene).unwrap(),
            &entries[0]
        );
    }

    /// Two entries differing only in case are a config mistake, and the error
    /// has to quote what the user actually typed for them to find it.
    #[test]
    fn ambiguous_error_reports_the_target_as_typed() {
        let entries = vec![
            entry("Scene A", Some("CAM"), None),
            entry("Scene B", Some("Cam"), None),
        ];
        match resolve(" cAm ", &entries, ResourceKind::Scene).err() {
            Some(DomainError::AliasAmbiguous(target)) => assert_eq!(target, " cAm "),
            other => panic!("expected AliasAmbiguous, got {other:?}"),
        }
    }

    /// The uniqueness rule is shared by config validation and the dump-config
    /// merge, so it is pinned here at its own level rather than only through
    /// those two callers.
    #[test]
    fn uniqueness_folds_case_and_whitespace() {
        let entries = [(Some("Main"), None), (Some(" mAIN "), None)];
        let error = ensure_unique_aliases_and_shortcuts(
            ResourceKind::Scene,
            entries.iter().map(|(a, s)| (*a, *s)),
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("duplicate scene alias"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn uniqueness_reports_the_kind_it_was_given() {
        let entries = [(None, Some("m")), (None, Some("m"))];
        let error = ensure_unique_aliases_and_shortcuts(
            ResourceKind::AudioInput,
            entries.iter().map(|(a, s)| (*a, *s)),
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("duplicate audio shortcut"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn uniqueness_accepts_distinct_aliases_and_shortcuts() {
        let entries = [(Some("main"), Some("m")), (Some("cam"), Some("c"))];
        assert!(
            ensure_unique_aliases_and_shortcuts(
                ResourceKind::Scene,
                entries.iter().map(|(a, s)| (*a, *s))
            )
            .is_ok()
        );
    }

    #[test]
    fn shortcut_takes_priority_over_alias() {
        let entries = vec![
            entry("By Shortcut", None, Some("x")),
            entry("By Alias", Some("x"), None),
        ];
        assert_eq!(
            resolve("x", &entries, ResourceKind::Scene).unwrap().name,
            "By Shortcut"
        );
    }

    fn hidden_entry(name: &str) -> AliasEntry {
        AliasEntry {
            hidden: true,
            ..entry(name, None, None)
        }
    }

    /// The dashboard numbers only the scenes it shows, so a row number has to
    /// skip hidden ones: with `A` hidden, row 1 on screen is `B`.
    #[test]
    fn row_numbers_count_visible_scenes_only() {
        let entries = vec![
            hidden_entry("A"),
            entry("B", None, None),
            entry("C", None, None),
        ];

        assert_eq!(
            resolve("1", &entries, ResourceKind::Scene).unwrap().name,
            "B"
        );
        assert_eq!(
            resolve("2", &entries, ResourceKind::Scene).unwrap().name,
            "C"
        );
        assert!(matches!(
            resolve("3", &entries, ResourceKind::Scene),
            Err(DomainError::SceneNotFound(_))
        ));
    }

    #[test]
    fn a_hidden_scene_still_resolves_by_name() {
        let entries = vec![hidden_entry("A"), entry("B", None, None)];
        assert_eq!(
            resolve("A", &entries, ResourceKind::Scene).unwrap().name,
            "A"
        );
        assert_eq!(
            resolve("a", &entries, ResourceKind::Scene).unwrap().name,
            "A"
        );
    }
}
