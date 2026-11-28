//! Commands a daemon without OBS answers on its own.

use serde_json::Value;
use tempfile::TempDir;

use crate::support::daemon::TestDaemon;
use crate::support::ipc::{cmd, extract_response};

#[tokio::test]
async fn ping_returns_pong() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    let resp = client.send_command(cmd("ping", Value::Null)).await.unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok);
    assert_eq!(result.unwrap()["message"], "pong");
}

#[tokio::test]
async fn get_server_status_returns_fields() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    let resp = client
        .send_command(cmd("get_server_status", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok);
    let data = result.unwrap();
    let mut keys: Vec<&str> = data
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "client_count",
            "last_error",
            "obs_connected",
            "pid",
            "reconnecting",
            "socket_path",
            "uptime_seconds"
        ]
    );
    assert_eq!(data["pid"], std::process::id());
    assert!(data["uptime_seconds"].is_u64());
    assert_eq!(data["socket_path"], daemon.socket_path.to_str().unwrap());
    assert_eq!(
        data["client_count"], 1,
        "only this test's client is connected"
    );
    assert_eq!(data["obs_connected"], false);
    assert_eq!(data["reconnecting"], false);
    assert_eq!(data["last_error"], Value::Null);
}

#[tokio::test]
async fn get_obs_status_when_disconnected() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    let resp = client
        .send_command(cmd("get_obs_status", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok);
    assert_eq!(result.unwrap()["connected"], false);
}

#[tokio::test]
async fn set_scene_returns_obs_unavailable_when_disconnected() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    let resp = client
        .send_command(cmd("set_scene", serde_json::json!({ "target": "Main" })))
        .await
        .unwrap();
    let (ok, _, code) = extract_response(resp);
    assert!(!ok, "set_scene should fail without OBS");
    assert_eq!(code.as_deref(), Some("OBS_UNAVAILABLE"));
}

#[tokio::test]
async fn unknown_command_returns_error() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    let resp = client
        .send_command(cmd("nonexistent_cmd", Value::Null))
        .await
        .unwrap();
    let (ok, _, code) = extract_response(resp);
    assert!(!ok);
    assert_eq!(code.as_deref(), Some("COMMAND_PARSE_ERROR"));
}

#[tokio::test]
async fn validate_config_succeeds_with_default_config() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    let resp = client
        .send_command(cmd("validate_config", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok, "validate_config should succeed with defaults");
    assert_eq!(result.unwrap()["valid"], true);
}

#[tokio::test]
async fn get_snapshot_returns_state_fields() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    let resp = client
        .send_command(cmd("get_snapshot", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok);
    let data = result.unwrap();
    assert!(data.get("connected").is_some());
    assert!(data.get("scenes").is_some());
    assert!(data.get("audio_inputs").is_some());
}

#[tokio::test]
async fn mute_target_missing_returns_obs_unavailable_without_obs() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    let resp = client
        .send_command(cmd("mute", serde_json::json!({ "target": "Mic" })))
        .await
        .unwrap();
    let (ok, _, code) = extract_response(resp);
    assert!(!ok);
    assert_eq!(code.as_deref(), Some("OBS_UNAVAILABLE"));
}

#[tokio::test]
async fn socket_file_exists_while_server_runs() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;

    assert!(
        daemon.socket_path.exists(),
        "socket file should exist while server is running"
    );

    daemon.shutdown.send(true).unwrap();
}

#[tokio::test]
async fn server_handles_multiple_sequential_clients() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;

    // Connect multiple clients sequentially and verify each gets a valid response.
    for i in 0..3 {
        let mut client = daemon.client().await;
        let resp = client.send_command(cmd("ping", Value::Null)).await.unwrap();
        let (ok, result, _) = extract_response(resp);
        assert!(ok, "client {i} ping failed");
        assert_eq!(result.unwrap()["message"], "pong");
    }
}
