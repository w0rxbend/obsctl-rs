//! Characterization: every IPC command has a success and a failure test.

use std::time::Duration;

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::config::model::Config;
use obsctl_rs::ipc::unix_client::IpcClient;
use obsctl_rs::snapshot::{AudioState, ObsSnapshot, SceneState};

use crate::config_reload::VALID_TEST_CONFIG_YAML;
use crate::scene_profiles::commands::start_scene_profile_server;
use crate::support::daemon::{TestDaemon, TestDaemonHandle};
use crate::support::fake_obs_server::{FakeObsAuth, PreparedResponse, spawn_fake_obs};
use crate::support::ipc::{cmd, extract_response, send_ok};
use crate::support::obs::{config_for, connect_to};

/// A daemon holding an identified client of a fresh fake OBS, with a snapshot
/// listing the fake's profiles and scene collections, one scene, `Main`, and
/// one input, `Mic`.
pub(crate) async fn start_characterization_daemon(
    dir: &TempDir,
) -> (
    TestDaemonHandle,
    crate::support::fake_obs_server::FakeObsHandle,
) {
    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    let cfg = config_for(fake_obs.addr);
    let obs_client = connect_to(&cfg).await.client;
    let snapshot = ObsSnapshot {
        connected: true,
        profiles: vec!["Default".to_string(), "Streaming".to_string()],
        current_profile: Some("Default".to_string()),
        scene_collections: vec!["Podcast".to_string(), "Gaming".to_string()],
        current_scene_collection: Some("Podcast".to_string()),
        current_scene: Some("Main".to_string()),
        scenes: vec![SceneState {
            name: "Main".to_string(),
            active: true,
            ..SceneState::default()
        }],
        audio_inputs: vec![AudioState {
            name: "Mic".to_string(),
            ..AudioState::default()
        }],
        ..ObsSnapshot::default()
    };
    let daemon = TestDaemon::new(dir)
        .config(cfg)
        .obs_client(obs_client)
        .seed(snapshot)
        .start()
        .await;
    (daemon, fake_obs)
}

pub(crate) async fn send_err(client: &mut IpcClient, name: &str, args: Value) -> String {
    let resp = client.send_command(cmd(name, args)).await.unwrap();
    let (ok, result, code) = extract_response(resp);
    assert!(!ok, "{name} should fail, answered {result:?}");
    code.expect("a failed command carries an error code")
}

