//! The single writer of one session's socket: replies, errors and pushed events.

use std::io::ErrorKind;

use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tracing::warn;

use super::SessionControl;
use super::handlers::err_response;
use crate::ipc::codec::{FrameEncodeError, encode_framed};
use crate::ipc::protocol::{
    ErrorPayload, IPC_WRITE_TIMEOUT, MAX_IPC_LINE_BYTES, PublicErrorCode, ServerMessage,
};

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

        let fallback = ServerMessage::failure(
            id.clone(),
            ErrorPayload::new(
                PublicErrorCode::IpcProtocolError,
                "response frame too large",
            ),
        );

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

#[cfg(test)]
mod tests {
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use tokio::io::{AsyncReadExt, AsyncWrite, duplex};

    use super::*;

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
}
