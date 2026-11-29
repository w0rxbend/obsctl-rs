//! obs-websocket 5.x frames and the server side of the handshake.

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

use super::FakeObsAuth;

const OPCODE_HELLO: u8 = 0;
const OPCODE_IDENTIFY: u8 = 1;
const OPCODE_IDENTIFIED: u8 = 2;
const OPCODE_REQUEST: u8 = 6;
const OPCODE_REQUEST_RESPONSE: u8 = 7;
const OPCODE_EVENT: u8 = 5;

const AUTH_SALT: &str = "PZVbYpvAnZut2SS3k3tnTQ==";
const AUTH_CHALLENGE: &str = "lfYW3AhFLp2YcILmwSQ9rSFRIiEQgxuEk5hSyQ3XGaQ=";

/// obs-websocket `RequestStatus` codes used by the fake.
const STATUS_SUCCESS: u32 = 100;
const STATUS_UNKNOWN_REQUEST_TYPE: u32 = 204;
const STATUS_GENERIC_FAILURE: u32 = 400;

pub(super) type WsSink = futures_util::stream::SplitSink<WebSocketStream<TcpStream>, Message>;
pub(super) type WsSource = futures_util::stream::SplitStream<WebSocketStream<TcpStream>>;

/// Run the obs-websocket 5.x handshake — Hello, Identify, optional auth
/// check, Identified. `None` means the connection is finished.
pub(super) async fn run_handshake(
    sink: &mut WsSink,
    source: &mut WsSource,
    auth: &FakeObsAuth,
    hello_padding_bytes: usize,
) -> Option<()> {
    sink.send(text(hello_message(auth, hello_padding_bytes)))
        .await
        .ok()?;

    let identify = receive_identify(source).await?;
    if identify.get("op").and_then(Value::as_u64) != Some(u64::from(OPCODE_IDENTIFY)) {
        return None;
    }

    if !auth_accepted(&identify, auth) {
        // Close without Identified — the client will fail.
        let _ = sink.send(Message::Close(None)).await;
        return None;
    }

    let identified = json!({
        "op": OPCODE_IDENTIFIED,
        "d": { "negotiatedRpcVersion": 1 }
    });
    sink.send(text(identified)).await.ok()?;
    Some(())
}

fn hello_message(auth: &FakeObsAuth, hello_padding_bytes: usize) -> Value {
    let mut hello = json!({
        "op": OPCODE_HELLO,
        "d": {
            "obsWebSocketVersion": "5.0.0",
            "rpcVersion": 1,
        }
    });
    if let FakeObsAuth::Password(_) = auth {
        hello["d"]["authentication"] = json!({
            "challenge": AUTH_CHALLENGE,
            "salt": AUTH_SALT,
        });
    }
    if hello_padding_bytes > 0 {
        // Ignored by the client decoder. Present only to push the frame over a cap.
        hello["d"]["padding"] = Value::String("a".repeat(hello_padding_bytes));
    }
    hello
}

async fn receive_identify(source: &mut WsSource) -> Option<Value> {
    let raw = loop {
        match source.next().await {
            Some(Ok(Message::Text(t))) => break t,
            Some(Ok(Message::Binary(b))) => break String::from_utf8(b).unwrap_or_default(),
            Some(Ok(_)) => continue,
            _ => return None,
        }
    };
    serde_json::from_str(&raw).ok()
}

fn auth_accepted(identify: &Value, auth: &FakeObsAuth) -> bool {
    let FakeObsAuth::Password(password) = auth else {
        return true;
    };
    let provided = identify
        .get("d")
        .and_then(|d| d.get("authentication"))
        .and_then(Value::as_str)
        .unwrap_or("");
    provided == obsctl_rs::obs::auth::compute_authentication(password, AUTH_SALT, AUTH_CHALLENGE)
}

pub(super) fn event_frame(event: &Value) -> Message {
    text(json!({ "op": OPCODE_EVENT, "d": event }))
}

/// One request the client sent, as the fake reads it.
pub(super) struct Request {
    pub request_type: String,
    pub request_id: String,
    pub data: Value,
}

/// Parse an incoming frame; `None` for anything that is not a request.
pub(super) fn parse_request(text: &str) -> Option<Request> {
    let frame: Value = serde_json::from_str(text).ok()?;
    if frame.get("op").and_then(Value::as_u64) != Some(u64::from(OPCODE_REQUEST)) {
        return None;
    }
    let d = frame.get("d")?;
    let field = |name: &str| {
        d.get(name)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    Some(Request {
        request_type: field("requestType"),
        request_id: field("requestId"),
        data: d.get("requestData").cloned().unwrap_or(Value::Null),
    })
}

/// How the fake answers one request.
pub(super) enum Reply {
    Success(Value),
    Failure(Option<String>),
    UnknownRequestType,
}

pub(super) fn response_frame(request: &Request, reply: Reply) -> Message {
    let (result, code, comment, data) = match reply {
        Reply::Success(data) => (true, STATUS_SUCCESS, None, data),
        Reply::Failure(comment) => (false, STATUS_GENERIC_FAILURE, comment, Value::Null),
        Reply::UnknownRequestType => (
            false,
            STATUS_UNKNOWN_REQUEST_TYPE,
            Some(format!(
                "Your request type is not valid: {}",
                request.request_type
            )),
            Value::Null,
        ),
    };
    text(json!({
        "op": OPCODE_REQUEST_RESPONSE,
        "d": {
            "requestType": request.request_type,
            "requestId": request.request_id,
            "requestStatus": {
                "result": result,
                "code": code,
                "comment": comment,
            },
            "responseData": data,
        }
    }))
}

fn text(frame: Value) -> Message {
    Message::Text(frame.to_string())
}
