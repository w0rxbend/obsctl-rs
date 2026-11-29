//! What a session does with each client frame: commands, subscriptions, and the
//! initial state push.

use tokio::sync::{mpsc, oneshot};
use tracing::warn;

use super::connection::SessionSubscriptions;
use super::writer::SessionWriter;
use super::{STATE_INIT_REQUEST_ID, SessionControl};
use crate::ipc::codec::decode;
use crate::ipc::dispatch::CommandDispatch;
use crate::ipc::protocol::{
    ClientMessage, CommandPayload, ErrorPayload, PublicErrorCode, ServerCommand, ServerMessage,
    Topic, normalize_subscribe_topics, validate_command_name, validate_ipc_request_id,
};

/// What every handler of one session needs: where its commands go and where
/// its replies are written. The subscription set stays a separate `&mut`
/// argument, since only subscribing changes it.
pub(super) struct SessionContext<'a> {
    pub(super) command_tx: &'a mpsc::Sender<CommandDispatch>,
    pub(super) writer: &'a SessionWriter,
}

pub(super) async fn handle_line(
    line: &str,
    subs: &mut SessionSubscriptions,
    ctx: &SessionContext<'_>,
) -> SessionControl {
    let msg = match decode::<ClientMessage>(line) {
        Ok(m) => m,
        Err(e) => {
            warn!("Malformed IPC message: {e}");
            return SessionControl::Close;
        }
    };

    match msg {
        ClientMessage::Command { id, command } => handle_command(id, command, ctx).await,
        ClientMessage::Subscribe { id, topics } => handle_subscribe(id, topics, subs, ctx).await,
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
    let dispatched = dispatch_and_forward(ctx, id, command, |reply, request_id| {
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
    ctx: &SessionContext<'_>,
    request_id: String,
    payload: CommandPayload,
    on_reply: impl FnOnce(Option<ServerMessage>, &str) -> Option<ServerMessage> + Send + 'static,
) -> Result<(), ()> {
    let writer = ctx.writer.clone();
    let (reply_tx, reply_rx) = oneshot::channel();
    if ctx
        .command_tx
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
    ctx: &SessionContext<'_>,
) -> SessionControl {
    let writer = ctx.writer;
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
        send_initial_state(ctx).await;
    }

    SessionControl::Continue
}

/// Push the current snapshot to a session that has just subscribed to `state`.
async fn send_initial_state(ctx: &SessionContext<'_>) {
    // get_snapshot returns a Response; re-wrap the payload as a
    // state Event so next_event() on the client side accepts it.
    // An unreachable executor or a dropped handler is ignored silently:
    // this push is best-effort and the session stays usable without it.
    let _ = dispatch_and_forward(
        ctx,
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

pub(super) fn err_response(id: String, code: PublicErrorCode, message: &str) -> ServerMessage {
    ServerMessage::Response {
        id,
        ok: false,
        result: None,
        error: Some(ErrorPayload::new(code, message)),
    }
}

pub(super) fn sanitize_response_id(response: ServerMessage, request_id: &str) -> ServerMessage {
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
