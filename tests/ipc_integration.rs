mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use obsctl_rs::ipc::{
    broadcast::BroadcastHub,
    dispatch::CommandDispatch,
    protocol::{
        CommandPayload, LogEvent, LogLevel, PublicErrorCode, ServerCommand, ServerMessage, Topic,
    },
    unix_client::IpcClient,
    unix_server::IpcServer,
};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
    sync::{mpsc, oneshot, watch},
    time::timeout,
};

use support::fake_ipc_daemon::{FakeIpcDaemon, FakeIpcReply, serve};

/// A fake daemon on `socket_path` that answers every command with "pong".
fn start_test_server(socket_path: &std::path::Path) -> FakeIpcDaemon {
    serve(
        socket_path,
        FakeIpcReply::success(serde_json::json!({ "message": "pong" })),
        None,
    )
}

#[tokio::test]
async fn logs_subscriber_receives_typed_log_event_json() {
    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("logs.sock");
    let daemon = start_test_server(&socket_path);
    let hub = &daemon.hub;

    let mut client = IpcClient::connect(&socket_path).await.unwrap();
    client.subscribe(&[Topic::Logs]).await.unwrap();

    hub.publish_log(LogEvent::new(LogLevel::Error, "OBS unavailable"));

    let event = timeout(std::time::Duration::from_millis(500), client.next_event())
        .await
        .expect("timed out waiting for log event")
        .unwrap();
    match event {
        ServerMessage::Event { topic, data } => {
            assert_eq!(topic, Topic::Logs);
            let log_event: LogEvent = serde_json::from_value(data).unwrap();
            assert_eq!(log_event.level, LogLevel::Error);
            assert_eq!(log_event.message, "OBS unavailable");
        }
        other => panic!("expected Event, got {other:?}"),
    }
}

#[tokio::test]
async fn state_subscriber_does_not_receive_log_events() {
    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("non_logs.sock");
    let daemon = start_test_server(&socket_path);
    let hub = &daemon.hub;

    let mut client = IpcClient::connect(&socket_path).await.unwrap();
    client.subscribe(&[Topic::State]).await.unwrap();
    // Subscribing to `state` pushes the daemon's snapshot first; this fake
    // answers the snapshot request with its canned reply.
    let initial = timeout(std::time::Duration::from_secs(2), client.next_event())
        .await
        .expect("timed out waiting for the initial snapshot")
        .unwrap();
    assert!(
        matches!(
            &initial,
            ServerMessage::Event {
                topic: Topic::State,
                ..
            }
        ),
        "expected the initial snapshot, got {initial:?}"
    );

    hub.publish_log(LogEvent::new(LogLevel::Warn, "OBS unavailable"));
    // A marker published after the log: had the log been routed here, it
    // would arrive first.
    let marker = serde_json::json!({ "marker": "after the log" });
    hub.publish_state(marker.clone());

    let event = timeout(std::time::Duration::from_secs(2), client.next_event())
        .await
        .expect("timed out waiting for the state marker")
        .unwrap();
    match event {
        ServerMessage::Event { topic, data } => {
            assert_eq!(topic, Topic::State);
            assert_eq!(data, marker, "state subscriber should not receive logs");
        }
        other => panic!("expected the state marker, got {other:?}"),
    }
}

#[tokio::test]
async fn command_round_trip() {
    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("test.sock");
    let _daemon = start_test_server(&socket_path);

    let mut client = IpcClient::connect(&socket_path).await.unwrap();
    let resp = client
        .send_command(CommandPayload {
            name: "ping".to_string(),
            args: serde_json::Value::Null,
        })
        .await
        .unwrap();

    match resp {
        ServerMessage::Response { ok, result, .. } => {
            assert!(ok);
            assert_eq!(result.unwrap()["message"], "pong");
        }
        _ => panic!("expected Response"),
    }
}

#[tokio::test]
async fn multiple_commands_in_sequence() {
    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("multi.sock");
    let _daemon = start_test_server(&socket_path);

    let mut client = IpcClient::connect(&socket_path).await.unwrap();
    for _ in 0..5 {
        let resp = client
            .send_command(CommandPayload {
                name: "ping".to_string(),
                args: serde_json::Value::Null,
            })
            .await
            .unwrap();
        assert!(matches!(resp, ServerMessage::Response { ok: true, .. }));
    }
}

