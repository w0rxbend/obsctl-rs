//! The daemon's IPC server: binding the socket and the accept loop. Each
//! connection runs in `connection`, its frames are handled in `handlers`, and
//! its socket is written by `writer`.

mod connection;
mod handlers;
mod writer;

use std::path::Path;
use std::sync::Arc;

use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;
use tracing::{error, warn};

use crate::ipc::broadcast::BroadcastHub;
use crate::ipc::client_registry::ClientRegistry;
use crate::ipc::codec::encode_framed;
use crate::ipc::dispatch::CommandLanes;
use crate::ipc::protocol::{
    ErrorPayload, MAX_IPC_SESSIONS, PublicErrorCode, SESSION_CAP_REQUEST_ID, ServerMessage,
};
use crate::ipc::socket_path::bind_private_listener;
use crate::support::process::current_uid;

use self::connection::{AcceptedSession, run_session};
use self::writer::write_frame;

const SESSION_CAP_MESSAGE: &str = "too many IPC sessions";

pub struct IpcServer {
    listener: UnixListener,
    hub: Arc<BroadcastHub>,
    registry: ClientRegistry,
    sessions: Arc<Semaphore>,
}

const STATE_INIT_REQUEST_ID: &str = "state-init";

/// What the read loop should do after handling one client frame.
///
/// The handlers below decide both what to answer and whether the connection
/// survives the answer; this names that second decision so a caller reads
/// `SessionControl::Close` instead of an unexplained `false`.
#[derive(Debug, PartialEq, Eq)]
enum SessionControl {
    Continue,
    Close,
}

impl IpcServer {
    pub fn bind(path: &Path, hub: Arc<BroadcastHub>) -> std::io::Result<Self> {
        Self::bind_with_registry(path, hub, ClientRegistry::new())
    }

    pub fn bind_with_registry(
        path: &Path,
        hub: Arc<BroadcastHub>,
        registry: ClientRegistry,
    ) -> std::io::Result<Self> {
        let listener = bind_private_listener(path)?;
        Ok(Self {
            listener,
            hub,
            registry,
            sessions: Arc::new(Semaphore::new(MAX_IPC_SESSIONS)),
        })
    }

    /// Run the accept loop until `shutdown` fires.
    ///
    /// `lanes` is asked for a fresh sender per accepted connection rather than
    /// being handed one sender to clone, because who receives a session's
    /// commands is what decides the order they run in: see
    /// [`CommandLanes`].
    ///
    /// A transient `accept` failure (out of file descriptors or memory, a
    /// connection aborted before it was accepted) is logged and retried after
    /// a short, growing pause rather than ending the loop, and with it the
    /// daemon, with a success exit code. Any other failure is returned, so the
    /// daemon can exit non-zero and a service manager can restart it.
    pub async fn run(
        self,
        lanes: impl CommandLanes,
        mut shutdown: watch::Receiver<bool>,
    ) -> AcceptLoopEnd {
        let mut sessions = JoinSet::new();
        let result = self
            .accept_until_shutdown(&lanes, &mut shutdown, &mut sessions)
            .await;
        AcceptLoopEnd { result, sessions }
    }

    async fn accept_until_shutdown(
        &self,
        lanes: &impl CommandLanes,
        shutdown: &mut watch::Receiver<bool>,
        sessions: &mut JoinSet<()>,
    ) -> std::io::Result<()> {
        let mut backoff = AcceptBackoff::default();
        loop {
            tokio::select! {
                result = self.listener.accept() => {
                    match result {
                        Ok((stream, _)) => {
                            backoff.reset();
                            if !peer_is_daemon_user(&stream) {
                                continue;
                            }
                            match Arc::clone(&self.sessions).try_acquire_owned() {
                                Ok(permit) => {
                                    let hub = Arc::clone(&self.hub);
                                    let command_tx = lanes.open_lane();
                                    let registry = self.registry.clone();
                                    // Finished sessions are joined as new ones arrive,
                                    // so the set holds live connections only.
                                    while sessions.try_join_next().is_some() {}
                                    sessions.spawn(run_session(AcceptedSession {
                                        stream,
                                        hub,
                                        command_tx,
                                        registry,
                                        permit,
                                        shutdown: shutdown.clone(),
                                    }));
                                }
                                Err(_exhausted) => refuse_over_cap(stream).await,
                            }
                        }
                        Err(e) if accept_error_is_transient(&e) => {
                            let pause = backoff.next_pause();
                            warn!("IPC accept failed, retrying in {pause:?}: {e}");
                            tokio::select! {
                                _ = tokio::time::sleep(pause) => {}
                                () = shutdown_requested(shutdown) => return Ok(()),
                            }
                        }
                        Err(e) => {
                            error!("IPC accept error: {e}");
                            return Err(e);
                        }
                    }
                }
                () = shutdown_requested(shutdown) => return Ok(()),
            }
        }
    }
}

