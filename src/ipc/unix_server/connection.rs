//! One client connection: the read loop, its subscriptions, and broadcasts
//! forwarded to it.

use std::collections::HashSet;
use std::sync::Arc;

use tokio::io::BufReader;
use tokio::net::UnixStream;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot, watch};
use tracing::{Instrument, debug, debug_span, warn};

use super::handlers::{SessionContext, handle_line};
use super::writer::{SessionWriter, write_frame};
use super::{SessionControl, shutdown_requested};
use crate::ipc::broadcast::{BroadcastFrame, BroadcastHub};
use crate::ipc::client_registry::ClientRegistry;
use crate::ipc::codec::{FrameError, FrameReader};
use crate::ipc::dispatch::CommandDispatch;
use crate::ipc::protocol::{
    ErrorPayload, IDLE_SESSION_REQUEST_ID, IPC_IDLE_TIMEOUT, MAX_IPC_LINE_BYTES, PublicErrorCode,
    ServerMessage, Topic,
};

const IDLE_SESSION_MESSAGE: &str = "idle session closed";

/// Tracks which topics a single IPC client has subscribed to.
#[derive(Default)]
pub(super) struct SessionSubscriptions(HashSet<Topic>);

impl SessionSubscriptions {
    pub(super) fn contains(&self, topic: Topic) -> bool {
        self.0.contains(&topic)
    }

    pub(super) fn insert(&mut self, topic: Topic) {
        self.0.insert(topic);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// One accepted connection, plus the slot it occupies.
pub(super) struct AcceptedSession {
    pub(super) stream: UnixStream,
    pub(super) hub: Arc<BroadcastHub>,
    pub(super) command_tx: mpsc::Sender<CommandDispatch>,
    pub(super) registry: ClientRegistry,
    pub(super) permit: OwnedSemaphorePermit,
    pub(super) shutdown: watch::Receiver<bool>,
}

pub(super) async fn run_session(session: AcceptedSession) {
    let AcceptedSession {
        stream,
        hub,
        command_tx,
        registry,
        permit,
        mut shutdown,
    } = session;
    // Dropped with this task, which is what returns the slot to the cap.
    let _permit = permit;
    let _client_guard = registry.register();
    let (reader, writer) = stream.into_split();
    let reader = BufReader::new(reader);
    let (write_tx, mut write_rx) = mpsc::channel::<Arc<str>>(64);
    let (write_failed_tx, mut write_failed) = oneshot::channel();

    let write_task = tokio::spawn(async move {
        let mut writer = writer;
        while let Some(msg) = write_rx.recv().await {
            if let Err(error) = write_frame(&mut writer, msg.as_bytes()).await {
                warn!("IPC write failed or timed out, dropping the session: {error}");
                // The session may already be gone; nothing is left to wake.
                let _ = write_failed_tx.send(());
                break;
            }
        }
    });

    let writer = SessionWriter::with_hub(write_tx, BroadcastHub::clone(&hub));

    let mut subs = SessionSubscriptions::default();
    let ctx = SessionContext {
        command_tx: &command_tx,
        writer: &writer,
    };
    let mut state_rx = hub.subscribe(Topic::State);
    let mut events_rx = hub.subscribe(Topic::Events);
    let mut logs_rx = hub.subscribe(Topic::Logs);
    let mut frames = FrameReader::new(reader);
    let idle = tokio::time::sleep(IPC_IDLE_TIMEOUT);
    tokio::pin!(idle);

    loop {
        tokio::select! {
            // Shutdown and a dead writer first, then a client frame, so a
            // frame that arrives on the same poll as the idle deadline is
            // read. Idle is last and only while nothing is subscribed.
            biased;

            // Closing here drops this session's command sender, which is what
            // lets its lane finish; without it a connected client would hold
            // the daemon's shutdown until the grace period ran out.
            () = shutdown_requested(&mut shutdown) => break,

            _ = &mut write_failed => break,

            // `FrameReader` owns the bytes of a frame that has not arrived in
            // full, which is what makes this branch safe to lose the race:
            // when a broadcast below wins, this future is dropped mid-frame
            // and the next iteration resumes the same frame.
            frame = frames.next_frame() => {
                idle.as_mut().reset(tokio::time::Instant::now() + IPC_IDLE_TIMEOUT);
                match frame {
                    // The peer closed the connection between frames.
                    Ok(None) => break,
                    Ok(Some(frame)) => {
                        // A frame with nothing but whitespace in it is not a
                        // request; ignore it rather than end the session.
                        let trimmed = frame.trim_end_matches(['\n', '\r']);
                        if !trimmed.is_empty()
                            && handle_line(trimmed, &mut subs, &ctx).await == SessionControl::Close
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

            () = &mut idle, if subs.is_empty() => {
                writer.send(&idle_refusal()).await;
                break;
            }
        }
    }

    drop(writer);
    let _ = write_task.await;
}

fn idle_refusal() -> ServerMessage {
    ServerMessage::failure(
        IDLE_SESSION_REQUEST_ID.to_string(),
        ErrorPayload::new(PublicErrorCode::IpcProtocolError, IDLE_SESSION_MESSAGE),
    )
}

/// Forward one broadcast frame to the client.
///
/// The three broadcast branches of the session loop differ only in which
/// receiver they read; what they do with the result is this. A closed channel
/// means the daemon is going away and the session ends with it, while lag only
/// means this client fell behind and is worth a log line.
async fn forward_broadcast(
    result: std::result::Result<BroadcastFrame, RecvError>,
    topic: Topic,
    writer: &SessionWriter,
) -> SessionControl {
    let span = debug_span!("ipc.session.forward", topic = topic.as_str());
    match result {
        Ok(frame) => {
            // `Entered` is not `Send`, so the span is attached to the write
            // future instead of held across the await.
            writer.send_frame(&frame).instrument(span).await;
            SessionControl::Continue
        }
        Err(RecvError::Lagged(n)) => {
            let _entered = span.enter();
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
