use std::fmt;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    Blank,
    ControlCharacters,
    InvalidEnvVarFormat,
    InvalidUtf8,
    ContainsWhitespace,
    MaxLengthExceeded(usize),
}

pub const MAX_TARGET_TOKEN_LENGTH: usize = 256;
pub const MAX_PATH_TOKEN_LENGTH: usize = 1024;

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blank => write!(f, "must not be blank"),
            Self::ControlCharacters => {
                write!(f, "must not contain control characters")
            }
            Self::InvalidEnvVarFormat => {
                write!(f, "must be a valid environment variable name")
            }
            Self::InvalidUtf8 => {
                write!(f, "must be valid UTF-8")
            }
            Self::ContainsWhitespace => {
                write!(f, "must not contain whitespace")
            }
            Self::MaxLengthExceeded(max_length) => {
                write!(f, "must be at most {max_length} characters")
            }
        }
    }
}

pub fn trim_and_validate_token_with_max_len(
    value: &str,
    max_length: usize,
) -> Result<String, ValidationError> {
    if value.chars().any(char::is_control) {
        return Err(ValidationError::ControlCharacters);
    }
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ValidationError::Blank);
    }
    if trimmed.chars().count() > max_length {
        return Err(ValidationError::MaxLengthExceeded(max_length));
    }
    Ok(trimmed.to_string())
}

/// Read an environment variable as a safe control-free token.
///
/// - Missing variable -> `None`
/// - Non-UTF-8 value -> `None`
/// - Blank / control characters -> `None`
/// - Otherwise -> trimmed, validated token
pub fn read_env_token(name: &str) -> Option<String> {
    let raw = std::env::var_os(name)?;
    let value = raw.to_str()?;
    trim_and_validate_token_with_max_len(value, MAX_PATH_TOKEN_LENGTH).ok()
}

/// Read an environment variable intended to be used as a path token.
///
/// Applies the same validation as [`read_env_token`], and additionally rejects
/// values containing `.` or `..` path components, so the result cannot escape
/// the directory it is joined onto.
pub fn read_env_path_token(name: &str) -> Option<String> {
    let value = read_env_token(name)?;
    if crate::support::fs::has_path_traversal(Path::new(&value)) {
        None
    } else {
        Some(value)
    }
}

/// Read an environment variable as UTF-8 text.
///
/// - Missing variable -> `Ok(None)`
/// - Non-UTF8 value -> `Err(ValidationError::InvalidUtf8)`
/// - UTF-8 value -> `Ok(Some(value))`
pub(crate) fn read_env_value(name: &str) -> Result<Option<String>, ValidationError> {
    match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(ValidationError::InvalidUtf8),
    }
}

pub fn validate_env_var_name(value: &str) -> Result<String, ValidationError> {
    let token = trim_and_validate_token_with_max_len(value, MAX_PATH_TOKEN_LENGTH)?;
    let mut chars = token.chars();
    let first = chars.next().ok_or(ValidationError::Blank)?;

    if !(first == '_' || first.is_ascii_alphabetic()) {
        return Err(ValidationError::InvalidEnvVarFormat);
    }

    if !chars.all(|c| c == '_' || c.is_ascii_alphanumeric()) {
        return Err(ValidationError::InvalidEnvVarFormat);
    }

    Ok(token)
}

pub fn trim_and_validate_path_token(value: &str) -> Result<String, ValidationError> {
    trim_and_validate_token_with_max_len(value, MAX_PATH_TOKEN_LENGTH)
}

pub fn validate_no_control_characters(value: &str) -> Result<(), ValidationError> {
    if value.chars().any(char::is_control) {
        return Err(ValidationError::ControlCharacters);
    }
    Ok(())
}

pub fn validate_no_control_or_whitespace(value: &str) -> Result<(), ValidationError> {
    validate_no_control_characters(value)?;
    if value.chars().any(char::is_whitespace) {
        return Err(ValidationError::ContainsWhitespace);
    }
    Ok(())
}

