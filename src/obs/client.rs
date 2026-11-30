use std::collections::HashMap;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tracing::{debug, warn};

use super::identify::{await_identified, build_identify, read_hello};
use super::pending::{fail_all_pending, prune_closed};
use super::transport::{WsSink, WsStream, decode_frame, encode_request};
use crate::error::ObsctlError;
use crate::error::Result;
use crate::obs::events::ObsEvent;
use crate::obs::events::decode::{EventPayload, translate_event};
use crate::obs::protocol::{
    OPCODE_EVENT, OPCODE_REQUEST_RESPONSE, RequestData, RequestResponseData,
};

struct ObsClientRequest {
    request: RequestData,
    reply: oneshot::Sender<Result<Value>>,
}

/// Handle to a connected and identified OBS WebSocket session.
/// Cheap to clone; all clones share the same underlying connection.
#[derive(Clone, Debug)]
pub struct ObsClient {
    sender: mpsc::Sender<ObsClientRequest>,
    request_timeout_ms: u64,
}

impl ObsClient {
    /// Send a request and wait for the response data.
    /// Returns `ObsctlError::RequestTimeout` if no response arrives within the configured timeout.
    pub async fn request(&self, req: RequestData) -> Result<Value> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.sender
            .send(ObsClientRequest {
                request: req,
                reply: reply_tx,
            })
            .await
            .map_err(|_| ObsctlError::ObsUnavailable)?;

        match tokio::time::timeout(Duration::from_millis(self.request_timeout_ms), reply_rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(ObsctlError::ObsUnavailable),
            // The receiver is dropped here, which closes the oneshot. The
            // client task drops that closed sender on the next insert.
            Err(_timeout) => Err(ObsctlError::RequestTimeout),
        }
    }
}

/// An established, identified OBS connection and the metadata the handshake
/// learned about the other end.
#[derive(Debug)]
pub struct ObsSession {
    pub client: ObsClient,
    pub obs_studio_version: String,
    pub obs_websocket_version: String,
    /// Resolves when the underlying WebSocket task exits (OBS disconnect).
    pub disconnect: tokio::sync::oneshot::Receiver<()>,
}