#[tokio::test]
async fn set_profile_asks_obs_and_leaves_the_snapshot_to_obs_events() {
    let dir = TempDir::new().unwrap();
    let (daemon, mut fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;

    let result = send_ok(
        &mut client,
        "set_profile",
        serde_json::json!({ "target": "Streaming" }),
    )
    .await;

    assert_eq!(
        result,
        serde_json::json!({
            "action": "profile_set",
            "message": "profile set: Streaming",
            "target": "Streaming",
        })
    );
    let request = fake_obs
        .wait_for_request("SetCurrentProfile", Duration::from_secs(2))
        .await;
    assert_eq!(request, serde_json::json!({ "profileName": "Streaming" }));
    assert_eq!(
        daemon.state.snapshot().await.current_profile.as_deref(),
        Some("Default"),
        "the reply does not wait for OBS to report the switch"
    );
    fake_obs.shutdown();
}

#[tokio::test]
async fn set_profile_refuses_an_unknown_profile_without_asking_obs() {
    let dir = TempDir::new().unwrap();
    let (daemon, mut fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;
    fake_obs.forget_requests();

    let code = send_err(
        &mut client,
        "set_profile",
        serde_json::json!({ "target": "Nope" }),
    )
    .await;
    assert_eq!(code, "PROFILE_NOT_FOUND");

    // The first SetCurrentProfile OBS sees is this one, not the refused one.
    send_ok(
        &mut client,
        "set_profile",
        serde_json::json!({ "target": "Default" }),
    )
    .await;
    let request = fake_obs
        .wait_for_request("SetCurrentProfile", Duration::from_secs(2))
        .await;
    assert_eq!(request, serde_json::json!({ "profileName": "Default" }));
    fake_obs.shutdown();
}

#[tokio::test]
async fn set_scene_collection_asks_obs() {
    let dir = TempDir::new().unwrap();
    let (daemon, mut fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;

    let result = send_ok(
        &mut client,
        "set_scene_collection",
        serde_json::json!({ "target": "Gaming" }),
    )
    .await;

    assert_eq!(
        result,
        serde_json::json!({
            "action": "scene_collection_set",
            "message": "scene collection set: Gaming",
            "target": "Gaming",
        })
    );
    let request = fake_obs
        .wait_for_request("SetCurrentSceneCollection", Duration::from_secs(2))
        .await;
    assert_eq!(
        request,
        serde_json::json!({ "sceneCollectionName": "Gaming" })
    );
    fake_obs.shutdown();
}

#[tokio::test]
async fn set_scene_collection_refuses_an_unknown_collection() {
    let dir = TempDir::new().unwrap();
    let (daemon, fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;

    let code = send_err(
        &mut client,
        "set_scene_collection",
        serde_json::json!({ "target": "Nope" }),
    )
    .await;

    assert_eq!(code, "SCENE_COLLECTION_NOT_FOUND");
    fake_obs.shutdown();
}

#[tokio::test]
async fn unmute_asks_obs_to_unmute_the_input() {
    let dir = TempDir::new().unwrap();
    let (daemon, mut fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;

    let result = send_ok(
        &mut client,
        "unmute",
        serde_json::json!({ "target": "Mic" }),
    )
    .await;

    assert_eq!(
        result,
        serde_json::json!({
            "action": "unmuted",
            "message": "unmuted: Mic",
            "target": "Mic",
        })
    );
    let request = fake_obs
        .wait_for_request("SetInputMute", Duration::from_secs(2))
        .await;
    assert_eq!(
        request,
        serde_json::json!({ "inputName": "Mic", "inputMuted": false })
    );
    fake_obs.shutdown();
}

#[tokio::test]
async fn unmute_refuses_an_unknown_input() {
    let dir = TempDir::new().unwrap();
    let (daemon, fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;

    let code = send_err(
        &mut client,
        "unmute",
        serde_json::json!({ "target": "Nope" }),
    )
    .await;

    assert_eq!(code, "AUDIO_INPUT_NOT_FOUND");
    fake_obs.shutdown();
}

#[tokio::test]
async fn toggle_mute_asks_obs_to_toggle_the_input() {
    let dir = TempDir::new().unwrap();
    let (daemon, mut fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;

    let result = send_ok(
        &mut client,
        "toggle_mute",
        serde_json::json!({ "target": "Mic" }),
    )
    .await;

    assert_eq!(
        result,
        serde_json::json!({
            "action": "mute_toggled",
            "message": "mute toggled: Mic",
            "target": "Mic",
        })
    );
    let request = fake_obs
        .wait_for_request("ToggleInputMute", Duration::from_secs(2))
        .await;
    assert_eq!(request, serde_json::json!({ "inputName": "Mic" }));
    fake_obs.shutdown();
}

#[tokio::test]
async fn toggle_mute_reports_an_obs_failure() {
    let dir = TempDir::new().unwrap();
    let (daemon, fake_obs) = start_characterization_daemon(&dir).await;
    fake_obs
        .set_response("ToggleInputMute", PreparedResponse::error("input busy"))
        .await;
    let mut client = daemon.client().await;

    let code = send_err(
        &mut client,
        "toggle_mute",
        serde_json::json!({ "target": "Mic" }),
    )
    .await;

    assert_eq!(code, "OBS_REQUEST_FAILED");
    fake_obs.shutdown();
}

#[tokio::test]
async fn set_volume_sends_the_perceptual_multiplier() {
    let dir = TempDir::new().unwrap();
    let (daemon, mut fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;

    let result = send_ok(
        &mut client,
        "set_volume",
        serde_json::json!({ "target": "Mic", "percent": 50 }),
    )
    .await;

    assert_eq!(
        result,
        serde_json::json!({
            "action": "volume_set",
            "message": "volume set to 50%: Mic",
            "percent": 50,
            "target": "Mic",
        })
    );
    let request = fake_obs
        .wait_for_request("SetInputVolume", Duration::from_secs(2))
        .await;
    assert_eq!(
        request,
        serde_json::json!({ "inputName": "Mic", "inputVolumeMul": 0.25 })
    );
    fake_obs.shutdown();
}

#[tokio::test]
async fn set_volume_refuses_a_percentage_over_100() {
    let dir = TempDir::new().unwrap();
    let (daemon, fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;

    let code = send_err(
        &mut client,
        "set_volume",
        serde_json::json!({ "target": "Mic", "percent": 101 }),
    )
    .await;

    assert_eq!(code, "COMMAND_PARSE_ERROR");
    fake_obs.shutdown();
}

#[tokio::test]
async fn obs_commands_without_obs_answer_obs_unavailable() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    for (name, args) in [
        ("set_profile", serde_json::json!({ "target": "Default" })),
        (
            "set_scene_collection",
            serde_json::json!({ "target": "Podcast" }),
        ),
        ("unmute", serde_json::json!({ "target": "Mic" })),
        ("toggle_mute", serde_json::json!({ "target": "Mic" })),
        (
            "set_volume",
            serde_json::json!({ "target": "Mic", "percent": 50 }),
        ),
    ] {
        assert_eq!(
            send_err(&mut client, name, args).await,
            "OBS_UNAVAILABLE",
            "{name}"
        );
    }
}

#[tokio::test]
async fn reconnect_obs_makes_the_supervisor_connect_again() {
    let mut fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(config_for(fake_obs.addr))
        .with_supervisor()
        .start()
        .await;
    daemon.wait_for_obs_connected().await;
    fake_obs.forget_requests();
    let mut client = daemon.client().await;

    let result = send_ok(&mut client, "reconnect_obs", Value::Null).await;

    assert_eq!(
        result,
        serde_json::json!({
            "action": "reconnect",
            "message": "reconnect triggered",
            "target": null,
        })
    );
    // A fresh connection refreshes the snapshot from scratch.
    fake_obs
        .wait_for_request("GetSceneList", Duration::from_secs(5))
        .await;
    daemon.shutdown.send(true).unwrap();
    fake_obs.shutdown();
}

#[tokio::test]
async fn reconnect_obs_without_a_supervisor_is_an_internal_fault() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    let code = send_err(&mut client, "reconnect_obs", Value::Null).await;

    assert_eq!(
        code, "SERVER_ERROR",
        "a closed reconnect channel is a daemon fault, not OBS being down"
    );
}

#[tokio::test]
async fn shutdown_server_is_refused_unless_the_config_allows_it() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    let code = send_err(&mut client, "shutdown_server", Value::Null).await;

    assert_eq!(code, "SHUTDOWN_DISABLED");
    assert!(!*daemon.shutdown.borrow(), "the daemon keeps running");
}

#[tokio::test]
async fn shutdown_server_signals_shutdown_when_the_config_allows_it() {
    let dir = TempDir::new().unwrap();
    let mut cfg = Config::default();
    cfg.connection.password_env = String::new();
    cfg.server.allow_remote_shutdown = true;
    let daemon = TestDaemon::new(&dir).config(cfg).start().await;
    let mut client = daemon.client().await;

    let result = send_ok(&mut client, "shutdown_server", Value::Null).await;

    assert_eq!(
        result,
        serde_json::json!({
            "action": "shutdown",
            "message": "shutdown initiated",
            "target": null,
        })
    );
    assert!(*daemon.shutdown.borrow(), "the shutdown signal fired");
}

#[tokio::test]
async fn mute_asks_obs_to_mute_the_input() {
    let dir = TempDir::new().unwrap();
    let (daemon, mut fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;

    let result = send_ok(&mut client, "mute", serde_json::json!({ "target": "Mic" })).await;

    assert_eq!(
        result,
        serde_json::json!({
            "action": "muted",
            "message": "muted: Mic",
            "target": "Mic",
        })
    );
    let request = fake_obs
        .wait_for_request("SetInputMute", Duration::from_secs(2))
        .await;
    assert_eq!(
        request,
        serde_json::json!({ "inputName": "Mic", "inputMuted": true })
    );
    fake_obs.shutdown();
}

#[tokio::test]
async fn toggle_outputs_report_an_obs_failure() {
    let dir = TempDir::new().unwrap();
    let (daemon, fake_obs) = start_characterization_daemon(&dir).await;
    for request in ["ToggleStream", "ToggleRecord"] {
        fake_obs
            .set_response(request, PreparedResponse::error("output busy"))
            .await;
    }
    let mut client = daemon.client().await;

    for name in ["toggle_stream", "toggle_record"] {
        assert_eq!(
            send_err(&mut client, name, Value::Null).await,
            "OBS_REQUEST_FAILED",
            "{name}"
        );
    }
    fake_obs.shutdown();
}

#[tokio::test]
async fn dump_config_without_obs_answers_obs_unavailable() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("config.yml");
    std::fs::write(&config_path, VALID_TEST_CONFIG_YAML).unwrap();
    let daemon = TestDaemon::new(&dir)
        .config_file(&config_path)
        .start()
        .await;
    let mut client = daemon.client().await;

    let code = send_err(&mut client, "dump_config", Value::Null).await;

    assert_eq!(code, "OBS_UNAVAILABLE");
}

#[tokio::test]
async fn delete_scene_profile_refuses_an_unknown_name() {
    let dir = TempDir::new().unwrap();
    let (mut client, _config_path, _daemon) = start_scene_profile_server(&dir).await;

    let code = send_err(
        &mut client,
        "delete_scene_profile",
        serde_json::json!({ "target": "nope" }),
    )
    .await;

    assert_eq!(
        code, "CONFIG_INVALID",
        "the same code an unknown set_scene_profile gets"
    );
}

#[tokio::test]
async fn commands_without_arguments_refuse_a_payload() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    for name in [
        "ping",
        "get_server_status",
        "get_obs_status",
        "get_snapshot",
        "validate_config",
        "reload_config",
        "reconnect_obs",
        "shutdown_server",
        "dump_config",
        "toggle_stream",
        "toggle_record",
        "clear_scene_profile",
        "list_scene_profiles",
    ] {
        let resp = client
            .send_command(cmd(name, serde_json::json!({ "unexpected": 1 })))
            .await
            .unwrap();
        let (ok, _, code) = extract_response(resp);
        assert!(!ok, "{name} accepted a payload it takes no arguments for");
        assert_eq!(code.as_deref(), Some("COMMAND_PARSE_ERROR"), "{name}");
    }
}
