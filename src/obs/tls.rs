//! TLS material for a `wss://` dial.
//!
//! A pinned relay is trusted only by its leaf fingerprint. That check runs
//! after the TLS handshake and before the obs-websocket handshake, so a
//! different leaf never receives the OBS password.

use std::net::IpAddr;

use sha2::{Digest, Sha256};

use crate::obs::error::{ObsError, Result};
use crate::support::validation::decode_sha256_fingerprint;

/// SHA-256 of a relay leaf certificate, written `sha256:` plus 64 hex digits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RelayFingerprint([u8; 32]);

impl RelayFingerprint {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        decode_sha256_fingerprint(text).map(Self)
    }

    fn matches(&self, der: &[u8]) -> bool {
        Sha256::digest(der).as_slice() == self.0
    }
}

impl std::fmt::Debug for RelayFingerprint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "sha256:{}", hex_encode(&self.0))
    }
}

/// PKCS#12 identity presented to a relay. The archive and its password are
/// redacted: both are key material.
pub struct ClientCertificate {
    pkcs12: Vec<u8>,
    password: String,
}

impl ClientCertificate {
    pub(crate) fn new(pkcs12: Vec<u8>, password: String) -> Self {
        Self { pkcs12, password }
    }

    pub(crate) fn pkcs12(&self) -> &[u8] {
        &self.pkcs12
    }

    pub(crate) fn password(&self) -> &str {
        &self.password
    }
}

impl std::fmt::Debug for ClientCertificate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ClientCertificate")
            .field("pkcs12", &"<redacted>")
            .field("password", &"<redacted>")
            .finish()
    }
}

/// `None` keeps the process default: system roots, no client certificate.
///
/// A non-empty pin list disables CA and hostname checks. The leaf fingerprint
/// is the only acceptance check, so a self-signed relay certificate works
/// without also chaining to a public CA.
pub(crate) fn connector(
    url: &str,
    certificate: Option<&ClientCertificate>,
    pins: &[RelayFingerprint],
) -> Result<Option<native_tls::TlsConnector>> {
    if certificate.is_none() && pins.is_empty() {
        return Ok(None);
    }

    let mut builder = native_tls::TlsConnector::builder();
    if let Some(certificate) = certificate {
        let identity =
            native_tls::Identity::from_pkcs12(certificate.pkcs12(), certificate.password())
                .map_err(|_| {
                    ObsError::ConnectionFailed("client certificate could not be loaded".to_string())
                })?;
        builder.identity(identity);
    }
    if !pins.is_empty() {
        builder.danger_accept_invalid_certs(true);
        builder.danger_accept_invalid_hostnames(true);
    }
    if url_host_is_ip(url) {
        // RFC 6066 SNI is a hostname. An IP literal is not one, and OpenSSL
        // rejects it, which would fail every dial the runbook tells users to make.
        builder.use_sni(false);
    }
    builder
        .build()
        .map(Some)
        .map_err(|error| ObsError::ConnectionFailed(error.to_string()))
}

pub(crate) fn ensure_leaf_is_pinned(der: &[u8], pins: &[RelayFingerprint]) -> Result<()> {
    if pins.iter().any(|pin| pin.matches(der)) {
        return Ok(());
    }
    Err(ObsError::ConnectionFailed(format!(
        "relay leaf sha256:{} is not pinned",
        hex_encode(&Sha256::digest(der))
    )))
}

fn url_host_is_ip(url: &str) -> bool {
    let Some(rest) = url.split_once("://").map(|(_, rest)| rest) else {
        return false;
    };
    let host_port = rest.split('/').next().unwrap_or(rest);
    let host = host_port
        .rsplit_once(':')
        .map(|(host, _)| host)
        .unwrap_or(host_port);
    host.parse::<IpAddr>().is_ok()
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}
