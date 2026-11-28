use std::collections::HashSet;
use std::{path::Path, sync::Arc};

use tokio::task::JoinSet;
use tokio::{
    io::{AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    sync::{broadcast::error::RecvError, mpsc, oneshot, watch},
};
use tracing::{debug, error, warn};

use crate::ipc::client_registry::ClientRegistry;
use crate::ipc::{
    broadcast::BroadcastHub,
    codec::{FrameEncodeError, FrameError, FrameReader, decode, encode_framed},
    dispatch::{CommandDispatch, CommandLanes},
    protocol::{
        ClientMessage, CommandPayload, ErrorPayload, MAX_IPC_LINE_BYTES, PublicErrorCode,
        ServerCommand, ServerMessage, Topic, normalize_subscribe_topics, validate_command_name,
        validate_ipc_request_id,
    },
    socket_path::ensure_socket_file,
};
use crate::support::fs;

pub struct IpcServer {
    listener: UnixListener,
    hub: Arc<BroadcastHub>,
    registry: ClientRegistry,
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

/// Reject a socket path that is not safe to bind.
///
/// `stage` is the prefix of the error message, which says which of the two
/// checks in `bind_with_registry` refused the path.
fn check_socket_path(path: &Path, stage: &str) -> std::io::Result<()> {
    match crate::ipc::socket_path::validate_socket_path(path) {
        Ok(()) => Ok(()),
        Err(error) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{stage}: {error}"),
        )),
    }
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
        // Checked twice on purpose: preparing the parent directory can change
        // what the path resolves to, so the second check covers the path the
        // listener is about to bind rather than the one that was asked for.
        check_socket_path(path, "unsafe socket path")?;
        crate::ipc::socket_path::ensure_private_socket_parent(path)?;
        check_socket_path(path, "unsafe socket path after directory preparation")?;

        let listener = UnixListener::bind(path)?;
        ensure_socket_file(path)?;
        fs::secure_permissions(path, 0o600)?;
        Ok(Self {
            listener,
            hub,
            registry,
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
    /// a short, growing pause; it used to end the loop, and with it the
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
                            let hub = Arc::clone(&self.hub);
                            let tx = lanes.open_lane();
                            let registry = self.registry.clone();
                            // Finished sessions are joined as new ones arrive,
                            // so the set holds live connections only.
                            while sessions.try_join_next().is_some() {}
                            sessions.spawn(run_session(stream, hub, tx, registry, shutdown.clone()));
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

/// Tracks which topics a single IPC client has subscribed to.
#[derive(Default)]
struct SessionSubscriptions(HashSet<Topic>);

impl SessionSubscriptions {
    fn contains(&self, topic: Topic) -> bool {
        self.0.contains(&topic)
    }

    fn insert(&mut self, topic: Topic) {
        self.0.insert(topic);
    }
}

async fn run_session(
    stream: UnixStream,
    hub: Arc<BroadcastHub>,
    command_tx: mpsc::Sender<CommandDispatch>,
    registry: ClientRegistry,
    mut shutdown: watch::Receiver<bool>,
) {
    let _client_guard = registry.register();
    let (reader, mut writer) = stream.into_split();
    let reader = BufReader::new(reader);
    let (write_tx, mut write_rx) = mpsc::channel::<String>(64);

    let write_task = tokio::spawn(async move {
        while let Some(msg) = write_rx.recv().await {
            if writer.write_all(msg.as_bytes()).await.is_err() {
                break;
            }
        }
    });

    let writer = SessionWriter(write_tx);

    let mut subs = SessionSubscriptions::default();
    let mut state_rx = hub.subscribe_state();
    let mut events_rx = hub.subscribe_events();
    let mut logs_rx = hub.subscribe_logs();
    let mut frames = FrameReader::new(reader);

    loop {
        tokio::select! {
            // Closing here drops this session's command sender, which is what
            // lets its lane finish; a connected client used to hold the
            // daemon's shutdown until the grace period ran out.
            () = shutdown_requested(&mut shutdown) => break,

            // `FrameReader` owns the bytes of a frame that has not arrived in
            // full, which is what makes this branch safe to lose the race:
            // when a broadcast below wins, this future is dropped mid-frame
            // and the next iteration resumes the same frame.
            frame = frames.next_frame() => {
                match frame {
                    // The peer closed the connection between frames.
                    Ok(None) => break,
                    Ok(Some(frame)) => {
                        // A frame with nothing but whitespace in it is not a
                        // request; ignore it rather than end the session.
                        let trimmed = frame.trim_end_matches(['\n', '\r']);
                        if !trimmed.is_empty()
                            && handle_line(
                                trimmed, &mut subs, &command_tx, &writer,
                            ).await == SessionControl::Close
                        {
                            break;
                        }
                    }
                    Err(error) => {
                        log_frame_error(&error);
                        break;
                    }
                }
            }

            res = state_rx.recv(), if subs.contains(Topic::State) => {
                if forward_broadcast(res, Topic::State, &writer).await == SessionControl::Close {
                    break;
                }
            }

            res = events_rx.recv(), if subs.contains(Topic::Events) => {
                if forward_broadcast(res, Topic::Events, &writer).await == SessionControl::Close {
                    break;
                }
            }

            res = logs_rx.recv(), if subs.contains(Topic::Logs) => {
                if forward_broadcast(res, Topic::Logs, &writer).await == SessionControl::Close {
                    break;
                }
            }
        }
    }

    drop(writer);
    let _ = write_task.await;
}

/// The one way a session answers its client.
///
/// The socket itself is owned by the write task, so everything a handler
/// wants to say is queued on this channel. Wrapping the sender keeps the
/// encoding, the size limit and the rejection shape in one place instead of
/// leaving each handler to remember them.
#[derive(Clone)]
struct SessionWriter(mpsc::Sender<String>);

impl SessionWriter {
    /// Encode one message and queue it for the client.
    async fn send(&self, msg: &ServerMessage) {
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
    async fn send_error(&self, id: String, code: PublicErrorCode, message: &str) {
        self.send(&err_response(id, code, message)).await;
    }

    /// Tell the client its request was rejected.
    ///
    /// Every rejection in this module also ends the session, so the `Close`
    /// that stops the read loop is part of this helper rather than a line each
    /// caller has to remember to write after it.
    async fn reject(&self, id: String, code: PublicErrorCode, message: &str) -> SessionControl {
        self.send_error(id, code, message).await;
        SessionControl::Close
    }

    /// Deal with a message that will not fit in one frame.
    ///
    /// A client waiting on a response still needs an answer, so the response
    /// is replaced by a small protocol error carrying the same request id. A
    /// pushed event has nobody waiting on it and is dropped instead.
    async fn send_oversized_fallback(&self, msg: &ServerMessage, len: usize) {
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

/// Forward one broadcast frame to the client.
///
/// The three broadcast branches of the session loop differ only in which
/// receiver they read; what they do with the result is this. A closed channel
/// means the daemon is going away and the session ends with it, while lag only
/// means this client fell behind and is worth a log line.
async fn forward_broadcast(
    result: std::result::Result<ServerMessage, RecvError>,
    topic: Topic,
    writer: &SessionWriter,
) -> SessionControl {
    match result {
        Ok(msg) => {
            writer.send(&msg).await;
            SessionControl::Continue
        }
        Err(RecvError::Lagged(n)) => {
            warn!("{} broadcast lagged {n}", topic.as_str());
            SessionControl::Continue
        }
        Err(RecvError::Closed) => SessionControl::Close,
    }
}

/// Report why a frame could not be read, right before the session is closed.
fn log_frame_error(error: &FrameError) {
    match error {
        FrameError::Oversized => {
            warn!("IPC frame exceeded max size ({MAX_IPC_LINE_BYTES} bytes), dropping client");
        }
        FrameError::MissingDelimiter => {
            warn!("IPC frame missing newline delimiter, dropping client");
        }
        FrameError::NotUtf8(e) => debug!("IPC session read error: {e}"),
        FrameError::Io(e) => debug!("IPC session read error: {e}"),
    }
}

async fn handle_line(
    line: &str,
    subs: &mut SessionSubscriptions,
    command_tx: &mpsc::Sender<CommandDispatch>,
    writer: &SessionWriter,
) -> SessionControl {
    let msg = match decode::<ClientMessage>(line) {
        Ok(m) => m,
        Err(e) => {
            warn!("Malformed IPC message: {e}");
            return SessionControl::Close;
        }
    };

    match msg {
        ClientMessage::Command { id, command } => {
            handle_command(id, command, command_tx, writer).await
        }
        ClientMessage::Subscribe { id, topics } => {
            handle_subscribe(id, topics, subs, command_tx, writer).await
        }
    }
}

/// Hand one command to the executor and answer the client when it replies.
async fn handle_command(
    id: String,
    command: CommandPayload,
    command_tx: &mpsc::Sender<CommandDispatch>,
    writer: &SessionWriter,
) -> SessionControl {
    if let Err(error) = validate_ipc_request_id(&id) {
        return writer
            .reject(id, PublicErrorCode::IpcProtocolError, &error)
            .await;
    }
    if let Err(error) = validate_command_name(&command.name) {
        return writer
            .reject(id, PublicErrorCode::IpcProtocolError, &error)
            .await;
    }

    let request_id = id.clone();
    let dispatched = dispatch_and_forward(command_tx, writer, id, command, |reply, request_id| {
        Some(reply.unwrap_or_else(|| {
            err_response(
                request_id.to_string(),
                PublicErrorCode::ServerError,
                "command handler dropped",
            )
        }))
    })
    .await;
    if dispatched.is_err() {
        return writer
            .reject(
                request_id,
                PublicErrorCode::ServerError,
                "command handler unavailable",
            )
            .await;
    }

    SessionControl::Continue
}

/// Hand one dispatch to the executor and spawn a task that waits for the
/// reply, sanitizes it, and sends whatever `on_reply` makes of it (`None`
/// drops the reply). `on_reply` sees `None` when the handler was dropped
/// before answering. Returns `Err(())` without sending anything when the
/// executor channel is closed — each caller keeps its own failure behavior.
///
/// Waiting for the reply inline would stop the session reading anything
/// else until the command finished, so the wait is spawned and the read
/// loop goes straight back to the socket.
async fn dispatch_and_forward(
    command_tx: &mpsc::Sender<CommandDispatch>,
    writer: &SessionWriter,
    request_id: String,
    payload: CommandPayload,
    on_reply: impl FnOnce(Option<ServerMessage>, &str) -> Option<ServerMessage> + Send + 'static,
) -> Result<(), ()> {
    let writer = writer.clone();
    let (reply_tx, reply_rx) = oneshot::channel();
    if command_tx
        .send(CommandDispatch {
            id: request_id.clone(),
            payload,
            reply: reply_tx,
        })
        .await
        .is_err()
    {
        return Err(());
    }

    tokio::spawn(async move {
        let reply = reply_rx
            .await
            .ok()
            .map(|r| sanitize_response_id(r, &request_id));
        if let Some(message) = on_reply(reply, &request_id) {
            writer.send(&message).await;
        }
    });

    Ok(())
}

/// Record what this session wants pushed to it, acknowledge the request, and —
/// for a first subscription to `state` — send the current snapshot straight
/// away so the client has something to draw before any change arrives.
async fn handle_subscribe(
    id: String,
    topics: Vec<String>,
    subs: &mut SessionSubscriptions,
    command_tx: &mpsc::Sender<CommandDispatch>,
    writer: &SessionWriter,
) -> SessionControl {
    if let Err(error) = validate_ipc_request_id(&id) {
        return writer
            .reject(id, PublicErrorCode::IpcProtocolError, &error)
            .await;
    }

    let topics = match normalize_subscribe_topics(topics) {
        Ok(topics) => topics,
        Err(error) => {
            writer.send(&error.to_protocol_response(id)).await;
            return SessionControl::Close;
        }
    };

    // Checked before the inserts below: "first subscription to state" means
    // this session was not already subscribed when the request arrived.
    let needs_initial_state = topics.contains(&Topic::State) && !subs.contains(Topic::State);
    for topic in &topics {
        subs.insert(*topic);
    }

    let ack = ServerMessage::Response {
        id,
        ok: true,
        result: Some(serde_json::json!({ "subscribed": topics })),
        error: None,
    };
    writer.send(&ack).await;

    if needs_initial_state {
        send_initial_state(command_tx, writer).await;
    }

    SessionControl::Continue
}

/// Push the current snapshot to a session that has just subscribed to `state`.
async fn send_initial_state(command_tx: &mpsc::Sender<CommandDispatch>, writer: &SessionWriter) {
    // get_snapshot returns a Response; re-wrap the payload as a
    // state Event so next_event() on the client side accepts it.
    // An unreachable executor or a dropped handler is ignored silently:
    // this push is best-effort and the session stays usable without it.
    let _ = dispatch_and_forward(
        command_tx,
        writer,
        STATE_INIT_REQUEST_ID.to_string(),
        CommandPayload::simple(ServerCommand::GetSnapshot),
        |reply, _| match reply? {
            ServerMessage::Response {
                ok: true,
                result: Some(data),
                ..
            } => Some(ServerMessage::Event {
                topic: Topic::State,
                data,
            }),
            _ => {
                warn!("Ignoring malformed state-init response");
                None
            }
        },
    )
    .await;
}

fn err_response(id: String, code: PublicErrorCode, message: &str) -> ServerMessage {
    ServerMessage::Response {
        id,
        ok: false,
        result: None,
        error: Some(ErrorPayload::new(code, message)),
    }
}

fn sanitize_response_id(response: ServerMessage, request_id: &str) -> ServerMessage {
    let ServerMessage::Response { ref id, .. } = response else {
        warn!("Malformed command handler response type for request {request_id}");
        return err_response(
            request_id.to_string(),
            PublicErrorCode::IpcProtocolError,
            "malformed command handler response",
        );
    };

    if id != request_id {
        warn!("Mismatched response id from command handler ({id}), expected {request_id}");
        return err_response(
            request_id.to_string(),
            PublicErrorCode::IpcProtocolError,
            "response id mismatch",
        );
    }

    if validate_ipc_request_id(id).is_err() {
        warn!(
            "Malformed response id from command handler ({id}), replacing for request {request_id}"
        );
        return err_response(
            request_id.to_string(),
            PublicErrorCode::IpcProtocolError,
            "malformed response id",
        );
    }

    response
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::protocol::{MAX_SUBSCRIBE_TOPICS, TOPIC_EVENTS, TOPIC_LOGS, TOPIC_STATE};
    use std::sync::Arc;
    use tempfile::TempDir;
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
        let dir = TempDir::new().unwrap();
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
        let dir = TempDir::new().unwrap();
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
        let dir = TempDir::new().unwrap();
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
        let (write_tx, mut write_rx) = mpsc::channel::<String>(4);
        let writer = SessionWriter(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionSubscriptions::default();

        let handled = handle_line(
            &serde_json::to_string(&ClientMessage::Subscribe {
                id: "sub-1".to_string(),
                topics: vec![],
            })
            .unwrap(),
            &mut subs,
            &command_tx,
            &writer,
        )
        .await;
        assert_eq!(handled, SessionControl::Close);

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "sub-1");
    }

    #[tokio::test]
    async fn reject_too_many_subscribe_topics() {
        let (write_tx, mut write_rx) = mpsc::channel::<String>(4);
        let writer = SessionWriter(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionSubscriptions::default();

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
            &command_tx,
            &writer,
        )
        .await;
        assert_eq!(handled, SessionControl::Close);

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "sub-2");
    }

    #[tokio::test]
    async fn deduplicate_subscribe_topics_in_ack() {
        let (write_tx, mut write_rx) = mpsc::channel::<String>(4);
        let writer = SessionWriter(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionSubscriptions::default();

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
            &command_tx,
            &writer,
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
        let (write_tx, mut write_rx) = mpsc::channel::<String>(4);
        let writer = SessionWriter(write_tx);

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
        assert!(resp.len() <= MAX_IPC_LINE_BYTES);
    }

    #[tokio::test]
    async fn oversized_event_is_dropped() {
        let (write_tx, mut write_rx) = mpsc::channel::<String>(4);
        let writer = SessionWriter(write_tx);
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
        let (write_tx, mut write_rx) = mpsc::channel::<String>(4);
        let writer = SessionWriter(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionSubscriptions::default();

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
            &command_tx,
            &writer,
        )
        .await;
        assert_eq!(handled, SessionControl::Close);

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "has space");
    }

    #[tokio::test]
    async fn reject_command_with_invalid_command_name() {
        let (write_tx, mut write_rx) = mpsc::channel::<String>(4);
        let writer = SessionWriter(write_tx);
        let (command_tx, _command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionSubscriptions::default();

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
            &command_tx,
            &writer,
        )
        .await;
        assert_eq!(handled, SessionControl::Close);

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "cmd-1");
    }

    #[tokio::test]
    async fn replace_malformed_handler_response_id_with_protocol_error() {
        let (write_tx, mut write_rx) = mpsc::channel::<String>(4);
        let writer = SessionWriter(write_tx);
        let (command_tx, mut command_rx) = mpsc::channel::<CommandDispatch>(4);
        let mut subs = SessionSubscriptions::default();

        let handled = handle_line(
            &serde_json::to_string(&ClientMessage::Command {
                id: "cmd-1".to_string(),
                command: CommandPayload {
                    name: "ping".to_string(),
                    args: serde_json::json!({}),
                },
            })
            .unwrap(),
            &mut subs,
            &command_tx,
            &writer,
        )
        .await;
        assert_eq!(handled, SessionControl::Continue);

        let dispatch = command_rx.recv().await.expect("expected command dispatch");
        dispatch
            .reply
            .send(ServerMessage::Response {
                id: "bad id".to_string(),
                ok: true,
                result: Some(serde_json::json!({ "message": "pong" })),
                error: None,
            })
            .unwrap();

        let resp = write_rx.recv().await.unwrap();
        assert_ipc_protocol_error(&resp, "cmd-1");
    }

    #[test]
    fn sanitize_response_id_requires_matching_request_id() {
        let response = sanitize_response_id(
            ServerMessage::Response {
                id: "other-id".to_string(),
                ok: true,
                result: Some(serde_json::json!({ "message": "ok" })),
                error: None,
            },
            "expected-id",
        );

        assert_ipc_protocol_error_message(response, "expected-id");
    }

    #[test]
    fn sanitize_response_id_rejects_non_response_message() {
        let response = sanitize_response_id(
            ServerMessage::Event {
                topic: Topic::Logs,
                data: serde_json::json!({ "message": "not a response" }),
            },
            "expected-id",
        );

        assert_ipc_protocol_error_message(response, "expected-id");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn drop_client_frame_without_newline_delimiter() {
        use crate::ipc::protocol::{ClientMessage, CommandPayload};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixStream;
        use tokio::sync::watch;
        use tokio::time::{Duration, timeout};

        let dir = TempDir::new().unwrap();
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
    /// This is the cancellation case. The session's read used to be
    /// `read_line` inside a `select!`; when the logs branch wins the race
    /// mid-frame the read future is dropped, and `read_line` is documented as
    /// discarding what it had already read. The first half of the command was
    /// therefore lost and the second half parsed as a whole frame — which is
    /// not valid JSON, so the client was dropped. Publishing a log between the
    /// two writes is what forces that race deterministically.
    #[tokio::test]
    async fn command_split_around_a_broadcast_is_reassembled() {
        use crate::ipc::protocol::{ClientMessage, CommandPayload, LogEvent, LogLevel};
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt, BufReader as TokioBufReader};
        use tokio::net::UnixStream;
        use tokio::sync::watch;
        use tokio::time::{Duration, timeout};

        let dir = TempDir::new().unwrap();
        let socket_path = dir.path().join("server.sock");
        let hub = Arc::new(BroadcastHub::new());
        let server = IpcServer::bind(&socket_path, Arc::clone(&hub)).unwrap();
        let (command_tx, mut command_rx) = mpsc::channel::<CommandDispatch>(4);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let server_handle = tokio::spawn(server.run(command_tx, shutdown_rx));

        tokio::spawn(async move {
            while let Some(dispatch) = command_rx.recv().await {
                let _ = dispatch.reply.send(ServerMessage::Response {
                    id: dispatch.id,
                    ok: true,
                    result: Some(serde_json::json!({ "message": "pong" })),
                    error: None,
                });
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

        let dir = TempDir::new().unwrap();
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
    fn accept_backoff_doubles_to_a_cap_and_resets() {
        let mut backoff = AcceptBackoff::default();
        let pauses: Vec<u128> = (0..6).map(|_| backoff.next_pause().as_millis()).collect();
        assert_eq!(pauses, [50, 100, 200, 400, 500, 500]);
        backoff.reset();
        assert_eq!(backoff.next_pause().as_millis(), 50);
    }
}
