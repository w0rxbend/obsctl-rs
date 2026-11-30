//! Names that came from OBS, as opposed to names a user typed.
//!
//! A user-typed target is trimmed by [`crate::domain::names::checked_name`].
//! An OBS name is not: `Intro ` and `Intro` are different scenes, and trimming
//! one would ask OBS for the other.

use crate::support::validation::{MAX_TARGET_TOKEN_LENGTH, ValidationError};

/// `raw` when it can be sent back to OBS unchanged.
///
/// Rejects control characters, a whitespace-only value, and anything longer
/// than [`MAX_TARGET_TOKEN_LENGTH`]. Surrounding spaces on a non-blank name stay.
pub fn validate_obs_name(raw: &str) -> Result<&str, ValidationError> {
    if raw.chars().any(char::is_control) {
        return Err(ValidationError::ControlCharacters);
    }
    if raw.trim().is_empty() {
        return Err(ValidationError::Blank);
    }
    if raw.chars().count() > MAX_TARGET_TOKEN_LENGTH {
        return Err(ValidationError::MaxLengthExceeded(MAX_TARGET_TOKEN_LENGTH));
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_surrounding_spaces() {
        assert_eq!(validate_obs_name(" Intro ").unwrap(), " Intro ");
    }

    #[test]
    fn rejects_blank_control_and_over_long_names() {
        assert_eq!(validate_obs_name("   "), Err(ValidationError::Blank));
        assert_eq!(
            validate_obs_name("Bad\nName"),
            Err(ValidationError::ControlCharacters)
        );
        let over_long = "a".repeat(MAX_TARGET_TOKEN_LENGTH + 1);
        assert_eq!(
            validate_obs_name(&over_long),
            Err(ValidationError::MaxLengthExceeded(MAX_TARGET_TOKEN_LENGTH))
        );
        assert!(validate_obs_name(&"a".repeat(MAX_TARGET_TOKEN_LENGTH)).is_ok());
    }
}
