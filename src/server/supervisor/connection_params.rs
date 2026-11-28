//! How the daemon turns its `connection` config into the parameters the OBS
//! client dials with. It lives on the server side because `obs` is the
//! anti-corruption layer for obs-websocket and must not know the config model.

use crate::config::model::ConnectionConfig;
use crate::config::schema::validate_connection_config;
use crate::domain::{errors::ObsctlError, result::Result};
use crate::obs::connection::ObsConnectionParams;
use crate::support::validation::resolve_connection_password;

/// Validate `config` and derive the connection parameters, resolving the
/// password from its environment variable when one is named.
pub fn connection_params(config: &ConnectionConfig) -> Result<ObsConnectionParams> {
    validate_connection_config(config)?;

    let password = resolve_connection_password(config.password.as_deref(), &config.password_env)
        .map_err(|error| ObsctlError::ConfigInvalid(error.config_field_message().to_string()))?;

    let scheme = if config.tls { "wss" } else { "ws" };
    Ok(ObsConnectionParams {
        url: format!("{scheme}://{}:{}", config.host, config.port),
        password,
        connect_timeout_ms: config.connect_timeout_ms,
        request_timeout_ms: config.request_timeout_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::validation::MAX_PASSWORD_LENGTH;
    use crate::test_support::env::{with_env_var, with_env_var_os};

    #[test]
    fn from_config_dials_plain_ws_unless_tls_is_enabled() {
        let plain = ConnectionConfig {
            password_env: String::new(),
            ..ConnectionConfig::default()
        };
        let tls = ConnectionConfig {
            tls: true,
            ..plain.clone()
        };
        assert_eq!(
            connection_params(&plain).unwrap().url,
            "ws://127.0.0.1:4455"
        );
        assert_eq!(connection_params(&tls).unwrap().url, "wss://127.0.0.1:4455");
    }

    #[test]
    fn from_config_resolves_plaintext_password() {
        let cfg = ConnectionConfig {
            password: Some("direct".to_string()),
            password_env: String::new(),
            ..ConnectionConfig::default()
        };
        let p = connection_params(&cfg).unwrap();
        assert_eq!(p.password.as_deref(), Some("direct"));
        let debug = format!("{p:?}");
        assert!(!debug.contains("direct"));
    }

    #[test]
    fn from_config_resolves_env_password() {
        with_env_var("TEST_CONN_PARAMS_PW", Some("envpw"), || {
            let cfg = ConnectionConfig {
                password: None,
                password_env: "TEST_CONN_PARAMS_PW".to_string(),
                ..ConnectionConfig::default()
            };
            let p = connection_params(&cfg).unwrap();
            assert_eq!(p.password.as_deref(), Some("envpw"));
        });
    }

    #[test]
    fn from_config_uses_plaintext_fallback_when_password_env_is_missing() {
        let cfg = ConnectionConfig {
            password: Some("direct".to_string()),
            password_env: "OBS_WEBSOCKET_PASSWORD".to_string(),
            ..ConnectionConfig::default()
        };
        with_env_var("OBS_WEBSOCKET_PASSWORD", None, || {
            let params = connection_params(&cfg).unwrap();
            assert_eq!(params.password.as_deref(), Some("direct"));
        });
    }

    #[test]
    fn from_config_rejects_control_characters_in_plaintext_password() {
        let cfg = ConnectionConfig {
            password: Some("abc\t123".to_string()),
            password_env: String::new(),
            ..ConnectionConfig::default()
        };
        let err = connection_params(&cfg).unwrap_err();
        assert!(err.to_string().contains("control characters"));
    }

    #[cfg(unix)]
    #[test]
    fn from_config_rejects_non_unicode_password_env() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt as _;

        let env_name = "TEST_CONN_PARAMS_NON_UNI";
        let value = OsString::from_vec(vec![0xff]);
        with_env_var_os(env_name, Some(value), || {
            let cfg = ConnectionConfig {
                password: None,
                password_env: env_name.to_string(),
                ..ConnectionConfig::default()
            };
            let err = connection_params(&cfg).unwrap_err();
            assert!(err.to_string().contains("valid UTF-8"));
        });
    }

    #[test]
    fn from_config_rejects_control_characters_in_password_env_value() {
        with_env_var("TEST_CONN_PARAMS_CTRL", Some("abc\t123"), || {
            let cfg = ConnectionConfig {
                password: None,
                password_env: "TEST_CONN_PARAMS_CTRL".to_string(),
                ..ConnectionConfig::default()
            };
            let err = connection_params(&cfg).unwrap_err();
            assert!(err.to_string().contains("control characters"));
        });
    }

    #[test]
    fn from_config_rejects_oversized_plaintext_password() {
        let cfg = ConnectionConfig {
            password: Some("a".repeat(MAX_PASSWORD_LENGTH + 1)),
            password_env: String::new(),
            ..ConnectionConfig::default()
        };
        let err = connection_params(&cfg).unwrap_err();
        assert!(
            err.to_string()
                .contains("connection.password exceeds maximum length")
        );
    }

    #[test]
    fn from_config_rejects_oversized_password_env_value() {
        with_env_var(
            "TEST_CONN_PARAMS_LONG_ENV_PW",
            Some(&"a".repeat(MAX_PASSWORD_LENGTH + 1)),
            || {
                let cfg = ConnectionConfig {
                    password: None,
                    password_env: "TEST_CONN_PARAMS_LONG_ENV_PW".to_string(),
                    ..ConnectionConfig::default()
                };
                let err = connection_params(&cfg).unwrap_err();
                assert!(
                    err.to_string()
                        .contains("connection.password_env value exceeds maximum length")
                );
            },
        );
    }

    #[test]
    fn from_config_rejects_invalid_password_env() {
        let cfg = ConnectionConfig {
            password: None,
            password_env: "1BAD".to_string(),
            ..ConnectionConfig::default()
        };
        assert!(connection_params(&cfg).is_err());
    }

    #[test]
    fn from_config_rejects_invalid_host_characters() {
        let cfg = ConnectionConfig {
            host: "127.0.0.1\n".to_string(),
            ..ConnectionConfig::default()
        };
        let err = connection_params(&cfg).unwrap_err();
        assert!(err.to_string().contains("control or whitespace"));
    }

    #[test]
    fn from_config_rejects_host_with_reserved_port_delimiter() {
        let cfg = ConnectionConfig {
            host: "127.0.0.1:4455".to_string(),
            ..ConnectionConfig::default()
        };
        let err = connection_params(&cfg).unwrap_err();
        assert!(
            err.to_string()
                .contains("path, separator, userinfo, or colon")
        );
    }

    #[test]
    fn from_config_rejects_zero_port() {
        let cfg = ConnectionConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            ..ConnectionConfig::default()
        };
        let err = connection_params(&cfg).unwrap_err();
        assert!(
            err.to_string()
                .contains("connection.port must be in range 1-65535")
        );
    }

    #[test]
    fn from_config_rejects_zero_connect_timeout() {
        let cfg = ConnectionConfig {
            host: "127.0.0.1".to_string(),
            connect_timeout_ms: 0,
            ..ConnectionConfig::default()
        };
        let err = connection_params(&cfg).unwrap_err();
        assert!(
            err.to_string()
                .contains("connection.connect_timeout_ms must be positive")
        );
    }

    #[test]
    fn from_config_rejects_zero_request_timeout() {
        let cfg = ConnectionConfig {
            host: "127.0.0.1".to_string(),
            request_timeout_ms: 0,
            ..ConnectionConfig::default()
        };
        let err = connection_params(&cfg).unwrap_err();
        assert!(
            err.to_string()
                .contains("connection.request_timeout_ms must be positive")
        );
    }
}
