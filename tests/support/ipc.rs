//! IPC helpers shared by the daemon integration tests: building commands,
//! reading responses and waiting for pushed events.

use std::time::Duration;

use serde_json::Value;

use obsctl_rs::{
    ipc::{
        protocol::{CommandPayload, LogEvent, LogLevel, ServerMessage, Topic},
        session::BroadcastHub,
        unix_client::IpcClient,
    },
    server::state_store::StateStore,
};

pub fn cmd(name: &str, args: Value) -> CommandPayload {
    CommandPayload {
        name: name.to_string(),
        args,
    }
}

pub fn extract_response(msg: ServerMessage) -> (bool, Option<Value>, Option<String>) {
    match msg {
        ServerMessage::Response {
            ok, result, error, ..
        } => (ok, result, error.map(|e| e.code)),
        other => panic!("expected Response, got {other:?}"),
    }
}

pub async fn wait_for_obs_connected(state: &StateStore) {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if state.snapshot().await.connected {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("OBS supervisor did not connect to fake OBS");
}

pub async fn next_event_with_timeout(client: &mut IpcClient) -> ServerMessage {
    tokio::time::timeout(Duration::from_millis(500), client.next_event())
        .await
        .expect("timed out waiting for IPC event")
        .expect("failed to read IPC event")
}

pub async fn expect_obs_event(client: &mut IpcClient, expected: Value) {
    match next_event_with_timeout(client).await {
        ServerMessage::Event { topic, data } => {
            assert_eq!(topic, Topic::Events);
            assert_eq!(data, expected);
        }
        other => panic!("expected OBS event, got {other:?}"),
    }
}

pub async fn next_state_event_matching<F>(
    client: &mut IpcClient,
    description: &str,
    matches: F,
) -> Value
where
    F: Fn(&Value) -> bool,
{
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match client
                .next_event()
                .await
                .expect("failed to read state event")
            {
                ServerMessage::Event { topic, data } => {
                    assert_eq!(topic, Topic::State);
                    assert_ne!(
                        data.get("type").and_then(Value::as_str),
                        Some("CurrentProgramSceneChanged")
                    );
                    assert_ne!(
                        data.get("type").and_then(Value::as_str),
                        Some("InputMuteStateChanged")
                    );
                    if matches(&data) {
                        return data;
                    }
                }
                other => panic!("expected state event, got {other:?}"),
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for state event with {description}"))
}

pub async fn drain_logs_until_marker(client: &mut IpcClient, marker: &str) -> Vec<Value> {
    let mut logs = Vec::new();
    loop {
        match next_event_with_timeout(client).await {
            ServerMessage::Event { topic, data } => {
                assert_eq!(topic, Topic::Logs);
                if data.get("message").and_then(Value::as_str) == Some(marker) {
                    return logs;
                }
                logs.push(data);
            }
            other => panic!("expected log event, got {other:?}"),
        }
    }
}

pub fn publish_log_marker(hub: &BroadcastHub, marker: &str) {
    hub.publish_log(LogEvent::new(LogLevel::Info, marker).with_target("tests::server_integration"));
}

pub async fn send_ok(client: &mut IpcClient, name: &str, args: Value) -> Value {
    let resp = client.send_command(cmd(name, args)).await.unwrap();
    let (ok, result, code) = extract_response(resp);
    assert!(ok, "{name} failed with {code:?}");
    result.expect("a successful command answers with a result")
}