#[tokio::test]
async fn raw_invalid_subscribe_returns_protocol_error_envelope() {
    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("raw_invalid_topic.sock");
    let _daemon = start_test_server(&socket_path);

    let stream = UnixStream::connect(&socket_path).await.unwrap();
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    writer
        .write_all(br#"{"id":"raw-invalid-001","type":"subscribe","topics":["not_a_real_topic"]}"#)
        .await
        .unwrap();
    writer.write_all(b"\n").await.unwrap();

    let mut line = String::new();
    let bytes_read = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        reader.read_line(&mut line),
    )
    .await
    .expect("server should write an invalid subscribe response")
    .unwrap();
    assert!(bytes_read > 0);
    assert!(line.ends_with('\n'), "response should be newline-delimited");

    let response: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
    let envelope = response.as_object().expect("response should be an object");
    assert_eq!(
        envelope.len(),
        4,
        "unexpected response envelope: {response}"
    );
    assert_eq!(response["type"], "response");
    assert_eq!(response["id"], "raw-invalid-001");
    assert_eq!(response["ok"], false);
    assert!(
        !envelope.contains_key("result"),
        "error responses should omit result"
    );

    let error = response["error"]
        .as_object()
        .expect("error response should contain an error object");
    assert_eq!(error.len(), 2, "unexpected error payload: {response}");
    assert_eq!(
        error.get("code").and_then(serde_json::Value::as_str),
        Some(PublicErrorCode::IpcProtocolError.as_str())
    );
    let message = error
        .get("message")
        .and_then(serde_json::Value::as_str)
        .expect("error message should be a string");
    assert!(message.contains("unknown topics"));
    assert!(message.contains("not_a_real_topic"));
}

