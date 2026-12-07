//! How the daemon turns its `connection` config into the parameters the OBS
//! client dials with. It lives on the server side because `obs` is the
//! anti-corruption layer for obs-websocket and must not know the config model.

use std::io::Read;
use std::path::Path;

use crate::config::model::ConnectionConfig;
use crate::config::schema::{RELAY_FINGERPRINT_MESSAGE, validate_connection_config};
use crate::config::secrets::{
    read_password_env_value, resolve_connection_password_or_config_error,
};
use crate::error::{ObsctlError, Result};
use crate::obs::connection::{ClientCertificate, ObsConnectionParams, RelayFingerprint};
use crate::support::validation::ValidationError;

const MAX_PKCS12_BYTES: u64 = 1 << 20;

/// Validate `config` and derive the connection parameters, resolving the
/// password from its environment variable when one is named.
pub fn connection_params(config: &ConnectionConfig) -> Result<ObsConnectionParams> {
    validate_connection_config(config)?;

    let password = resolve_connection_password_or_config_error(
        config.password.as_deref(),
        &config.password_env,
    )?;

    let scheme = if config.tls { "wss" } else { "ws" };
    let (client_certificate, relay_fingerprints) = tls_material(config)?;
    Ok(ObsConnectionParams {
        url: format!("{scheme}://{}:{}", config.host, config.port),
        password,
        connect_timeout_ms: config.connect_timeout_ms,
        request_timeout_ms: config.request_timeout_ms,
        client_certificate,
        relay_fingerprints,
    })
}

/// `tls: false` drops the certificate and the pins. They are not errors there.
fn tls_material(
    config: &ConnectionConfig,
) -> Result<(Option<ClientCertificate>, Vec<RelayFingerprint>)> {
    if !config.tls {
        return Ok((None, Vec::new()));
    }

    let fingerprints = config
        .relay_fingerprints
        .iter()
        .map(|text| {
            RelayFingerprint::parse(text)
                .ok_or_else(|| ObsctlError::ConfigInvalid(RELAY_FINGERPRINT_MESSAGE.to_string()))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((load_client_certificate(config)?, fingerprints))
}

fn load_client_certificate(config: &ConnectionConfig) -> Result<Option<ClientCertificate>> {
    let Some(path) = config
        .client_certificate_file
        .as_deref()
        .filter(|path| !path.is_empty())
    else {
        return Ok(None);
    };

    let password = client_certificate_password(&config.client_certificate_password_env)?;
    let pkcs12 = read_pkcs12(Path::new(path))?;
    native_tls::Identity::from_pkcs12(&pkcs12, &password).map_err(|_| {
        ObsctlError::ConfigInvalid(
            "connection.client_certificate_file could not be loaded".to_string(),
        )
    })?;
    Ok(Some(ClientCertificate::new(pkcs12, password)))
}

fn client_certificate_password(env_name: &str) -> Result<String> {
    if env_name.is_empty() {
        return Ok(String::new());
    }
    match read_password_env_value(env_name) {
        Ok(Some(password)) => Ok(password),
        Ok(None) => Err(ObsctlError::ConfigInvalid(format!(
            "connection.client_certificate_password_env {env_name} is not set"
        ))),
        Err(error) => Err(ObsctlError::ConfigInvalid(pkcs12_env_message(error))),
    }
}

fn pkcs12_env_message(error: ValidationError) -> String {
    match error {
        ValidationError::InvalidUtf8 => {
            "connection.client_certificate_password_env value must be valid UTF-8".to_string()
        }
        ValidationError::InvalidEnvVarFormat | ValidationError::Blank => {
            "connection.client_certificate_password_env must be a valid environment variable name"
                .to_string()
        }
        ValidationError::MaxLengthExceeded(_) => {
            "connection.client_certificate_password_env value exceeds maximum length".to_string()
        }
        ValidationError::ControlCharacters | ValidationError::ContainsWhitespace => {
            "connection.client_certificate_password_env value must not contain control characters"
                .to_string()
        }
    }
}

fn read_pkcs12(path: &Path) -> Result<Vec<u8>> {
    let mut file = std::fs::File::open(path).map_err(|error| {
        ObsctlError::ConfigInvalid(format!(
            "connection.client_certificate_file {}: {error}",
            path.display()
        ))
    })?;
    let mut bytes = Vec::new();
    Read::take(&mut file, MAX_PKCS12_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            ObsctlError::ConfigInvalid(format!(
                "connection.client_certificate_file {}: {error}",
                path.display()
            ))
        })?;
    if bytes.len() as u64 > MAX_PKCS12_BYTES {
        return Err(ObsctlError::ConfigInvalid(
            "connection.client_certificate_file is too large".to_string(),
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::secrets::MAX_PASSWORD_LENGTH;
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

    #[test]
    fn tls_false_ignores_certificate_and_fingerprint_fields() {
        let cfg = ConnectionConfig {
            tls: false,
            password_env: String::new(),
            client_certificate_file: Some("/no/such/client.p12".to_string()),
            client_certificate_password_env: "1BAD".to_string(),
            relay_fingerprints: vec!["not-a-fingerprint".to_string()],
            ..ConnectionConfig::default()
        };
        let params = connection_params(&cfg).unwrap();
        assert_eq!(params.url, "ws://127.0.0.1:4455");
        assert!(params.client_certificate.is_none());
        assert!(params.relay_fingerprints.is_empty());
    }

    #[test]
    fn tls_rejects_a_malformed_relay_fingerprint() {
        let cfg = ConnectionConfig {
            tls: true,
            password_env: String::new(),
            relay_fingerprints: vec!["sha256:abcd".to_string()],
            ..ConnectionConfig::default()
        };
        let err = connection_params(&cfg).unwrap_err();
        assert!(err.to_string().contains("connection.relay_fingerprints"));
    }

    #[test]
    fn tls_accepts_an_uppercase_fingerprint_without_a_certificate() {
        let pin = "sha256:".to_string() + &"AB".repeat(32);
        let cfg = ConnectionConfig {
            tls: true,
            password_env: String::new(),
            relay_fingerprints: vec![pin],
            ..ConnectionConfig::default()
        };
        let params = connection_params(&cfg).unwrap();
        assert_eq!(params.url, "wss://127.0.0.1:4455");
        assert_eq!(params.relay_fingerprints.len(), 1);
        assert!(params.client_certificate.is_none());
    }
}
