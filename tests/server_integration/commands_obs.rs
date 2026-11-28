//! Commands that go to OBS, against a daemon holding a fake-OBS client.

use std::time::Duration;

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::ipc::protocol::{ServerMessage, exit_code_for_public_error_code};
use obsctl_rs::ipc::unix_client::IpcClient;
use obsctl_rs::obs::state::{ObsSnapshot, SceneState};

use crate::support::daemon::{TestDaemon, TestDaemonHandle};
use crate::support::fake_obs_server::{FakeObsAuth, PreparedResponse, spawn_fake_obs};
use crate::support::ipc::{cmd, extract_response, send_ok};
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

/// The reply names the state OBS reports it switched the output to.
#[tokio::test]
async fn toggle_outputs_report_the_state_obs_switched_to() {
    for (command, request, active, message) in [
        ("toggle_stream", "ToggleStream", true, "streaming started"),
        ("toggle_stream", "ToggleStream", false, "streaming stopped"),
        ("toggle_record", "ToggleRecord", true, "recording started"),
        ("toggle_record", "ToggleRecord", false, "recording stopped"),
    ] {
        let dir = TempDir::new().unwrap();
        let (mut client, _daemon, fake_obs) = start_obs_connected_server(&dir).await;
        fake_obs
            .set_response(
                request,
                PreparedResponse::success(serde_json::json!({ "outputActive": active })),
            )
            .await;

        let resp = client
            .send_command(cmd(command, Value::Null))
            .await
            .unwrap();
        let (ok, result, _) = extract_response(resp);
        assert!(ok, "{command} should succeed");
        assert_eq!(
            result.unwrap()["message"],
            message,
            "{command} active={active}"
        );

        fake_obs.shutdown();
    }
}

/// `obsctl scene 1` means the first scene the dashboard shows: with the first
/// OBS scene hidden, that is the second one.
#[tokio::test]
async fn a_scene_row_number_skips_hidden_scenes() {
    let mut fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    let cfg = config_for(fake_obs.addr);
    let obs_client = connect_to(&cfg).await.client;
    let scene = |name: &str, hidden: bool| SceneState {
        name: name.to_string(),
        hidden,
        ..SceneState::default()
    };
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(cfg)
        .obs_client(obs_client)
        .seed(ObsSnapshot {
            connected: true,
            scenes: vec![
                scene("Utility BG", true),
                scene("Main", false),
                scene("BRB", false),
            ],
            ..ObsSnapshot::default()
        })
        .start()
        .await;
    let mut client = daemon.client().await;

    let result = send_ok(
        &mut client,
        "set_scene",
        serde_json::json!({ "target": "1" }),
    )
    .await;

    assert_eq!(result["message"], "scene set: Main");
    let request = fake_obs
        .wait_for_request("SetCurrentProgramScene", Duration::from_secs(2))
        .await;
    assert_eq!(request, serde_json::json!({ "sceneName": "Main" }));
    fake_obs.shutdown();
}
