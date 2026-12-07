use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::obs::client::{ObsSession, handshake};
use crate::obs::error::{ObsError, Result};
use crate::obs::events::ObsEvent;

pub use super::tls::{ClientCertificate, RelayFingerprint};

/// Largest obs-websocket message the client will assemble.
/// Below the tungstenite default of 64 MiB, so a process squatting on the OBS
/// port cannot force that allocation.
const MAX_OBS_MESSAGE_BYTES: usize = 4 << 20;

/// Largest single WebSocket frame the client will buffer.
/// Checked before the payload is copied. The tungstenite default is 16 MiB.
const MAX_OBS_FRAME_BYTES: usize = 1 << 20;

fn obs_websocket_config() -> WebSocketConfig {
    WebSocketConfig {
        max_message_size: Some(MAX_OBS_MESSAGE_BYTES),
        max_frame_size: Some(MAX_OBS_FRAME_BYTES),
        ..WebSocketConfig::default()
    }
}

/// Derived connection parameters, with password resolved from env if needed.
pub struct ObsConnectionParams {
    pub url: String,
    pub password: Option<String>,
    pub connect_timeout_ms: u64,
    pub request_timeout_ms: u64,
    /// Presented on `wss://` only. `ws://` ignores it.
    pub client_certificate: Option<ClientCertificate>,
    /// Empty keeps the system trust store. `ws://` ignores it.
    pub relay_fingerprints: Vec<RelayFingerprint>,
}

impl std::fmt::Debug for ObsConnectionParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObsConnectionParams")
            .field("url", &self.url)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("connect_timeout_ms", &self.connect_timeout_ms)
            .field("request_timeout_ms", &self.request_timeout_ms)
            .field("client_certificate", &self.client_certificate)
            .field("relay_fingerprints", &self.relay_fingerprints)
            .finish()
    }
}

/// Connect to OBS WebSocket, complete the handshake, and return a client handle.
pub async fn connect(
    params: &ObsConnectionParams,
    event_tx: mpsc::Sender<ObsEvent>,
) -> Result<ObsSession> {
    let ws_stream = tokio::time::timeout(
        std::time::Duration::from_millis(params.connect_timeout_ms),
        open_websocket(params),
    )
    .await
    .map_err(|_| ObsError::ConnectionFailed(format!("connect timeout to {}", params.url)))??;

    let (sink, stream) = futures_util::StreamExt::split(ws_stream);

    // The handshake gets the same budget as the socket did, because a client
    // is not connected to OBS until it has been identified. Without this, an
    // OBS that accepts the TCP connection and then never sends Hello — a hung
    // process, a network that black-holes traffic after connect, a proxy in
    // the middle — leaves the read waiting forever, and the daemon that owns
    // the OBS connection can be neither reconnected nor shut down. Expiry is
    // reported as an ordinary connection failure so the supervisor's usual
    // reconnect and backoff handle it like any other failed attempt. The two
    // phases are budgeted separately, so a whole attempt can take up to twice
    // `connect_timeout_ms` — a slow-but-healthy OBS should not lose its
    // handshake budget to a slow socket.
    tokio::time::timeout(
        std::time::Duration::from_millis(params.connect_timeout_ms),
        handshake(
            sink,
            stream,
            params.password.as_deref(),
            event_tx,
            params.request_timeout_ms,
        ),
    )
    .await
    .map_err(|_| ObsError::ConnectionFailed(format!("handshake timeout to {}", params.url)))?
}

async fn open_websocket(
    params: &ObsConnectionParams,
) -> Result<WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>> {
    let socket_config = Some(obs_websocket_config());
    // `ws://` is the local OBS path. Certificate and pin fields are not consulted.
    if !url_is_tls(&params.url) {
        return plain_websocket(&params.url, socket_config).await;
    }

    let connector = super::tls::connector(
        &params.url,
        params.client_certificate.as_ref(),
        &params.relay_fingerprints,
    )?
    .map(tokio_tungstenite::Connector::NativeTls);
    let (stream, _) = tokio_tungstenite::connect_async_tls_with_config(
        &params.url,
        socket_config,
        false,
        connector,
    )
    .await
    .map_err(|error| ObsError::ConnectionFailed(error.to_string()))?;
    // Before `handshake`, which is the only place the OBS password is written.
    if !params.relay_fingerprints.is_empty() {
        ensure_leaf_is_pinned(stream.get_ref(), &params.relay_fingerprints)?;
    }
    Ok(stream)
}

fn ensure_leaf_is_pinned(
    stream: &MaybeTlsStream<tokio::net::TcpStream>,
    pins: &[RelayFingerprint],
) -> Result<()> {
    let MaybeTlsStream::NativeTls(tls) = stream else {
        return Err(ObsError::ConnectionFailed(
            "relay did not present a TLS certificate".to_string(),
        ));
    };
    let certificate = tls
        .get_ref()
        .peer_certificate()
        .map_err(|error| ObsError::ConnectionFailed(error.to_string()))?
        .ok_or_else(|| {
            ObsError::ConnectionFailed("relay presented no leaf certificate".to_string())
        })?;
    let der = certificate
        .to_der()
        .map_err(|error| ObsError::ConnectionFailed(error.to_string()))?;
    super::tls::ensure_leaf_is_pinned(&der, pins)
}

async fn plain_websocket(
    url: &str,
    config: Option<WebSocketConfig>,
) -> Result<WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>> {
    let (stream, _) = tokio_tungstenite::connect_async_with_config(url, config, false)
        .await
        .map_err(|error| ObsError::ConnectionFailed(error.to_string()))?;
    Ok(stream)
}

fn url_is_tls(url: &str) -> bool {
    url.split_once("://")
        .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("wss"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obs_connection_params_debug_redacts_password() {
        let params = ObsConnectionParams {
            url: "ws://127.0.0.1:4455".to_string(),
            password: Some("mysecret".to_string()),
            connect_timeout_ms: 3000,
            request_timeout_ms: 2500,
            client_certificate: Some(ClientCertificate::new(
                b"pkcs12-bytes".to_vec(),
                "pkcs12-secret".to_string(),
            )),
            relay_fingerprints: Vec::new(),
        };
        let debug = format!("{params:?}");
        assert!(
            !debug.contains("mysecret"),
            "debug must not expose password"
        );
        assert!(debug.contains("<redacted>"));
        assert!(
            !debug.contains("pkcs12-secret"),
            "debug must not expose the PKCS#12 password"
        );
        assert!(
            !debug.contains("pkcs12-bytes"),
            "debug must not expose PKCS#12 bytes"
        );
    }

    #[test]
    fn obs_websocket_config_uses_the_documented_caps() {
        let config = obs_websocket_config();
        assert_eq!(config.max_message_size, Some(4 << 20));
        assert_eq!(config.max_frame_size, Some(1 << 20));
    }

    #[test]
    fn obs_connection_params_debug_shows_none_when_no_password() {
        let params = ObsConnectionParams {
            url: "ws://127.0.0.1:4455".to_string(),
            password: None,
            connect_timeout_ms: 3000,
            request_timeout_ms: 2500,
            client_certificate: None,
            relay_fingerprints: Vec::new(),
        };
        let debug = format!("{params:?}");
        assert!(debug.contains("None"));
    }
}
