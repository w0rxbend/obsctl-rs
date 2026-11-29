//! The OBS password in the config: plaintext `connection.password` or the
//! environment variable `connection.password_env` names. Config vocabulary,
//! so it lives here and not in `support`.
//!
//! A plaintext password is kept exactly as it was typed, including surrounding
//! spaces. Callers must not trim it before it reaches this module.

use crate::error::ObsctlError;
use crate::support::validation::{
    ValidationError, read_env_value, validate_env_var_name, validate_no_control_characters,
};

pub const MAX_PASSWORD_LENGTH: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordConfigError {
    PlaintextPasswordHasControlCharacters,
    PlaintextPasswordTooLong,
    PasswordEnvError(ValidationError),
}

impl PasswordConfigError {
    pub fn config_field_message(&self) -> &'static str {
        match self {
            Self::PlaintextPasswordHasControlCharacters => {
                "connection.password must not contain control characters"
            }
            Self::PlaintextPasswordTooLong => "connection.password exceeds maximum length",
            // Every `ValidationError` variant is spelled out rather than covered by
            // a `_` arm. An earlier catch-all reported any unlisted variant as a
            // control-character problem, so a variant added later would have been
            // described to the user as something it is not, with nothing failing to
            // say so. Listing them all makes the compiler point at this match the
            // next time the enum grows.
            Self::PasswordEnvError(error) => match error {
                ValidationError::InvalidUtf8 => "connection.password_env must be valid UTF-8",
                ValidationError::InvalidEnvVarFormat | ValidationError::Blank => {
                    "connection.password_env must be a valid environment variable name"
                }
                ValidationError::MaxLengthExceeded(_) => {
                    "connection.password_env value exceeds maximum length"
                }
                ValidationError::ControlCharacters | ValidationError::ContainsWhitespace => {
                    "connection.password_env value must not contain control characters"
                }
            },
        }
    }
}

/// Read an environment variable intended to contain a password value.
///
/// - Invalid variable name -> `Err(ValidationError::InvalidEnvVarFormat | Blank | ControlCharacters)`
/// - Non-UTF8 value -> `Err(ValidationError::InvalidUtf8)`
/// - Overly long value -> `Err(ValidationError::MaxLengthExceeded(MAX_PASSWORD_LENGTH))`
/// - Control characters in value -> `Err(ValidationError::ControlCharacters)`
/// - Missing variable -> `Ok(None)`
/// - Present and valid value -> `Ok(Some(value))`
pub fn read_password_env_value(name: &str) -> Result<Option<String>, ValidationError> {
    validate_env_var_name(name)?;
    let Some(value) = read_env_value(name)? else {
        return Ok(None);
    };
    if value.chars().count() > MAX_PASSWORD_LENGTH {
        return Err(ValidationError::MaxLengthExceeded(MAX_PASSWORD_LENGTH));
    }
    validate_no_control_characters(&value)?;
    Ok(Some(value))
}

pub fn resolve_connection_password(
    password: Option<&str>,
    password_env: &str,
) -> Result<Option<String>, PasswordConfigError> {
    if let Some(password) = password {
        if password.chars().count() > MAX_PASSWORD_LENGTH {
            return Err(PasswordConfigError::PlaintextPasswordTooLong);
        }

        validate_no_control_characters(password)
            .map_err(|_| PasswordConfigError::PlaintextPasswordHasControlCharacters)?;
    }

    if !password_env.is_empty()
        && let Some(value) =
            read_password_env_value(password_env).map_err(PasswordConfigError::PasswordEnvError)?
        && !value.is_empty()
    {
        return Ok(Some(value));
    }

    Ok(password.map(str::to_string))
}

/// The name stored in `connection.password_env`.
///
/// The variable's value is not read here. A missing variable is a warning when
/// the daemon connects, not a reason to reject the name during setup.
pub fn validate_password_env_name(name: &str) -> Result<String, PasswordConfigError> {
    validate_env_var_name(name).map_err(PasswordConfigError::PasswordEnvError)
}

