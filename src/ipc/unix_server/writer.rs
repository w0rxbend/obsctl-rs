//! The single writer of one session's socket: replies, errors and pushed events.

use tokio::sync::mpsc;
use tracing::warn;

use super::SessionControl;
use super::handlers::err_response;
use crate::ipc::codec::{FrameEncodeError, encode_framed};
use crate::ipc::protocol::{ErrorPayload, MAX_IPC_LINE_BYTES, PublicErrorCode, ServerMessage};

/// The one way a session answers its client.
///
/// The socket itself is owned by the write task, so everything a handler
/// wants to say is queued on this channel. Wrapping the sender keeps the
/// encoding, the size limit and the rejection shape in one place instead of
/// leaving each handler to remember them.
#[derive(Clone)]
pub(super) struct SessionWriter(pub(super) mpsc::Sender<String>);

impl SessionWriter {
    /// Encode one message and queue it for the client.
    pub(super) async fn send(&self, msg: &ServerMessage) {
        let encoded = match encode_framed(msg) {
            Ok(encoded) => encoded,
            Err(FrameEncodeError::Encode(error)) => {
                warn!("Failed to encode IPC message for client socket: {error}");
                return;
            }
            Err(FrameEncodeError::Oversized { len }) => {
                self.send_oversized_fallback(msg, len).await;
                return;
            }
        };

        if self.0.send(encoded).await.is_err() {
            warn!("Failed to queue IPC message for client socket");
        }
    }

    /// Queue an error response for one request.
    pub(super) async fn send_error(&self, id: String, code: PublicErrorCode, message: &str) {
        self.send(&err_response(id, code, message)).await;
    }

    /// Tell the client its request was rejected.
    ///
    /// Every rejection in this module also ends the session, so the `Close`
    /// that stops the read loop is part of this helper rather than a line each
    /// caller has to remember to write after it.
    pub(super) async fn reject(
        &self,
        id: String,
        code: PublicErrorCode,
        message: &str,
    ) -> SessionControl {
        self.send_error(id, code, message).await;
        SessionControl::Close
    }

    /// Deal with a message that will not fit in one frame.
    ///
    /// A client waiting on a response still needs an answer, so the response
    /// is replaced by a small protocol error carrying the same request id. A
    /// pushed event has nobody waiting on it and is dropped instead.
    pub(super) async fn send_oversized_fallback(&self, msg: &ServerMessage, len: usize) {
        let ServerMessage::Response { id, .. } = msg else {
            warn!("Dropping oversized IPC message ({len} > {MAX_IPC_LINE_BYTES} bytes)");
            return;
        };

        let fallback = ServerMessage::Response {
            id: id.clone(),
            ok: false,
            result: None,
            error: Some(ErrorPayload::new(
                PublicErrorCode::IpcProtocolError,
                "response frame too large",
            )),
        };

        match encode_framed(&fallback) {
            Ok(fallback_encoded) => {
                let _ = self.0.send(fallback_encoded).await;
            }
            Err(FrameEncodeError::Oversized { len }) => {
                warn!(
                    "Dropping oversized fallback IPC response ({len} > {MAX_IPC_LINE_BYTES} bytes)"
                )
            }
            Err(FrameEncodeError::Encode(error)) => {
                warn!("Failed to encode IPC fallback response: {error}")
            }
        }
    }
}
