//! The `ui.command_palette_prefix` rules: which prefixes the command line may
//! open with, and what an unsupported value falls back to.

/// Command-line prefixes the TUI palette may open with. Both are stripped
/// before parsing so `:scene Main`, `/scene Main`, and `scene Main` are the
/// same command (see `ui.command_palette_prefix`).
pub const PALETTE_PREFIXES: [char; 2] = ['/', ':'];

/// Prefix the TUI command line opens with unless `ui.command_palette_prefix`
/// says otherwise. Shared with the Crystal implementation's config default.
pub const DEFAULT_PALETTE_PREFIX: char = '/';

/// Whether a configured `ui.command_palette_prefix` value is one of the
/// supported prefixes, taken as a whole string.
///
/// Deliberately stricter than [`palette_prefix_or_default`]: config validation
/// warns about `":x"` because the user wrote something that is not a prefix,
/// while the TUI still has to start and quietly uses the `':'` it can see. The
/// two questions are different on purpose — do not collapse them into one
/// function, that would change either the set of warnings or the set of
/// accepted values.
pub fn is_supported_palette_prefix(value: &str) -> bool {
    PALETTE_PREFIXES.iter().any(|c| value == c.to_string())
}

/// The prefix character the TUI command line opens with, given a configured
/// `ui.command_palette_prefix` value.
///
/// Only the first character is considered; anything unsupported (including an
/// empty value) falls back to [`DEFAULT_PALETTE_PREFIX`]. See
/// [`is_supported_palette_prefix`] for why this is more forgiving than
/// validation.
pub fn palette_prefix_or_default(value: &str) -> char {
    value
        .chars()
        .next()
        .filter(|c| PALETTE_PREFIXES.contains(c))
        .unwrap_or(DEFAULT_PALETTE_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_supported_prefix_validates() {
        assert!(is_supported_palette_prefix("/"));
        assert!(is_supported_palette_prefix(":"));
        assert!(!is_supported_palette_prefix(":x"));
        assert!(!is_supported_palette_prefix(""));
    }

    #[test]
    fn the_tui_takes_the_first_character_or_the_default() {
        assert_eq!(palette_prefix_or_default(":x"), ':');
        assert_eq!(palette_prefix_or_default("x:"), DEFAULT_PALETTE_PREFIX);
        assert_eq!(palette_prefix_or_default(""), DEFAULT_PALETTE_PREFIX);
    }
}
