//! One client connection: the read loop, its subscriptions, and broadcasts
//! forwarded to it.

use std::sync::Arc;

use tokio::io::BufReader;
use tokio::net::UnixStream;
use tokio::sync::broadcast::{self, error::RecvError};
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

/// Topic receivers for one session, created at subscribe time.
///
/// A receiver created at accept would buffer everything published before the
/// client subscribed and replay it afterwards. Empty until [`Self::listen`].
#[derive(Default)]
pub(super) struct SessionReceivers {
    state: Option<broadcast::Receiver<BroadcastFrame>>,
    events: Option<broadcast::Receiver<BroadcastFrame>>,
    logs: Option<broadcast::Receiver<BroadcastFrame>>,
}

impl SessionReceivers {
    pub(super) fn contains(&self, topic: Topic) -> bool {
        self.slot(topic).is_some()
    }

    pub(super) fn any(&self) -> bool {
        self.state.is_some() || self.events.is_some() || self.logs.is_some()
    }

    /// Start receiving `topic` from this moment. A second call keeps the
    /// receiver already held, so a repeated subscribe does not drop messages
    /// or move the cursor.
    pub(super) fn listen(&mut self, hub: &BroadcastHub, topic: Topic) {
        let slot = self.slot_mut(topic);
        if slot.is_none() {
            *slot = Some(hub.subscribe(topic));
        }
    }

    fn slot(&self, topic: Topic) -> &Option<broadcast::Receiver<BroadcastFrame>> {
        match topic {
            Topic::State => &self.state,
            Topic::Events => &self.events,
            Topic::Logs => &self.logs,
        }
    }

    fn slot_mut(&mut self, topic: Topic) -> &mut Option<broadcast::Receiver<BroadcastFrame>> {
        match topic {
            Topic::State => &mut self.state,
            Topic::Events => &mut self.events,
            Topic::Logs => &mut self.logs,
        }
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

    let mut receivers = SessionReceivers::default();
    // Separate from the receivers: the idle guard cannot borrow them while
    // the broadcast arms do. `handle_line` is the only place that subscribes.
    let mut subscribed = false;
    let ctx = SessionContext {
        command_tx: &command_tx,
        writer: &writer,
    };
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
                            && handle_line(trimmed, &mut receivers, &ctx).await
                                == SessionControl::Close
                        {
                            break;
                        }
                        subscribed = receivers.any();
                    }
                    Err(error) => {
                        log_frame_error(&error);
                        break;
                    }
                }
            }

            res = recv_topic(&mut receivers.state) => {
                if forward_broadcast(res, Topic::State, &writer).await == SessionControl::Close {
                    break;
                }
            }

            res = recv_topic(&mut receivers.events) => {
                if forward_broadcast(res, Topic::Events, &writer).await == SessionControl::Close {
                    break;
                }
            }

            res = recv_topic(&mut receivers.logs) => {
                if forward_broadcast(res, Topic::Logs, &writer).await == SessionControl::Close {
                    break;
                }
            }

            () = &mut idle, if !subscribed => {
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

/// Read one topic, or wait forever when the session has not subscribed to it.
///
/// The `None` arm is pending, not disabled: a receiver filled in by a later
/// subscribe is observed on the next pass of the session loop.
async fn recv_topic(
    receiver: &mut Option<broadcast::Receiver<BroadcastFrame>>,
) -> std::result::Result<BroadcastFrame, RecvError> {
    match receiver {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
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
