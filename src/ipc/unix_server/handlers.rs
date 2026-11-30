//! What a session does with each client frame: commands, subscriptions, and the
//! initial state push.

use tokio::sync::{mpsc, oneshot};
use tracing::warn;

use super::connection::SessionReceivers;
use super::writer::SessionWriter;
use super::{STATE_INIT_REQUEST_ID, SessionControl};
use crate::ipc::codec::decode;
use crate::ipc::dispatch::{CommandDispatch, CommandOutcome, ExecutorGone};
use crate::ipc::protocol::{
    ClientMessage, CommandPayload, ErrorPayload, INVALID_REQUEST_ID, MALFORMED_FRAME_REQUEST_ID,
    PublicErrorCode, ServerCommand, ServerMessage, TokenError, Topic, normalize_subscribe_topics,
    validate_command_name, validate_ipc_request_id,
};

/// Wire text when the executor task ends before it answers.
const COMMAND_HANDLER_DROPPED: &str = "command handler dropped";

/// Wire text when the executor channel is already closed.
const COMMAND_HANDLER_UNAVAILABLE: &str = "command handler unavailable";

/// Wire text for a frame that did not decode as a client message.
///
/// The serde error stays in the log. It can quote the frame, and the frame
/// is untrusted, so that text does not cross the wire.
const MALFORMED_IPC_MESSAGE: &str = "malformed IPC message";

/// What every handler of one session needs: where its commands go and where
/// its replies are written. The subscription set stays a separate `&mut`
/// argument, since only subscribing changes it.
pub(super) struct SessionContext<'a> {
    pub(super) command_tx: &'a mpsc::Sender<CommandDispatch>,
    pub(super) writer: &'a SessionWriter,
}

pub(super) async fn handle_line(
    line: &str,
    receivers: &mut SessionReceivers,
    ctx: &SessionContext<'_>,
) -> SessionControl {
    let msg = match decode::<ClientMessage>(line) {
        Ok(m) => m,
        Err(error) => {
            warn!("Malformed IPC message: {error}");
            return ctx
                .writer
                .reject(
                    MALFORMED_FRAME_REQUEST_ID.to_string(),
                    PublicErrorCode::IpcProtocolError,
                    MALFORMED_IPC_MESSAGE,
                )
                .await;
        }
    };

    match msg {
        ClientMessage::Command { id, command } => handle_command(id, command, ctx).await,
        ClientMessage::Subscribe { id, topics } => {
            handle_subscribe(id, topics, receivers, ctx).await
        }
    }
}

/// Hand one command to the executor and answer the client when it replies.
async fn handle_command(
    id: String,
    command: CommandPayload,
    ctx: &SessionContext<'_>,
) -> SessionControl {
    let writer = ctx.writer;
    if let Err(error) = validate_ipc_request_id(&id) {
        return reject_invalid_request_id(writer, &error).await;
    }
    if let Err(error) = validate_command_name(&command.name) {
        return writer
            .reject(id, PublicErrorCode::IpcProtocolError, &error.to_string())
            .await;
    }

    let request_id = id.clone();
    let dispatched = dispatch_and_forward(ctx, id, command, |outcome, request_id| {
        Some(match outcome {
            Some(Ok(result)) => ServerMessage::success(request_id.to_string(), result),
            Some(Err(error)) => ServerMessage::failure(request_id.to_string(), error),
            None => err_response(
                request_id.to_string(),
                PublicErrorCode::ServerError,
                COMMAND_HANDLER_DROPPED,
            ),
        })
    })
    .await;
    if dispatched.is_err() {
        return writer
            .reject(
                request_id,
                PublicErrorCode::ServerError,
                COMMAND_HANDLER_UNAVAILABLE,
            )
            .await;
    }

    SessionControl::Continue
}

/// Hand one dispatch to the executor and spawn a task that waits for the
/// reply, sanitizes it, and sends whatever `on_reply` makes of it (`None`
/// drops the reply). `on_reply` sees `None` when the handler was dropped
/// before answering. Returns `Err(ExecutorGone)` without sending anything
/// when the executor channel is closed — each caller keeps its own failure
/// behavior.
///
/// Waiting for the reply inline would stop the session reading anything
/// else until the command finished, so the wait is spawned and the read
/// loop goes straight back to the socket. The initial snapshot does not use
/// this: it has to be written before the loop forwards broadcasts.
async fn dispatch_and_forward(
    ctx: &SessionContext<'_>,
    request_id: String,
    payload: CommandPayload,
    on_reply: impl FnOnce(Option<CommandOutcome>, &str) -> Option<ServerMessage> + Send + 'static,
) -> Result<(), ExecutorGone> {
    let writer = ctx.writer.clone();
    let reply_rx = dispatch(ctx, request_id.clone(), payload).await?;

    tokio::spawn(async move {
        if let Some(message) = on_reply(reply_rx.await.ok(), &request_id) {
            writer.send(&message).await;
        }
    });

    Ok(())
}

