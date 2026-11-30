//! The single writer of one session's socket: replies, errors and pushed events.

use std::io::ErrorKind;
use std::sync::Arc;

use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tracing::warn;

use super::SessionControl;
use super::handlers::err_response;
use crate::ipc::broadcast::{BroadcastFrame, BroadcastHub};
use crate::ipc::codec::{FrameEncodeError, encode_framed};
use crate::ipc::protocol::{
    ErrorPayload, IPC_WRITE_TIMEOUT, MAX_IPC_LINE_BYTES, PublicErrorCode, ServerMessage, Topic,
};

/// Wire diagnostic substituted for a response that does not fit in one frame.
const RESPONSE_FRAME_TOO_LARGE: &str = "response frame too large";

/// Write one frame, and give up if the peer stops reading.
///
/// The session ends on `Err`. A stuck client must not pin a write task, and
/// the queue behind it, for the life of the daemon.
pub(super) async fn write_frame<W>(writer: &mut W, bytes: &[u8]) -> std::io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    match tokio::time::timeout(IPC_WRITE_TIMEOUT, writer.write_all(bytes)).await {
        Ok(result) => result,
        Err(_elapsed) => Err(std::io::Error::new(
            ErrorKind::TimedOut,
            "ipc write timed out",
        )),
    }
}

/// The one way a session answers its client.
///
/// The socket itself is owned by the write task, so everything a handler
/// wants to say is queued on this channel. Wrapping the sender keeps the
/// encoding, the size limit and the rejection shape in one place instead of
/// leaving each handler to remember them.
#[derive(Clone)]
pub(super) struct SessionWriter {
    tx: mpsc::Sender<Arc<str>>,
    hub: BroadcastHub,
}

impl SessionWriter {
    /// A writer that drops log notices. Unit tests that only check the socket
    /// queue use this; a live session uses [`Self::with_hub`].
    #[cfg(test)]
    pub(super) fn new(tx: mpsc::Sender<Arc<str>>) -> Self {
        Self::with_hub(tx, BroadcastHub::new())
    }

    pub(super) fn with_hub(tx: mpsc::Sender<Arc<str>>, hub: BroadcastHub) -> Self {
        Self { tx, hub }
    }

    /// The hub this session forwards. Subscribing here attaches to the same
    /// channels the daemon publishes on.
    pub(super) fn hub(&self) -> &BroadcastHub {
        &self.hub
    }

    /// Queue a frame that was encoded once for every subscriber.
    pub(super) async fn send_frame(&self, frame: &BroadcastFrame) {
        if self.tx.send(Arc::clone(frame.shared())).await.is_err() {
            warn!("Failed to queue IPC message for client socket");
        }
    }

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

        if self.tx.send(Arc::from(encoded)).await.is_err() {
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
        if let ServerMessage::Event {
            topic: Topic::State,
            ..
        } = msg
        {
            // The state frame cannot be delivered. A warn on the logs topic is
            // what a subscriber sees instead of a silent stall.
            self.hub.reject_oversized_state(len);
            return;
        }

        let ServerMessage::Response { id, .. } = msg else {
            warn!("Dropping oversized IPC message ({len} > {MAX_IPC_LINE_BYTES} bytes)");
            return;
        };

        let fallback = ServerMessage::failure(
            id.clone(),
            ErrorPayload::new(PublicErrorCode::IpcProtocolError, RESPONSE_FRAME_TOO_LARGE),
        );

        match encode_framed(&fallback) {
            Ok(fallback_encoded) => {
                let _ = self.tx.send(Arc::from(fallback_encoded)).await;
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

#[cfg(test)]
mod tests {
    use std::pin::Pin;
    use std::sync::Arc;
    use std::task::{Context, Poll};

    use tokio::io::{AsyncReadExt, AsyncWrite, duplex};

    use super::*;
    use crate::ipc::protocol::Topic;

    struct StuckWrite;

    impl AsyncWrite for StuckWrite {
        fn poll_write(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            _buf: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            Poll::Pending
        }

        fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Pending
        }

        fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn write_frame_writes_the_bytes() {
        let (mut reader, mut writer) = duplex(64);
        write_frame(&mut writer, b"ok\n").await.unwrap();
        drop(writer);
        let mut got = Vec::new();
        reader.read_to_end(&mut got).await.unwrap();
        assert_eq!(got, b"ok\n");
    }

    /// Paused time advances to the write budget. A writer that never accepts
    /// a byte must come back as a timeout instead of pinning the session.
    #[tokio::test(start_paused = true)]
    async fn a_stuck_socket_write_ends_at_the_write_timeout() {
        let mut sink = StuckWrite;
        let write = write_frame(&mut sink, b"{\"ok\":false}\n");
        let result =
            tokio::time::timeout(IPC_WRITE_TIMEOUT + std::time::Duration::from_secs(1), write)
                .await;
        let error = result.expect("write did not time out").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    }

    #[tokio::test]
    async fn an_oversized_state_event_warns_on_the_logs_topic() {
        let (write_tx, mut write_rx) = tokio::sync::mpsc::channel::<Arc<str>>(4);
        let hub = BroadcastHub::new();
        let mut logs = hub.subscribe(Topic::Logs);
        let writer = SessionWriter::with_hub(write_tx, hub);
        let huge = "x".repeat(MAX_IPC_LINE_BYTES);

        writer
            .send(&ServerMessage::Event {
                topic: Topic::State,
                data: serde_json::json!({ "data": huge }),
            })
            .await;

        assert!(
            write_rx.try_recv().is_err(),
            "the state frame must not be queued"
        );
        let ServerMessage::Event { topic, data } = logs
            .try_recv()
            .expect("a warning log")
            .decode()
            .expect("log frame")
        else {
            panic!("expected a log event");
        };
        assert_eq!(topic, Topic::Logs);
        assert_eq!(data["level"], "warn");
        let message = data["message"].as_str().expect("log message");
        assert!(
            message.contains("state snapshot exceeds the frame limit"),
            "{message}"
        );
        assert!(
            message.contains(&MAX_IPC_LINE_BYTES.to_string()),
            "{message}"
        );
    }

    #[tokio::test]
    async fn an_oversized_non_state_event_is_dropped_without_a_log() {
        let (write_tx, mut write_rx) = tokio::sync::mpsc::channel::<Arc<str>>(4);
        let hub = BroadcastHub::new();
        let mut logs = hub.subscribe(Topic::Logs);
        let writer = SessionWriter::with_hub(write_tx, hub);

        writer
            .send(&ServerMessage::Event {
                topic: Topic::Logs,
                data: serde_json::json!({ "data": "x".repeat(MAX_IPC_LINE_BYTES) }),
            })
            .await;

        assert!(write_rx.try_recv().is_err());
        assert!(logs.try_recv().is_err());
    }
}
