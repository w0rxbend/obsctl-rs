//! Commands that go to OBS, against a daemon holding a fake-OBS client.

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::ipc::protocol::{ServerMessage, exit_code_for_public_error_code};
use obsctl_rs::ipc::unix_client::IpcClient;
use obsctl_rs::obs::state::{ObsSnapshot, SceneState};

use crate::support::daemon::{TestDaemon, TestDaemonHandle};
use crate::support::fake_obs_server::{FakeObsAuth, PreparedResponse, spawn_fake_obs};
use crate::support::ipc::{cmd, extract_response};
use crate::support::obs::{config_for, connect_to};

#[tokio::test]
async fn obs_command_timeout_returns_request_timeout_ipc_code_and_exit_4() {
    const TIMEOUT_MS: u64 = 75;

    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    // Held until after the daemon has given up on it: the reply is late.
    let (late, gate) = PreparedResponse::success(Value::Null).gated();
    fake_obs.set_response("SetCurrentProgramScene", late).await;

    let mut cfg = config_for(fake_obs.addr);
    cfg.connection.request_timeout_ms = TIMEOUT_MS;
    let obs_client = connect_to(&cfg).await.client;

    let snapshot = ObsSnapshot {
        connected: true,
        current_scene: Some("Main".to_string()),
        scenes: vec![SceneState {
            name: "Main".to_string(),
            active: true,
            ..SceneState::default()
        }],
        ..ObsSnapshot::default()
    };
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(cfg)
        .obs_client(obs_client)
        .seed(snapshot)
        .start()
        .await;
    let mut client = daemon.client().await;

    let resp = client
        .send_command(cmd("set_scene", serde_json::json!({ "target": "Main" })))
        .await
        .unwrap();
    let (code, message) = match resp {
        ServerMessage::Response {
            ok: false,
            error: Some(error),
            ..
        } => (error.code, error.message),
        other => panic!("expected timeout error response, got {other:?}"),
    };
    assert_eq!(code, "REQUEST_TIMEOUT");
    assert_eq!(exit_code_for_public_error_code(&code), 4);
    assert_eq!(message, "request timed out");

    // The next request is answered right after the late reply, on the same
    // connection, so the late reply reaches the client first.
    fake_obs
        .set_response(
            "SetCurrentProgramScene",
            PreparedResponse::success(Value::Null),
        )
        .await;
    gate.release();

    let resp = client
        .send_command(cmd("set_scene", serde_json::json!({ "target": "Main" })))
        .await
        .unwrap();
    let (ok, result, code) = extract_response(resp);
    assert!(ok, "subsequent command should succeed: {code:?}");
    assert_eq!(result.unwrap()["message"], "scene set: Main");

    fake_obs.shutdown();
}

async fn start_obs_connected_server(
    dir: &TempDir,
) -> (
    IpcClient,
    TestDaemonHandle,
    crate::support::fake_obs_server::FakeObsHandle,
) {
    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;

    let mut cfg = config_for(fake_obs.addr);
    cfg.connection.request_timeout_ms = 500;
    let obs_client = connect_to(&cfg).await.client;

    let snapshot = ObsSnapshot {
        connected: true,
        ..ObsSnapshot::default()
    };

    let daemon = TestDaemon::new(dir)
        .config(cfg)
        .obs_client(obs_client)
        .seed(snapshot)
        .start()
        .await;
    (daemon.client().await, daemon, fake_obs)
}

#[tokio::test]
async fn toggle_stream_returns_streaming_started_when_active() {
    let dir = TempDir::new().unwrap();
    let (mut client, _daemon, fake_obs) = start_obs_connected_server(&dir).await;

    fake_obs
        .set_response(
            "ToggleStream",
            PreparedResponse::success(serde_json::json!({ "outputActive": true })),
        )
        .await;

    let resp = client
        .send_command(cmd("toggle_stream", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok, "toggle_stream should succeed");
    assert_eq!(result.unwrap()["message"], "streaming started");

    fake_obs.shutdown();
}

#[tokio::test]
async fn toggle_stream_returns_streaming_stopped_when_inactive() {
    let dir = TempDir::new().unwrap();
    let (mut client, _daemon, fake_obs) = start_obs_connected_server(&dir).await;

    fake_obs
        .set_response(
            "ToggleStream",
            PreparedResponse::success(serde_json::json!({ "outputActive": false })),
        )
        .await;

    let resp = client
        .send_command(cmd("toggle_stream", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok, "toggle_stream should succeed");
    assert_eq!(result.unwrap()["message"], "streaming stopped");

    fake_obs.shutdown();
}

#[tokio::test]
async fn toggle_record_returns_recording_started_when_active() {
    let dir = TempDir::new().unwrap();
    let (mut client, _daemon, fake_obs) = start_obs_connected_server(&dir).await;

    fake_obs
        .set_response(
            "ToggleRecord",
            PreparedResponse::success(serde_json::json!({ "outputActive": true })),
        )
        .await;

    let resp = client
        .send_command(cmd("toggle_record", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok, "toggle_record should succeed");
    assert_eq!(result.unwrap()["message"], "recording started");

    fake_obs.shutdown();
}

#[tokio::test]
async fn toggle_record_returns_recording_stopped_when_inactive() {
    let dir = TempDir::new().unwrap();
    let (mut client, _daemon, fake_obs) = start_obs_connected_server(&dir).await;

    fake_obs
        .set_response(
            "ToggleRecord",
            PreparedResponse::success(serde_json::json!({ "outputActive": false })),
        )
        .await;

    let resp = client
        .send_command(cmd("toggle_record", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok, "toggle_record should succeed");
    assert_eq!(result.unwrap()["message"], "recording stopped");

    fake_obs.shutdown();
}