/// Hand one dispatch to the executor and return the receiver its reply
/// arrives on. `Err` means the executor channel is already closed.
async fn dispatch(
    ctx: &SessionContext<'_>,
    request_id: String,
    payload: CommandPayload,
) -> Result<oneshot::Receiver<CommandOutcome>, ExecutorGone> {
    let (reply_tx, reply_rx) = oneshot::channel();
    if ctx
        .command_tx
        .send(CommandDispatch {
            id: request_id,
            payload,
            reply: reply_tx,
        })
        .await
        .is_err()
    {
        return Err(ExecutorGone);
    }
    Ok(reply_rx)
}

/// Refuse an id that failed validation, without copying it onto the wire.
///
/// Those bytes are not a correlation token. Echoing them would put whitespace,
/// a control character, or a multi-kilobyte id into the response, and the
/// response could then itself exceed the frame cap.
async fn reject_invalid_request_id(writer: &SessionWriter, error: &TokenError) -> SessionControl {
    writer
        .reject(
            INVALID_REQUEST_ID.to_string(),
            PublicErrorCode::IpcProtocolError,
            &error.to_string(),
        )
        .await
}

/// Record what this session wants pushed to it, acknowledge the request, and —
/// for a first subscription to `state` — send the current snapshot straight
/// away so the client has something to draw before any change arrives.
async fn handle_subscribe(
    id: String,
    topics: Vec<String>,
    receivers: &mut SessionReceivers,
    ctx: &SessionContext<'_>,
) -> SessionControl {
    let writer = ctx.writer;
    if let Err(error) = validate_ipc_request_id(&id) {
        return reject_invalid_request_id(writer, &error).await;
    }

    let topics = match normalize_subscribe_topics(topics) {
        Ok(topics) => topics,
        Err(error) => {
            return writer
                .reject(id, PublicErrorCode::IpcProtocolError, &error.to_string())
                .await;
        }
    };

    // Checked before listen: "first subscription to state" means this session
    // was not already subscribed when the request arrived.
    let needs_initial_state = topics.contains(&Topic::State) && !receivers.contains(Topic::State);
    for topic in &topics {
        // Listen before the snapshot fetch. A broadcast during that wait is
        // buffered here and forwarded only after the snapshot is queued.
        receivers.listen(writer.hub(), *topic);
    }

    let ack = ServerMessage::success(id, serde_json::json!({ "subscribed": topics }));
    // The ack goes out before the snapshot. `IpcClient::subscribe` reads
    // until the ack and would discard an event that jumped the queue.
    writer.send(&ack).await;

    if needs_initial_state {
        send_initial_state(ctx).await;
    }

    SessionControl::Continue
}

/// Push the current snapshot and return only once it is queued.
///
/// The session loop forwards broadcasts after this returns. Waiting here is
/// what keeps a newer snapshot from being written ahead of this one.
/// `get_snapshot` answers with a Response; re-wrap the payload as a state
/// Event so `next_event` on the client accepts it. An unreachable executor
/// or a dropped handler is ignored: this push is best-effort.
async fn send_initial_state(ctx: &SessionContext<'_>) {
    let Ok(reply_rx) = dispatch(
        ctx,
        STATE_INIT_REQUEST_ID.to_string(),
        CommandPayload::simple(ServerCommand::GetSnapshot),
    )
    .await
    else {
        return;
    };
    match reply_rx.await.ok() {
        Some(Ok(data)) => ctx.writer.send(&ServerMessage::state_event(data)).await,
        Some(Err(error)) => {
            warn!("Ignoring failed state-init snapshot: {}", error.message);
        }
        None => {}
    }
}

pub(super) fn err_response(id: String, code: PublicErrorCode, message: &str) -> ServerMessage {
    ServerMessage::failure(id, ErrorPayload::new(code, message))
}
