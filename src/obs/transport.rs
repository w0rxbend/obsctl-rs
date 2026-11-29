//! Frames on the WebSocket: decoding incoming messages and encoding requests.

use futures_util::StreamExt;
use tokio_tungstenite::tungstenite::Message;

use crate::domain::errors::ObsctlError;
use crate::domain::result::Result;
use crate::obs::protocol::{OPCODE_REQUEST, ObsMessage, RequestData};

pub(super) type WsSink = futures_util::stream::SplitSink<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    Message,
>;

pub(super) type WsStream = futures_util::stream::SplitStream<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
>;

/// Decode one WebSocket frame into an OBS message.
///
/// `None` means the frame carried no OBS payload at all (a keep-alive Ping or
/// Pong, or a raw frame), so the caller should simply read the next one.
/// `Some(Err(..))` means the connection is unusable — it closed, or the payload
/// was not a parsable OBS message.
pub(super) fn decode_frame(msg: Message) -> Option<Result<ObsMessage>> {
    let parsed = match msg {
        Message::Text(text) => serde_json::from_str::<ObsMessage>(&text),
        Message::Binary(bin) => serde_json::from_slice::<ObsMessage>(&bin),
        Message::Close(_) => {
            return Some(Err(ObsctlError::ConnectionFailed(
                "WebSocket closed by peer".to_string(),
            )));
        }
        Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => return None,
    };
    Some(parsed.map_err(|e| ObsctlError::ConnectionFailed(format!("parse obs message: {e}"))))
}

pub(crate) async fn read_ws_message(stream: &mut WsStream) -> Result<ObsMessage> {
    while let Some(msg) = stream.next().await {
        match msg {
            Ok(frame) => {
                if let Some(decoded) = decode_frame(frame) {
                    return decoded;
                }
            }
            Err(e) => return Err(ObsctlError::ConnectionFailed(e.to_string())),
        }
    }
    Err(ObsctlError::ConnectionFailed(
        "WebSocket stream ended".to_string(),
    ))
}

/// Serializes one request into the obs-websocket op-6 (Request) frame text.
pub(super) fn encode_request(request: &RequestData) -> Result<String> {
    let d =
        serde_json::to_value(request).map_err(|e| ObsctlError::ObsRequestFailed(e.to_string()))?;
    serde_json::to_string(&ObsMessage {
        op: OPCODE_REQUEST,
        d,
    })
    .map_err(|e| ObsctlError::ObsRequestFailed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn encode_request_wraps_the_request_in_an_op_six_frame() {
        let text = encode_request(&RequestData {
            request_type: "GetVersion".to_string(),
            request_id: "req-1".to_string(),
            request_data: None,
        })
        .unwrap();

        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["op"], OPCODE_REQUEST);
        assert_eq!(parsed["d"]["requestId"], "req-1");
        assert_eq!(parsed["d"]["requestType"], "GetVersion");
        assert_eq!(parsed["d"].get("requestData"), None);
    }
}