/// `sha256:` plus 64 hex digits. The prefix is lowercase; the digits are not.
pub(crate) fn decode_sha256_fingerprint(text: &str) -> Option<[u8; 32]> {
    let hex = text.strip_prefix("sha256:")?;
    if hex.len() != 64 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut decoded = [0u8; 32];
    for (index, byte) in decoded.iter_mut().enumerate() {
        let pair = &hex[index * 2..index * 2 + 2];
        *byte = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::env::{with_env_var, with_env_var_os};

    #[test]
    fn validates_control_characters() {
        assert_eq!(validate_no_control_characters("ok"), Ok(()));
        assert!(validate_no_control_characters("bad\n").is_err());
    }

    #[test]
    fn validates_token_with_max_len() {
        let max_len = MAX_TARGET_TOKEN_LENGTH;
        assert!(trim_and_validate_token_with_max_len("abc", max_len).is_ok());
        assert_eq!(
            trim_and_validate_token_with_max_len(&"a".repeat(max_len + 1), max_len),
            Err(ValidationError::MaxLengthExceeded(max_len))
        );
        assert_eq!(
            trim_and_validate_token_with_max_len(&"a".repeat(max_len), max_len).unwrap(),
            "a".repeat(max_len)
        );
    }

    #[test]
    fn validates_whitespace() {
        assert_eq!(validate_no_control_or_whitespace("topic"), Ok(()));
        assert!(validate_no_control_or_whitespace("bad topic").is_err());
    }

    #[test]
    fn read_env_token_returns_trimmed_safe_value() {
        with_env_var("OBSCTL_TEST_ENV_TOKEN", Some("  foo  "), || {
            assert_eq!(
                read_env_token("OBSCTL_TEST_ENV_TOKEN").as_deref(),
                Some("foo")
            );
        });
    }

    #[test]
    fn read_env_token_rejects_excessive_length() {
        let token = "a".repeat(MAX_PATH_TOKEN_LENGTH + 1);
        with_env_var("OBSCTL_TEST_ENV_TOKEN", Some(&token), || {
            assert_eq!(read_env_token("OBSCTL_TEST_ENV_TOKEN"), None);
        });
    }

    #[test]
    fn read_env_token_rejects_control_characters() {
        with_env_var("OBSCTL_TEST_ENV_TOKEN", Some("abc\n123"), || {
            assert_eq!(read_env_token("OBSCTL_TEST_ENV_TOKEN"), None);
        });
    }

    #[test]
    fn read_env_path_token_rejects_traversal() {
        with_env_var("OBSCTL_TEST_ENV_TOKEN", Some("/tmp/../obsctl"), || {
            assert_eq!(read_env_path_token("OBSCTL_TEST_ENV_TOKEN"), None);
        });
    }

    #[test]
    fn read_env_path_token_allows_safe_path() {
        with_env_var("OBSCTL_TEST_ENV_TOKEN", Some("/tmp/obsctl"), || {
            assert_eq!(
                read_env_path_token("OBSCTL_TEST_ENV_TOKEN"),
                Some("/tmp/obsctl".to_string())
            );
        });
    }

    #[test]
    fn validate_env_var_name_rejects_excessive_length() {
        let name = "a".repeat(MAX_PATH_TOKEN_LENGTH + 1);
        assert_eq!(
            validate_env_var_name(&name),
            Err(ValidationError::MaxLengthExceeded(MAX_PATH_TOKEN_LENGTH))
        );
    }

    #[cfg(unix)]
    #[test]
    fn read_env_token_rejects_non_unicode_value() {
        use std::os::unix::ffi::OsStringExt;

        let value = {
            let mut bytes = b"abc".to_vec();
            bytes.push(0xff);
            std::ffi::OsString::from_vec(bytes)
        };
        with_env_var_os("OBSCTL_TEST_ENV_TOKEN", Some(value), || {
            assert_eq!(read_env_token("OBSCTL_TEST_ENV_TOKEN"), None);
        });
    }

    #[test]
    fn read_env_value_returns_none_when_missing() {
        with_env_var("OBSCTL_TEST_ENV_VALUE_MISSING", None, || {
            assert!(
                read_env_value("OBSCTL_TEST_ENV_VALUE_MISSING")
                    .unwrap()
                    .is_none()
            );
        });
    }

    #[test]
    fn read_env_value_returns_value() {
        with_env_var("OBSCTL_TEST_ENV_VALUE", Some("abc"), || {
            assert_eq!(
                read_env_value("OBSCTL_TEST_ENV_VALUE").unwrap(),
                Some("abc".to_string())
            );
        });
    }

    #[cfg(unix)]
    #[test]
    fn read_env_value_rejects_non_unicode() {
        use std::os::unix::ffi::OsStringExt;

        let value = {
            let mut bytes = b"abc".to_vec();
            bytes.push(0xff);
            std::ffi::OsString::from_vec(bytes)
        };
        with_env_var_os("OBSCTL_TEST_ENV_VALUE", Some(value), || {
            assert_eq!(
                read_env_value("OBSCTL_TEST_ENV_VALUE"),
                Err(ValidationError::InvalidUtf8)
            );
        });
    }

    #[test]
    fn sha256_fingerprint_accepts_64_hex_digits_in_either_case() {
        let lower = "sha256:".to_string() + &"ab".repeat(32);
        let upper = "sha256:".to_string() + &"AB".repeat(32);
        assert_eq!(
            decode_sha256_fingerprint(&lower),
            decode_sha256_fingerprint(&upper)
        );
        assert!(decode_sha256_fingerprint(&lower).is_some());
    }

    #[test]
    fn sha256_fingerprint_rejects_a_malformed_pin() {
        assert!(decode_sha256_fingerprint("sha256:abcd").is_none());
        assert!(decode_sha256_fingerprint(&format!("sha256:{}", "ab".repeat(32) + "a")).is_none());
        assert!(decode_sha256_fingerprint(&format!("SHA256:{}", "ab".repeat(32))).is_none());
        assert!(decode_sha256_fingerprint(&format!("sha256:{}", "zz".repeat(32))).is_none());
    }
}