/// A frame that is not a client message is one `IPC_PROTOCOL_ERROR` with an
/// empty id, then the session closes. The id is empty because the frame did
/// not carry one the daemon can trust, including when an `id` field is present
/// on JSON that still does not decode as a command or subscribe.
#[tokio::test]
async fn malformed_frame_is_protocol_error_with_empty_id_then_close() {
    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("malformed.sock");
    let _daemon = start_test_server(&socket_path);

    let not_json = rejected_frame(&socket_path, "not-json\n").await;
    assert_eq!(
        not_json.trim_end(),
        r#"{"type":"response","id":"","ok":false,"error":{"code":"IPC_PROTOCOL_ERROR","message":"malformed IPC message"}}"#
    );

    let wrong_shape =
        rejected_frame(&socket_path, r#"{"id":"should-not-echo","type":"nope"}"#).await;
    assert_eq!(
        wrong_shape.trim_end(),
        r#"{"type":"response","id":"","ok":false,"error":{"code":"IPC_PROTOCOL_ERROR","message":"malformed IPC message"}}"#
    );
    assert!(
        !wrong_shape.contains("should-not-echo"),
        "a frame that failed to decode must not have its id echoed: {wrong_shape}"
    );
}

/// An invalid request id is not echoed. The response id is the placeholder,
/// for both subscribe and command, and the session closes.
#[tokio::test]
async fn invalid_request_id_is_replaced_and_the_session_closes() {
    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("bad-id.sock");
    let _daemon = start_test_server(&socket_path);

    let subscribe = rejected_frame(
        &socket_path,
        r#"{"id":"bad id","type":"subscribe","topics":["state"]}"#,
    )
    .await;
    assert_eq!(
        subscribe.trim_end(),
        r#"{"type":"response","id":"invalid-id","ok":false,"error":{"code":"IPC_PROTOCOL_ERROR","message":"request id must not contain whitespace"}}"#
    );
    assert!(
        !subscribe.contains("bad id"),
        "the invalid id must not be echoed: {subscribe}"
    );

    let command = rejected_frame(
        &socket_path,
        r#"{"id":"bad id","type":"command","command":{"name":"ping"}}"#,
    )
    .await;
    assert_eq!(
        command.trim_end(),
        r#"{"type":"response","id":"invalid-id","ok":false,"error":{"code":"IPC_PROTOCOL_ERROR","message":"request id must not contain whitespace"}}"#
    );
    assert!(!command.contains("bad id"), "{command}");
}

/// Write one client frame and return the single response line. The next read
/// must be EOF: these rejections close the session after the frame.
async fn rejected_frame(socket_path: &Path, request: &str) -> String {
    let stream = UnixStream::connect(socket_path).await.unwrap();
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let frame = if request.ends_with('\n') {
        request.to_string()
    } else {
        format!("{request}\n")
    };
    writer.write_all(frame.as_bytes()).await.unwrap();

    let mut line = String::new();
    let bytes = timeout(Duration::from_secs(2), reader.read_line(&mut line))
        .await
        .expect("timed out waiting for a protocol error")
        .unwrap();
    assert!(bytes > 0, "the session closed without a frame");
    assert!(line.ends_with('\n'), "{line:?}");

    let mut extra = String::new();
    let closed = timeout(Duration::from_secs(2), reader.read_line(&mut extra))
        .await
        .expect("the session stayed open after the protocol error")
        .unwrap();
    assert_eq!(closed, 0, "bytes after the rejection: {extra}");
    line
}

#[tokio::test]
async fn connection_refused_returns_error() {
    let dir = TempDir::new().unwrap();
    let result = IpcClient::connect(&dir.path().join("absent.sock")).await;
    assert!(result.is_err());
}

/// A client that never sends a newline must not be able to make the daemon
/// buffer whatever it likes.
///
/// The daemon owns the only connection to OBS, so its memory is everyone's
/// memory. This drives the abuse through a real socket and counts the bytes
/// the daemon was willing to take off it: a reader that stops at the frame
/// cap refuses the rest of the flood and hangs up, so the writes start
/// failing almost immediately. A reader that only checks the size once the
/// line is complete keeps swallowing bytes, and the count runs away to the
/// ceiling below.
#[tokio::test]
async fn a_never_ending_request_line_is_cut_off_near_the_frame_cap() {
    use obsctl_rs::ipc::protocol::MAX_IPC_LINE_BYTES;
    use tokio::io::AsyncReadExt;

    // Stop pushing at this point whatever happens, so a daemon that really is
    // willing to read forever fails the assertion instead of the test machine.
    const FLOOD_CEILING: usize = 64 * 1024 * 1024;
    // What a bounded reader may take: the 64 KiB frame cap plus however much
    // the kernel had already accepted into the socket buffers before the
    // daemon gave up. Generous, and still nowhere near the ceiling.
    const ACCEPTED_LIMIT: usize = 8 * 1024 * 1024;

    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("flood.sock");
    let _daemon = start_test_server(&socket_path);

    let mut stream = UnixStream::connect(&socket_path).await.unwrap();

    let chunk = vec![b'a'; MAX_IPC_LINE_BYTES];
    let mut accepted = 0usize;
    let flood = async {
        while accepted < FLOOD_CEILING {
            if stream.write_all(&chunk).await.is_err() {
                // The daemon hung up: exactly what should happen.
                break;
            }
            accepted += chunk.len();
        }
    };

    // A daemon that stopped reading without hanging up would block this write
    // forever; the timeout turns that into a reported failure too.
    timeout(std::time::Duration::from_secs(10), flood)
        .await
        .expect("the daemon neither read the flood nor closed the connection");

    assert!(
        accepted < ACCEPTED_LIMIT,
        "the daemon accepted {accepted} bytes of a single unterminated line; \
         the frame cap is {MAX_IPC_LINE_BYTES} bytes"
    );

    // And the outcome the client sees is unchanged: the session is dropped.
    let mut buf = [0u8; 1];
    let read = timeout(std::time::Duration::from_secs(2), stream.read(&mut buf))
        .await
        .expect("the daemon never closed the session")
        .unwrap_or(0);
    assert_eq!(read, 0, "expected the daemon to drop the client");
}

fn ping() -> CommandPayload {
    CommandPayload {
        name: "ping".to_string(),
        args: serde_json::Value::Null,
    }
}

/// The daemon serves at most `MAX_IPC_SESSIONS` connections. One more is told
/// `SERVER_UNAVAILABLE` and closed, and does not keep the slot.
#[tokio::test]
async fn one_session_past_the_cap_is_refused() {
    use obsctl_rs::ipc::{codec::decode, protocol::MAX_IPC_SESSIONS};

    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("capped.sock");
    let _daemon = start_test_server(&socket_path);

    let mut held = Vec::with_capacity(MAX_IPC_SESSIONS);
    for _ in 0..MAX_IPC_SESSIONS {
        let mut client = IpcClient::connect(&socket_path).await.unwrap();
        let response = client.send_command(ping()).await.unwrap();
        assert!(matches!(response, ServerMessage::Response { ok: true, .. }));
        held.push(client);
    }

    let refused = UnixStream::connect(&socket_path).await.unwrap();
    let mut lines = BufReader::new(refused).lines();
    let frame = timeout(std::time::Duration::from_secs(2), lines.next_line())
        .await
        .expect("a session past the cap was accepted and held")
        .unwrap()
        .expect("the daemon closed the extra session without a refusal");
    let message = decode::<ServerMessage>(&frame).unwrap();
    match message {
        ServerMessage::Response { id, ok, error, .. } => {
            assert_eq!(id, obsctl_rs::ipc::protocol::SESSION_CAP_REQUEST_ID);
            assert!(!ok);
            let error = error.unwrap();
            assert_eq!(error.code, PublicErrorCode::ServerUnavailable.as_str());
            assert_eq!(error.message, "too many IPC sessions");
        }
        other => panic!("expected a session-cap refusal, got {other:?}"),
    }

    // The slot is free once the session task observes the dropped client.
    // A refusal does not consume it, so retrying until a ping is answered
    // is the signal, not a sleep.
    drop(held.pop());
    let freed = timeout(std::time::Duration::from_secs(2), async {
        loop {
            let mut client = IpcClient::connect(&socket_path).await.unwrap();
            if matches!(
                client.send_command(ping()).await,
                Ok(ServerMessage::Response { ok: true, .. })
            ) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(freed.is_ok(), "closing a session must free its slot");
}

/// A connection that never subscribes is closed, with `IPC_PROTOCOL_ERROR`,
/// once it has been idle. Time is paused, so the wait is the timeout itself
/// and not a sleep in the test.
#[tokio::test(start_paused = true)]
async fn an_unsubscribed_session_is_closed_when_idle() {
    use obsctl_rs::ipc::{codec::decode, protocol::IPC_IDLE_TIMEOUT};

    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("idle.sock");
    let _daemon = start_test_server(&socket_path);

    let stream = UnixStream::connect(&socket_path).await.unwrap();
    let mut lines = BufReader::new(stream).lines();
    let frame = timeout(
        IPC_IDLE_TIMEOUT + std::time::Duration::from_secs(5),
        lines.next_line(),
    )
    .await
    .expect("an idle session was kept open")
    .unwrap()
    .expect("the idle session closed without a frame");
    let message = decode::<ServerMessage>(&frame).unwrap();
    match message {
        ServerMessage::Response { id, ok, error, .. } => {
            assert_eq!(id, obsctl_rs::ipc::protocol::IDLE_SESSION_REQUEST_ID);
            assert!(!ok);
            let error = error.unwrap();
            assert_eq!(error.code, PublicErrorCode::IpcProtocolError.as_str());
            assert_eq!(error.message, "idle session closed");
        }
        other => panic!("expected an idle close, got {other:?}"),
    }
}

/// Subscribing is what a long-lived client does. That session is not idle,
/// even after the unsubscribed timeout has passed.
#[tokio::test(start_paused = true)]
async fn a_subscribed_session_survives_the_idle_timeout() {
    use obsctl_rs::ipc::protocol::IPC_IDLE_TIMEOUT;

    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("subscribed.sock");
    let _daemon = start_test_server(&socket_path);

    let mut client = IpcClient::connect(&socket_path).await.unwrap();
    client.subscribe(&[Topic::Logs]).await.unwrap();
    tokio::time::sleep(IPC_IDLE_TIMEOUT + std::time::Duration::from_secs(1)).await;

    let response = client.send_command(ping()).await.unwrap();
    assert!(matches!(response, ServerMessage::Response { ok: true, .. }));
}

/// Logs published before a client subscribes are not part of that subscription.
///
/// The ping reply is the readiness signal: the session is in its read loop, so
/// a receiver created at accept would already be buffering.
#[tokio::test]
async fn logs_published_before_subscribe_are_not_replayed() {
    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("pre-subscribe-logs.sock");
    let daemon = start_test_server(&socket_path);
    let hub = &daemon.hub;

    let mut client = IpcClient::connect(&socket_path).await.unwrap();
    client.send_command(ping()).await.unwrap();
    for n in 0..5 {
        hub.publish_log(LogEvent::new(LogLevel::Info, format!("before-{n}")));
    }
    client.subscribe(&[Topic::Logs]).await.unwrap();
    hub.publish_log(LogEvent::new(LogLevel::Info, "after-subscribe"));

    let event = timeout(Duration::from_secs(2), client.next_event())
        .await
        .expect("timed out waiting for the post-subscribe log")
        .unwrap();
    match event {
        ServerMessage::Event { topic, data } => {
            assert_eq!(topic, Topic::Logs);
            let log: LogEvent = serde_json::from_value(data).unwrap();
            assert_eq!(
                log.message, "after-subscribe",
                "a log published before subscribe was replayed"
            );
        }
        other => panic!("expected a log event, got {other:?}"),
    }
}

/// A `state` broadcast published while the initial snapshot is still in flight
/// must not be delivered ahead of that snapshot. Repeated so a scheduler race
/// cannot pass once and hide.
#[tokio::test(flavor = "current_thread")]
async fn live_state_broadcast_never_precedes_the_initial_snapshot() {
    let dir = TempDir::new().unwrap();
    let socket_path = dir.path().join("state-order.sock");
    let (hub, mut in_flight, shutdown) = serve_holding_snapshots(&socket_path).await;

    for _ in 0..100 {
        let mut client = IpcClient::connect(&socket_path).await.unwrap();
        let read = tokio::spawn(async move {
            client.subscribe(&[Topic::State]).await.unwrap();
            let first = timeout(Duration::from_secs(2), client.next_event())
                .await
                .expect("timed out waiting for the first state frame")
                .unwrap();
            let second = timeout(Duration::from_secs(2), client.next_event())
                .await
                .expect("timed out waiting for the second state frame")
                .unwrap();
            (first, second)
        });

        let release = timeout(Duration::from_secs(2), in_flight.recv())
            .await
            .expect("get_snapshot was not dispatched")
            .expect("snapshot lane closed");
        hub.publish_state(serde_json::json!({ "generation": "live" }));
        // One yield: a session already back in its read loop forwards the
        // broadcast before the held snapshot is released. A session still
        // awaiting that snapshot does not.
        tokio::task::yield_now().await;
        release
            .send(())
            .expect("the session dropped the snapshot wait");

        let (first, second) = read.await.unwrap();
        assert_eq!(
            state_generation(&first),
            Some("initial"),
            "live broadcast arrived before the initial snapshot: {first:?}"
        );
        assert_eq!(
            state_generation(&second),
            Some("live"),
            "the newer snapshot should follow the initial one: {second:?}"
        );
    }

    let _ = shutdown.send(true);
}

/// Answers `get_snapshot` only after the test releases it, and records that
/// the request is in flight. Every other command is "pong".
async fn serve_holding_snapshots(
    socket_path: &Path,
) -> (
    Arc<BroadcastHub>,
    mpsc::Receiver<oneshot::Sender<()>>,
    watch::Sender<bool>,
) {
    let hub = Arc::new(BroadcastHub::new());
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<CommandDispatch>(8);
    let (in_flight_tx, in_flight_rx) = mpsc::channel(8);
    let (shutdown, shutdown_rx) = watch::channel(false);
    if let Some(parent) = socket_path.parent() {
        support::fs::private_mode(parent);
    }
    let server = IpcServer::bind(socket_path, Arc::clone(&hub)).expect("the test server binds");
    tokio::spawn(server.run(cmd_tx, shutdown_rx));
    tokio::spawn(async move {
        while let Some(dispatch) = cmd_rx.recv().await {
            if dispatch.payload.name == ServerCommand::GetSnapshot.name() {
                let (release_tx, release_rx) = oneshot::channel();
                if in_flight_tx.send(release_tx).await.is_err() {
                    break;
                }
                let _ = release_rx.await;
                let _ = dispatch
                    .reply
                    .send(Ok(serde_json::json!({ "generation": "initial" })));
            } else {
                let _ = dispatch
                    .reply
                    .send(Ok(serde_json::json!({ "message": "pong" })));
            }
        }
    });
    (hub, in_flight_rx, shutdown)
}

fn state_generation(message: &ServerMessage) -> Option<&str> {
    match message {
        ServerMessage::Event {
            topic: Topic::State,
            data,
        } => data.get("generation").and_then(|value| value.as_str()),
        _ => None,
    }
}