/// How the accept loop ended, and the sessions still running when it did.
///
/// The sessions are handed back rather than awaited here, so the daemon can
/// join them under the same deadline as the rest of its shutdown.
#[must_use]
pub struct AcceptLoopEnd {
    /// `Ok` when shutdown was requested; the fatal accept error otherwise.
    pub result: std::io::Result<()>,
    /// Every session observes the same shutdown signal and closes on it.
    pub sessions: JoinSet<()>,
}

/// Resolve once shutdown is requested. A shutdown sender that is gone without
/// having asked for shutdown is not a request, and must not wake every
/// waiter in a loop, so that case never resolves.
async fn shutdown_requested(shutdown: &mut watch::Receiver<bool>) {
    if shutdown.wait_for(|requested| *requested).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// Whether an `accept(2)` failure is one the next call may not repeat.
fn accept_error_is_transient(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::ConnectionAborted
        || matches!(
            error.raw_os_error(),
            Some(libc::EMFILE | libc::ENFILE | libc::ENOBUFS | libc::ENOMEM | libc::ECONNABORTED)
        )
}

/// The pause after consecutive transient accept failures: 50 ms, doubling up
/// to 500 ms, back to 50 ms after a successful accept.
#[derive(Default)]
struct AcceptBackoff {
    failures: u32,
}

impl AcceptBackoff {
    const FIRST: std::time::Duration = std::time::Duration::from_millis(50);
    const CAP: std::time::Duration = std::time::Duration::from_millis(500);

    fn next_pause(&mut self) -> std::time::Duration {
        let pause = Self::FIRST.saturating_mul(1 << self.failures.min(4));
        self.failures = self.failures.saturating_add(1);
        pause.min(Self::CAP)
    }

    fn reset(&mut self) {
        self.failures = 0;
    }
}

/// Same-uid peers only. Root is not a special case: a different uid is refused.
pub(super) fn peer_allowed(peer_uid: u32, own_uid: u32) -> bool {
    peer_uid == own_uid
}

fn peer_is_daemon_user(stream: &UnixStream) -> bool {
    match stream.peer_cred() {
        Ok(cred) if peer_allowed(cred.uid(), current_uid()) => true,
        Ok(cred) => {
            warn!(
                "refusing IPC peer uid {} pid {:?} (daemon uid {})",
                cred.uid(),
                cred.pid(),
                current_uid()
            );
            false
        }
        Err(error) => {
            warn!("refusing IPC peer with unreadable credentials: {error}");
            false
        }
    }
}

/// The cap is full. One framed `SERVER_UNAVAILABLE`, then the stream is
/// dropped. A peer that is not reading loses the frame once the write budget
/// is spent; the slot stays free either way.
async fn refuse_over_cap(mut stream: UnixStream) {
    warn!("refusing IPC connection: session cap of {MAX_IPC_SESSIONS} reached");
    let message = ServerMessage::failure(
        SESSION_CAP_REQUEST_ID.to_string(),
        ErrorPayload::new(PublicErrorCode::ServerUnavailable, SESSION_CAP_MESSAGE),
    );
    let Ok(frame) = encode_framed(&message) else {
        warn!("session-cap refusal was not encoded");
        return;
    };
    // `try_write` reports the socket as not ready until the driver has polled
    // it, which drops the frame on a brand-new connection. The timed write
    // waits for readiness and still cannot sit here past the write budget.
    if let Err(error) = write_frame(&mut stream, frame.as_bytes()).await {
        warn!("session-cap refusal was not written: {error}");
    }
}

#[cfg(test)]
mod tests {

    use super::connection::SessionReceivers;
    use super::handlers::{SessionContext, handle_line};
    use super::writer::SessionWriter;
    use crate::ipc::broadcast::BroadcastHub;
    use crate::ipc::codec::decode;
    use crate::ipc::dispatch::CommandDispatch;
    use crate::ipc::protocol::{
        ClientMessage, CommandPayload, MAX_IPC_LINE_BYTES, PublicErrorCode, ServerCommand,
        ServerMessage, Topic,
    };

    use super::*;
    use crate::ipc::protocol::{MAX_SUBSCRIBE_TOPICS, TOPIC_EVENTS, TOPIC_LOGS, TOPIC_STATE};
    use std::sync::Arc;
    use tokio::sync::mpsc;

    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    /// Decode a wire frame and assert it is an `IPC_PROTOCOL_ERROR` response
    /// carrying `expected_id`.
    fn assert_ipc_protocol_error(frame: &str, expected_id: &str) {
        let msg = decode::<ServerMessage>(frame).unwrap();
        assert_ipc_protocol_error_message(msg, expected_id);
    }

    /// Assert an already-decoded message is an `IPC_PROTOCOL_ERROR` response
    /// carrying `expected_id`.
    fn assert_ipc_protocol_error_message(message: ServerMessage, expected_id: &str) {
        match message {
            ServerMessage::Response { id, ok, error, .. } => {
                assert_eq!(id, expected_id);
                assert!(!ok);
                assert_eq!(
                    error.unwrap().code,
                    PublicErrorCode::IpcProtocolError.as_str().to_string()
                );
            }
            _ => panic!("expected protocol response"),
        }
    }

    #[tokio::test]
    async fn bind_and_accept() {
        let dir = crate::test_support::fs::private_tempdir();
        let socket_path = dir.path().join("test.sock");
        let hub = Arc::new(BroadcastHub::new());
        let server = IpcServer::bind(&socket_path, hub).unwrap();
        assert!(socket_path.exists());
        let metadata = std::fs::metadata(&socket_path).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        drop(server);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn bind_rejects_symlink_parent() {
        let dir = crate::test_support::fs::private_tempdir();
        let parent = dir.path().join("parent");
        std::fs::create_dir(&parent).unwrap();
        let linked_parent = dir.path().join("linked-parent");
        symlink(&parent, &linked_parent).unwrap();

        let socket_path = linked_parent.join("obsctl.sock");
        let hub = Arc::new(BroadcastHub::new());
        let err = IpcServer::bind(&socket_path, hub).err().unwrap();
        assert_eq!(
            err.to_string(),
            "unsafe socket path: socket path is symbolic link"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn bind_rejects_world_writable_parent() {
        let dir = crate::test_support::fs::private_tempdir();
        let parent = dir.path().join("private");
        std::fs::create_dir(&parent).unwrap();
        crate::test_support::fs::set_permissions_for_test(&parent, 0o777);
        let socket_path = parent.join("obsctl.sock");

        let hub = Arc::new(BroadcastHub::new());
        let err = IpcServer::bind(&socket_path, hub).err().unwrap();
        let message = err.to_string();
        assert!(
            message.starts_with("unsafe socket path: path is not a private directory"),
            "the first path check rejects the parent: {message}"
        );
    }

    #[tokio::test]
    async fn reject_empty_subscribe() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionReceivers::default();

        let handled = handle_line(
            &serde_json::to_string(&ClientMessage::Subscribe {
                id: "sub-1".to_string(),
                topics: vec![],
            })
            .unwrap(),
            &mut subs,
            &SessionContext {
                command_tx: &command_tx,
                writer: &writer,
            },
        )
        .await;
        assert_eq!(handled, SessionControl::Close);

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "sub-1");
        assert!(resp.contains("topics list must not be empty"), "{resp}");
    }

    #[tokio::test]
    async fn reject_too_many_subscribe_topics() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionReceivers::default();

        let topics = (0..=MAX_SUBSCRIBE_TOPICS)
            .map(|idx| format!("topic-{idx}"))
            .collect::<Vec<_>>();
        let handled = handle_line(
            &serde_json::to_string(&ClientMessage::Subscribe {
                id: "sub-2".to_string(),
                topics,
            })
            .unwrap(),
            &mut subs,
            &SessionContext {
                command_tx: &command_tx,
                writer: &writer,
            },
        )
        .await;
        assert_eq!(handled, SessionControl::Close);

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "sub-2");
        assert!(
            resp.contains("too many topics in subscribe request"),
            "{resp}"
        );
    }

    #[tokio::test]
    async fn deduplicate_subscribe_topics_in_ack() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);
        let (command_tx, command_rx) = mpsc::channel::<CommandDispatch>(4);
        // The snapshot fetch is awaited. Nothing here answers it, so close
        // the lane: an unreachable executor is skipped and the ack still goes out.
        drop(command_rx);
        let mut subs = SessionReceivers::default();

        let handled = handle_line(
            &serde_json::to_string(&ClientMessage::Subscribe {
                id: "sub-3".to_string(),
                topics: vec![
                    TOPIC_STATE.to_string(),
                    TOPIC_STATE.to_string(),
                    TOPIC_EVENTS.to_string(),
                    TOPIC_LOGS.to_string(),
                    TOPIC_EVENTS.to_string(),
                ],
            })
            .unwrap(),
            &mut subs,
            &SessionContext {
                command_tx: &command_tx,
                writer: &writer,
            },
        )
        .await;
        assert_eq!(handled, SessionControl::Continue);

        let resp = write_rx.recv().await.unwrap();
        let msg = decode::<ServerMessage>(&resp).unwrap();
        let response_subscribed = match msg {
            ServerMessage::Response { id, ok, result, .. } => {
                assert_eq!(id, "sub-3");
                assert!(ok);
                result.expect("missing result")
            }
            _ => panic!("expected subscribe ack response"),
        };

        let subscribed = response_subscribed
            .get("subscribed")
            .and_then(|v| v.as_array())
            .expect("subscribed field missing");
        assert_eq!(
            subscribed
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect::<Vec<_>>(),
            vec![TOPIC_STATE, TOPIC_EVENTS, TOPIC_LOGS]
        );
        assert!(subs.contains(Topic::State));
        assert!(subs.contains(Topic::Events));
        assert!(subs.contains(Topic::Logs));
    }

    #[tokio::test]
    async fn oversized_response_message_uses_protocol_error_fallback() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);

        let huge = "x".repeat(MAX_IPC_LINE_BYTES);
        writer
            .send(&ServerMessage::Response {
                id: "oversized-1".to_string(),
                ok: true,
                result: Some(serde_json::json!({ "data": huge })),
                error: None,
            })
            .await;

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "oversized-1");
        assert!(resp.contains("response frame too large"), "{resp}");
        assert!(resp.len() <= MAX_IPC_LINE_BYTES);
    }

    #[tokio::test]
    async fn oversized_event_is_dropped() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);
        let huge = "x".repeat(MAX_IPC_LINE_BYTES);

        writer
            .send(&ServerMessage::Event {
                topic: Topic::Logs,
                data: serde_json::json!({ "data": huge }),
            })
            .await;

        assert!(write_rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn reject_command_with_invalid_request_id() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionReceivers::default();

        let handled = handle_line(
            &serde_json::to_string(&ClientMessage::Command {
                id: "has space".to_string(),
                command: CommandPayload {
                    name: "ping".to_string(),
                    args: serde_json::json!({}),
                },
            })
            .unwrap(),
            &mut subs,
            &SessionContext {
                command_tx: &command_tx,
                writer: &writer,
            },
        )
        .await;
        assert_eq!(handled, SessionControl::Close);

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "invalid-id");
        assert!(
            !resp.contains("has space"),
            "the invalid id must not be echoed: {resp}"
        );
        assert!(
            resp.contains("request id must not contain whitespace"),
            "{resp}"
        );
    }

    #[tokio::test]
    async fn reject_subscribe_with_invalid_request_id() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionReceivers::default();

        let handled = handle_line(
            &serde_json::to_string(&ClientMessage::Subscribe {
                id: "bad\nid".to_string(),
                topics: vec![TOPIC_STATE.to_string()],
            })
            .unwrap(),
            &mut subs,
            &SessionContext {
                command_tx: &command_tx,
                writer: &writer,
            },
        )
        .await;
        assert_eq!(handled, SessionControl::Close);
        assert!(!subs.contains(Topic::State));

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "invalid-id");
        assert!(
            resp.contains("request id must not contain control characters"),
            "{resp}"
        );
        assert!(!resp.contains("bad"), "{resp}");
    }

    #[tokio::test]
    async fn malformed_frame_is_protocol_error_with_empty_id() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionReceivers::default();

        let handled = handle_line(
            "not-json",
            &mut subs,
            &SessionContext {
                command_tx: &command_tx,
                writer: &writer,
            },
        )
        .await;
        assert_eq!(handled, SessionControl::Close);

        let resp = tokio::time::timeout(std::time::Duration::from_secs(1), write_rx.recv())
            .await
            .expect("malformed frame produced no response")
            .unwrap();
        assert_ipc_protocol_error(&resp, "");
        assert!(resp.contains("malformed IPC message"), "{resp}");
    }

    #[tokio::test]
    async fn reject_command_with_invalid_command_name() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionReceivers::default();

        let handled = handle_line(
            &serde_json::to_string(&ClientMessage::Command {
                id: "cmd-1".to_string(),
                command: CommandPayload {
                    name: "has space".to_string(),
                    args: serde_json::json!({}),
                },
            })
            .unwrap(),
            &mut subs,
            &SessionContext {
                command_tx: &command_tx,
                writer: &writer,
            },
        )
        .await;
        assert_eq!(handled, SessionControl::Close);

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "cmd-1");
    }

    #[tokio::test]
    async fn reject_command_when_handler_is_unavailable() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);
        let (command_tx, command_rx) = mpsc::channel::<CommandDispatch>(1);
        drop(command_rx);
        let mut subs = SessionReceivers::default();

        let handled = handle_line(
            &serde_json::to_string(&ClientMessage::Command {
                id: "cmd-2".to_string(),
                command: CommandPayload {
                    name: "ping".to_string(),
                    args: serde_json::json!({}),
                },
            })
            .unwrap(),
            &mut subs,
            &SessionContext {
                command_tx: &command_tx,
                writer: &writer,
            },
        )
        .await;
        assert_eq!(handled, SessionControl::Close);

        let resp = write_rx.recv().await.unwrap();
        let msg = decode::<ServerMessage>(&resp).unwrap();
        match msg {
            ServerMessage::Response { id, ok, error, .. } => {
                assert_eq!(id, "cmd-2");
                assert!(!ok);
                let error = error.expect("missing error");
                assert_eq!(error.code, PublicErrorCode::ServerError.as_str());
                assert_eq!(error.message, "command handler unavailable");
            }
            _ => panic!("expected response"),
        }
    }

    #[tokio::test]
    async fn a_dropped_command_handler_answers_with_the_wire_diagnostic() {
        let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(4);
        let writer = SessionWriter::new(write_tx);
        let (command_tx, mut command_rx) = mpsc::channel::<CommandDispatch>(1);
        let mut subs = SessionReceivers::default();

        let handled = handle_line(
            &serde_json::to_string(&ClientMessage::Command {
                id: "cmd-3".to_string(),
                command: CommandPayload {
                    name: "ping".to_string(),
                    args: serde_json::json!({}),
                },
            })
            .unwrap(),
            &mut subs,
            &SessionContext {
                command_tx: &command_tx,
                writer: &writer,
            },
        )
        .await;
        assert_eq!(handled, SessionControl::Continue);

        let dispatch = command_rx.recv().await.expect("command was dispatched");
        drop(dispatch.reply);

        let resp = write_rx.recv().await.unwrap();
        let msg = decode::<ServerMessage>(&resp).unwrap();
        match msg {
            ServerMessage::Response { id, ok, error, .. } => {
                assert_eq!(id, "cmd-3");
                assert!(!ok);
                let error = error.expect("missing error");
                assert_eq!(error.code, PublicErrorCode::ServerError.as_str());
                assert_eq!(error.message, "command handler dropped");
            }
            _ => panic!("expected response"),
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn drop_client_frame_without_newline_delimiter() {
        use crate::ipc::protocol::{ClientMessage, CommandPayload};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixStream;
        use tokio::sync::watch;
        use tokio::time::{Duration, timeout};

        let dir = crate::test_support::fs::private_tempdir();
        let socket_path = dir.path().join("server.sock");
        let hub = Arc::new(BroadcastHub::new());
        let server = IpcServer::bind(&socket_path, hub).unwrap();
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let server_handle = tokio::spawn(server.run(command_tx, shutdown_rx));

        let mut stream = UnixStream::connect(&socket_path).await.unwrap();
        let malformed = serde_json::to_string(&ClientMessage::Command {
            id: "missing-newline".to_string(),
            command: CommandPayload {
                name: "ping".to_string(),
                args: serde_json::json!({}),
            },
        })
        .unwrap();
        stream.write_all(malformed.as_bytes()).await.unwrap();
        stream.shutdown().await.unwrap();

        let mut buf = [0u8; 1];
        let n = timeout(Duration::from_millis(200), stream.read(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(n, 0);

        shutdown_tx.send(true).unwrap();
        server_handle
            .await
            .unwrap()
            .result
            .expect("a requested shutdown ends the loop cleanly");
    }
    /// A frame split across two writes, with a broadcast arriving in between,
    /// must still be understood.
    ///
    /// This is the cancellation case. The session's read sits inside a
    /// `select!`; when the logs branch wins the race mid-frame the read future
    /// is dropped. A `read_line` there would discard what it had already read,
    /// losing the first half of the command and parsing the second half as a
    /// whole frame — which is not valid JSON, so the client would be dropped.
    /// Publishing a log between the two writes is what forces that race
    /// deterministically.
    #[tokio::test]
    async fn command_split_around_a_broadcast_is_reassembled() {
        use crate::ipc::protocol::{ClientMessage, CommandPayload, LogEvent, LogLevel};
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt, BufReader as TokioBufReader};
        use tokio::net::UnixStream;
        use tokio::sync::watch;
        use tokio::time::{Duration, timeout};

        let dir = crate::test_support::fs::private_tempdir();
        let socket_path = dir.path().join("server.sock");
        let hub = Arc::new(BroadcastHub::new());
        let server = IpcServer::bind(&socket_path, Arc::clone(&hub)).unwrap();
        let (command_tx, mut command_rx) = mpsc::channel::<CommandDispatch>(4);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let server_handle = tokio::spawn(server.run(command_tx, shutdown_rx));

        tokio::spawn(async move {
            while let Some(dispatch) = command_rx.recv().await {
                let _ = dispatch
                    .reply
                    .send(Ok(serde_json::json!({ "message": "pong" })));
            }
        });

        let stream = UnixStream::connect(&socket_path).await.unwrap();
        let (read_half, mut write_half) = stream.into_split();
        let mut lines = TokioBufReader::new(read_half).lines();

        // Subscribe to logs so the broadcast branch of the session's `select!`
        // is armed and can win the race against the half-read frame.
        let subscribe = serde_json::to_string(&ClientMessage::Subscribe {
            id: "sub".to_string(),
            topics: vec![TOPIC_LOGS.to_string()],
        })
        .unwrap();
        write_half
            .write_all(format!("{subscribe}\n").as_bytes())
            .await
            .unwrap();
        let ack = timeout(Duration::from_secs(2), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(ack.contains("subscribed"), "unexpected ack: {ack}");

        let frame = format!(
            "{}\n",
            serde_json::to_string(&ClientMessage::Command {
                id: "split-frame".to_string(),
                command: CommandPayload::simple(ServerCommand::Ping),
            })
            .unwrap()
        );
        let (head, tail) = frame.split_at(frame.len() / 2);

        write_half.write_all(head.as_bytes()).await.unwrap();
        write_half.flush().await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;

        // Cancel the in-flight read.
        hub.publish_log(LogEvent::new(LogLevel::Info, "interleaved"));
        tokio::time::sleep(Duration::from_millis(50)).await;

        write_half.write_all(tail.as_bytes()).await.unwrap();
        write_half.flush().await.unwrap();

        // The log event arrives first; the command reply must still follow.
        let mut reply = None;
        for _ in 0..4 {
            let line = timeout(Duration::from_secs(2), lines.next_line())
                .await
                .expect("session went quiet after a split frame")
                .unwrap();
            match line {
                Some(line) if line.contains("split-frame") => {
                    reply = Some(line);
                    break;
                }
                Some(_) => continue,
                None => break,
            }
        }
        assert!(
            reply.is_some(),
            "the half of the frame read before the broadcast was lost"
        );

        shutdown_tx.send(true).unwrap();
        server_handle
            .await
            .unwrap()
            .result
            .expect("a requested shutdown ends the loop cleanly");
    }

    /// An unterminated frame must be cut off at the size cap rather than
    /// allowed to grow the session's buffer without bound.
    #[tokio::test]
    async fn oversized_unterminated_frame_drops_the_client() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixStream;
        use tokio::sync::watch;
        use tokio::time::{Duration, timeout};

        let dir = crate::test_support::fs::private_tempdir();
        let socket_path = dir.path().join("server.sock");
        let hub = Arc::new(BroadcastHub::new());
        let server = IpcServer::bind(&socket_path, hub).unwrap();
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let server_handle = tokio::spawn(server.run(command_tx, shutdown_rx));

        let mut stream = UnixStream::connect(&socket_path).await.unwrap();
        // No newline anywhere, comfortably past the cap.
        let flood = vec![b'a'; MAX_IPC_LINE_BYTES * 2];
        // The peer may be dropped mid-write once the server gives up, which is
        // the behaviour under test rather than a failure.
        let _ = stream.write_all(&flood).await;

        let mut buf = [0u8; 1];
        let n = timeout(Duration::from_secs(2), stream.read(&mut buf))
            .await
            .expect("server never dropped an oversized frame")
            .unwrap_or(0);
        assert_eq!(n, 0, "expected the session to close");

        shutdown_tx.send(true).unwrap();
        server_handle
            .await
            .unwrap()
            .result
            .expect("a requested shutdown ends the loop cleanly");
    }

    #[test]
    fn resource_exhaustion_and_aborted_connections_are_transient() {
        for errno in [
            libc::EMFILE,
            libc::ENFILE,
            libc::ENOBUFS,
            libc::ENOMEM,
            libc::ECONNABORTED,
        ] {
            let error = std::io::Error::from_raw_os_error(errno);
            assert!(accept_error_is_transient(&error), "{error}");
        }
        let aborted = std::io::Error::from(std::io::ErrorKind::ConnectionAborted);
        assert!(accept_error_is_transient(&aborted));
    }

    #[test]
    fn other_accept_errors_are_fatal() {
        for errno in [libc::EBADF, libc::EINVAL, libc::ENOTSOCK] {
            let error = std::io::Error::from_raw_os_error(errno);
            assert!(!accept_error_is_transient(&error), "{error}");
        }
    }

    #[test]
    fn peer_allowed_requires_the_daemon_uid() {
        assert!(peer_allowed(10, 10));
        assert!(!peer_allowed(0, 10), "root is not exempt");
        assert!(!peer_allowed(10, 0));
        assert!(!peer_allowed(10, 11));
    }

    #[test]
    fn accept_backoff_doubles_to_a_cap_and_resets() {
        let mut backoff = AcceptBackoff::default();
        let pauses: Vec<u128> = (0..6).map(|_| backoff.next_pause().as_millis()).collect();
        assert_eq!(pauses, [50, 100, 200, 400, 500, 500]);
        backoff.reset();
        assert_eq!(backoff.next_pause().as_millis(), 50);
    }
}
