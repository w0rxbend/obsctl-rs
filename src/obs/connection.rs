use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::error::{ObsctlError, Result};
use crate::obs::client::{ObsSession, handshake};
use crate::obs::events::ObsEvent;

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
}

impl std::fmt::Debug for ObsConnectionParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObsConnectionParams")
            .field("url", &self.url)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("connect_timeout_ms", &self.connect_timeout_ms)
            .field("request_timeout_ms", &self.request_timeout_ms)
            .finish()
    }
}

/// Connect to OBS WebSocket, complete the handshake, and return a client handle.
pub async fn connect(
    params: &ObsConnectionParams,
    event_tx: mpsc::Sender<ObsEvent>,
) -> Result<ObsSession> {
    let (ws_stream, _) = tokio::time::timeout(
        std::time::Duration::from_millis(params.connect_timeout_ms),
        tokio_tungstenite::connect_async_with_config(
            &params.url,
            Some(obs_websocket_config()),
            false,
        ),
    )
    .await
    .map_err(|_| ObsctlError::ConnectionFailed(format!("connect timeout to {}", params.url)))?
    .map_err(|e| ObsctlError::ConnectionFailed(e.to_string()))?;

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
    .map_err(|_| ObsctlError::ConnectionFailed(format!("handshake timeout to {}", params.url)))?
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
        };
        let debug = format!("{params:?}");
        assert!(
            !debug.contains("mysecret"),
            "debug must not expose password: {debug}"
        );
        assert!(debug.contains("<redacted>"));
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
        };
        let debug = format!("{params:?}");
        assert!(debug.contains("None"));
    }
}