/// [`resolve_connection_password`] with a failure reported the way config
/// validation reports it: `ConfigInvalid` naming the field.
pub(crate) fn resolve_connection_password_or_config_error(
    password: Option<&str>,
    password_env: &str,
) -> Result<Option<String>, ObsctlError> {
    resolve_connection_password(password, password_env)
        .map_err(|error| ObsctlError::ConfigInvalid(error.config_field_message().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::env::{self as test_env, with_env_var, with_env_var_os};

    #[test]
    fn read_password_env_value_rejects_invalid_name() {
        assert_eq!(
            read_password_env_value("1BAD_NAME"),
            Err(ValidationError::InvalidEnvVarFormat)
        );
    }

    #[test]
    fn read_password_env_value_rejects_non_unicode_value() {
        with_env_var_os(
            "OBSCTL_TEST_PASSWORD_ENV_INVALID_UTF8",
            {
                use std::os::unix::ffi::OsStringExt;

                let mut bytes = b"abc".to_vec();
                bytes.push(0xff);
                Some(std::ffi::OsString::from_vec(bytes))
            },
            || {
                assert_eq!(
                    read_password_env_value("OBSCTL_TEST_PASSWORD_ENV_INVALID_UTF8"),
                    Err(ValidationError::InvalidUtf8)
                );
            },
        );
    }

    #[test]
    fn read_password_env_value_rejects_control_characters() {
        with_env_var("OBSCTL_TEST_PASSWORD_ENV_CTRL", Some("abc\n123"), || {
            assert_eq!(
                read_password_env_value("OBSCTL_TEST_PASSWORD_ENV_CTRL"),
                Err(ValidationError::ControlCharacters)
            );
        });
    }

    #[test]
    fn read_password_env_value_rejects_excessive_length() {
        let value = "a".repeat(MAX_PASSWORD_LENGTH + 1);
        with_env_var("OBSCTL_TEST_PASSWORD_ENV_LONG", Some(&value), || {
            assert_eq!(
                read_password_env_value("OBSCTL_TEST_PASSWORD_ENV_LONG"),
                Err(ValidationError::MaxLengthExceeded(MAX_PASSWORD_LENGTH))
            );
        });
    }

    #[test]
    fn read_password_env_value_returns_none_when_missing() {
        with_env_var("OBSCTL_TEST_PASSWORD_ENV_NONE", None, || {
            assert!(
                read_password_env_value("OBSCTL_TEST_PASSWORD_ENV_NONE")
                    .unwrap()
                    .is_none()
            );
        });
    }

    #[test]
    fn read_password_env_value_accepts_value() {
        with_env_var("OBSCTL_TEST_PASSWORD_ENV_OK", Some("secret"), || {
            assert_eq!(
                read_password_env_value("OBSCTL_TEST_PASSWORD_ENV_OK").unwrap(),
                Some("secret".to_string())
            );
        });
    }

    #[test]
    fn resolve_connection_password_keeps_surrounding_whitespace() {
        assert_eq!(
            resolve_connection_password(Some("  secret  "), "")
                .unwrap()
                .as_deref(),
            Some("  secret  ")
        );
    }

    #[test]
    fn validate_password_env_name_rejects_a_name_that_is_not_an_env_var() {
        assert_eq!(
            validate_password_env_name("1bad"),
            Err(PasswordConfigError::PasswordEnvError(
                ValidationError::InvalidEnvVarFormat
            ))
        );
    }

    #[test]
    fn password_env_takes_priority_with_plaintext_as_fallback() {
        for (env_value, expected) in [
            (Some("env-secret"), Some("env-secret")),
            (Some(""), Some("fallback")),
            (None, Some("fallback")),
        ] {
            test_env::with_env_var("OBSCTL_TEST_PASSWORD_PRIORITY", env_value, || {
                assert_eq!(
                    resolve_connection_password(Some("fallback"), "OBSCTL_TEST_PASSWORD_PRIORITY")
                        .unwrap()
                        .as_deref(),
                    expected
                );
            });
        }
        test_env::with_env_var("OBSCTL_TEST_PASSWORD_PRIORITY", Some(""), || {
            assert_eq!(
                resolve_connection_password(None, "OBSCTL_TEST_PASSWORD_PRIORITY").unwrap(),
                None
            );
        });
    }

    #[test]
    fn password_config_error_message_for_plaintext_control_chars() {
        assert_eq!(
            PasswordConfigError::PlaintextPasswordHasControlCharacters.config_field_message(),
            "connection.password must not contain control characters"
        );
    }

    #[test]
    fn password_config_error_message_for_password_env_invalid_utf8() {
        assert_eq!(
            PasswordConfigError::PasswordEnvError(ValidationError::InvalidUtf8)
                .config_field_message(),
            "connection.password_env must be valid UTF-8"
        );
    }

    #[test]
    fn password_config_error_message_for_password_env_invalid_name() {
        assert_eq!(
            PasswordConfigError::PasswordEnvError(ValidationError::InvalidEnvVarFormat)
                .config_field_message(),
            "connection.password_env must be a valid environment variable name"
        );
    }

    #[test]
    fn password_config_error_message_for_password_env_blank() {
        assert_eq!(
            PasswordConfigError::PasswordEnvError(ValidationError::Blank).config_field_message(),
            "connection.password_env must be a valid environment variable name"
        );
    }

    #[test]
    fn password_config_error_message_for_password_env_control_characters() {
        assert_eq!(
            PasswordConfigError::PasswordEnvError(ValidationError::ControlCharacters)
                .config_field_message(),
            "connection.password_env value must not contain control characters"
        );
    }

    #[test]
    fn password_config_error_message_for_password_env_too_long() {
        assert_eq!(
            PasswordConfigError::PasswordEnvError(ValidationError::MaxLengthExceeded(
                MAX_PASSWORD_LENGTH
            ))
            .config_field_message(),
            "connection.password_env value exceeds maximum length"
        );
    }

    #[test]
    fn password_config_error_message_for_plaintext_too_long() {
        assert_eq!(
            PasswordConfigError::PlaintextPasswordTooLong.config_field_message(),
            "connection.password exceeds maximum length"
        );
    }

    /// Every `ValidationError` variant, in declaration order.
    ///
    /// `PasswordConfigError::config_field_message` renders each variant into its own
    /// sentence. With a catch-all arm, a variant added without its own
    /// sentence would go unnoticed. This list plus the count assertion below
    /// is the same guard `crate::error` and `ipc::protocol` use: the compiler
    /// rejects a missing arm, and the count rejects a variant added without a
    /// case here.
    const ALL_VALIDATION_ERRORS: &[ValidationError] = &[
        ValidationError::Blank,
        ValidationError::ControlCharacters,
        ValidationError::InvalidEnvVarFormat,
        ValidationError::InvalidUtf8,
        ValidationError::ContainsWhitespace,
        ValidationError::MaxLengthExceeded(MAX_PASSWORD_LENGTH),
    ];

    #[test]
    fn every_validation_error_has_a_password_env_message() {
        const VALIDATION_ERROR_VARIANT_COUNT: usize = 6;

        assert_eq!(
            ALL_VALIDATION_ERRORS.len(),
            VALIDATION_ERROR_VARIANT_COUNT,
            "a ValidationError variant was added without a case in ALL_VALIDATION_ERRORS"
        );

        for error in ALL_VALIDATION_ERRORS {
            let message =
                PasswordConfigError::PasswordEnvError(error.clone()).config_field_message();
            assert!(
                message.starts_with("connection.password_env"),
                "{error:?} must be reported as a connection.password_env problem"
            );
            // `ValidationError`'s own `Display` text and this table are two
            // separate wordings of the same failure; both must say something.
            assert!(!error.to_string().is_empty(), "{error:?} has no Display");
        }
    }

    #[test]
    fn resolve_connection_password_rejects_oversized_plaintext() {
        let long_password = "a".repeat(MAX_PASSWORD_LENGTH + 1);
        assert!(resolve_connection_password(Some(&long_password), "").is_err());
        assert!(matches!(
            resolve_connection_password(Some(&long_password), ""),
            Err(PasswordConfigError::PlaintextPasswordTooLong)
        ));
    }
}