/// Complete the WebSocket handshake, spawning the client task.
pub async fn handshake(
    mut sink: WsSink,
    mut stream: WsStream,
    password: Option<&str>,
    event_tx: mpsc::Sender<ObsEvent>,
    request_timeout_ms: u64,
) -> Result<ObsSession> {
    let hello = read_hello(&mut stream).await?;
    let obs_ws_version = hello.obs_web_socket_version.clone();

    let identify = build_identify(&hello, password)?;
    let identify_json = serde_json::to_string(&identify)
        .map_err(|e| ObsctlError::ConnectionFailed(format!("serialize: {e}")))?;
    sink.send(Message::Text(identify_json))
        .await
        .map_err(|e| ObsctlError::ConnectionFailed(e.to_string()))?;

    await_identified(&mut stream).await?;

    // disconnect_tx is dropped when the task exits, which signals disconnect_rx.
    let (req_tx, req_rx) = mpsc::channel::<ObsClientRequest>(64);
    let (disconnect_tx, disconnect_rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(run_client_task(
        sink,
        stream,
        req_rx,
        event_tx,
        disconnect_tx,
    ));

    let client = ObsClient {
        sender: req_tx,
        request_timeout_ms,
    };

    // Fetch OBS version to return metadata
    let version_data = client.request(crate::obs::requests::get_version()).await?;
    let obs_studio_version = version_data
        .get("obsVersion")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();

    Ok(ObsSession {
        client,
        obs_studio_version,
        obs_websocket_version: obs_ws_version,
        disconnect: disconnect_rx,
    })
}

async fn run_client_task(
    mut sink: WsSink,
    mut stream: WsStream,
    mut req_rx: mpsc::Receiver<ObsClientRequest>,
    event_tx: mpsc::Sender<ObsEvent>,
    _disconnect_tx: tokio::sync::oneshot::Sender<()>,
) {
    let mut pending: HashMap<String, oneshot::Sender<Result<Value>>> = HashMap::new();
    let mut dropped_meters = 0u64;

    loop {
        tokio::select! {
            maybe_req = req_rx.recv() => {
                let Some(ObsClientRequest { request, reply }) = maybe_req else { break; };
                let id = request.request_id.clone();

                let text = match encode_request(&request) {
                    Ok(t) => t,
                    Err(e) => {
                        let _ = reply.send(Err(e));
                        continue;
                    }
                };

                if sink.send(Message::Text(text)).await.is_err() {
                    let _ = reply.send(Err(ObsctlError::ConnectionFailed("WebSocket send failed".to_string())));
                    fail_all_pending(&mut pending, "WebSocket closed");
                    break;
                }
                prune_closed(&mut pending);
                pending.insert(id, reply);
            }

            maybe_msg = stream.next() => {
                match maybe_msg {
                    None => {
                        fail_all_pending(&mut pending, "WebSocket closed");
                        break;
                    }
                    Some(Err(e)) => {
                        fail_all_pending(&mut pending, &e.to_string());
                        break;
                    }
                    Some(Ok(msg)) => {
                        dispatch_message(msg, &mut pending, &event_tx, &mut dropped_meters).await;
                    }
                }
            }
        }
    }
}

async fn dispatch_message(
    msg: Message,
    pending: &mut HashMap<String, oneshot::Sender<Result<Value>>>,
    event_tx: &mpsc::Sender<ObsEvent>,
    dropped_meters: &mut u64,
) {
    let obs_msg = match decode_frame(msg) {
        Some(Ok(m)) => m,
        Some(Err(e)) => {
            warn!("Failed to parse OBS message: {e}");
            return;
        }
        None => return,
    };

    match obs_msg.op {
        OPCODE_REQUEST_RESPONSE => {
            let resp: RequestResponseData = match serde_json::from_value(obs_msg.d) {
                Ok(r) => r,
                Err(e) => {
                    warn!("Failed to parse RequestResponse: {e}");
                    return;
                }
            };
            if let Some(reply) = pending.remove(&resp.request_id) {
                if resp.request_status.result {
                    let _ = reply.send(Ok(resp.response_data.unwrap_or(Value::Null)));
                } else {
                    let comment = resp
                        .request_status
                        .comment
                        .unwrap_or_else(|| format!("code {}", resp.request_status.code));
                    let _ = reply.send(Err(ObsctlError::ObsRequestFailed(comment)));
                }
            }
        }
        OPCODE_EVENT => {
            dispatch_event(obs_msg.d, event_tx, dropped_meters).await;
        }
        op => {
            debug!("Unhandled OBS opcode: {op}");
        }
    }
}

async fn dispatch_event(data: Value, event_tx: &mpsc::Sender<ObsEvent>, dropped_meters: &mut u64) {
    let Some(payload) = EventPayload::parse(data) else {
        return;
    };
    let Some(event) = translate_event(payload) else {
        return;
    };
    deliver_event(event, event_tx, dropped_meters).await;
}

/// Meter samples are replaced by the next frame, so a full channel drops them.
/// Any other event is awaited: losing a scene change is worse than waiting.
/// The await is only on that send, and a meter never takes it, so a meter
/// flood cannot sit in front of a request response.
async fn deliver_event(
    event: ObsEvent,
    event_tx: &mpsc::Sender<ObsEvent>,
    dropped_meters: &mut u64,
) {
    if !matches!(event, ObsEvent::InputVolumeMeters { .. }) {
        let _ = event_tx.send(event).await;
        return;
    }
    match event_tx.try_send(event) {
        Ok(()) => {}
        Err(mpsc::error::TrySendError::Full(_)) => {
            *dropped_meters = dropped_meters.saturating_add(1);
            debug!(
                dropped_meter_events = *dropped_meters,
                "dropped an InputVolumeMeters event because the event channel was full"
            );
        }
        Err(mpsc::error::TrySendError::Closed(_)) => {}
    }
}
