//! `reload_config`, the reload after `dump_config`, and the config the reload
//! tests share.

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::ipc::protocol::{LogEvent, LogLevel, ServerMessage, TOPIC_LOGS, Topic};
use obsctl_rs::obs::state::{ObsSnapshot, SceneState};

use crate::support::daemon::TestDaemon;
use crate::support::fake_obs_server::{FakeObsAuth, spawn_fake_obs};
use crate::support::ipc::{cmd, extract_response, send_ok};
use crate::support::obs::{config_for, connect_to};

pub(crate) const VALID_TEST_CONFIG_YAML: &str = r#"version: 1
server:
  socket_path: ~
  pid_file: ~
  allow_remote_shutdown: false
  start_embedded_if_missing: true
connection:
  host: "127.0.0.1"
  port: 4455
  password_env: ""
  connect_timeout_ms: 3000
  request_timeout_ms: 2500
reconnect:
  enabled: true
  endless: true
  initial_delay_ms: 500
  max_delay_ms: 10000
  multiplier: 1.8
  jitter_ms: 250
ui:
  refresh_interval_ms: 250
  command_palette_prefix: "/"
  show_icons: true
  theme: "default"
scenes: []
scene_profiles:
  # Hides nothing on purpose: a profile naming a scene the (empty) list above
  # does not mention is a validation warning, and the tests using this config
  # assert on what a clean load reports.
  - name: "streaming"
    hidden: []
active_scene_profile: ~
audio:
  inputs: []
keymap:
  quit: ["q", "ctrl+c"]
  command_palette: ["/", ":"]
  reload_config: ["r"]
  dump_config: ["D"]
"#;

#[tokio::test]
async fn reload_config_updates_scene_aliases_in_snapshot() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("config.yml");
    std::fs::write(&config_path, VALID_TEST_CONFIG_YAML).unwrap();

    // Seeded as if OBS had reported a scene list.
    let daemon = TestDaemon::new(&dir)
        .config_file(&config_path)
        .seed(ObsSnapshot {
            scenes: vec![SceneState {
                name: "Main Scene".to_string(),
                ..SceneState::default()
            }],
            ..ObsSnapshot::default()
        })
        .start()
        .await;
    let mut client = daemon.client().await;

    // Write an updated config that assigns an alias to the existing scene.
    let updated_yaml = VALID_TEST_CONFIG_YAML.replace(
        "scenes: []",
        "scenes:\n  - name: \"Main Scene\"\n    alias: \"main\"",
    );
    std::fs::write(&config_path, updated_yaml).unwrap();

    let resp = client
        .send_command(cmd("reload_config", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok, "reload_config should succeed with valid config");
    assert_eq!(result.unwrap()["message"], "config reloaded");

    // The snapshot should now reflect the alias from the reloaded config.
    let resp = client
        .send_command(cmd("get_snapshot", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok);
    let data = result.unwrap();
    let scenes = data["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes.len(), 1, "scene count should be unchanged");
    assert_eq!(scenes[0]["name"], "Main Scene");
    assert_eq!(
        scenes[0]["alias"], "main",
        "alias should reflect reloaded config"
    );
}

#[tokio::test]
async fn reload_config_publishes_typed_log_event() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("config.yml");
    std::fs::write(&config_path, VALID_TEST_CONFIG_YAML).unwrap();

    let daemon = TestDaemon::new(&dir)
        .config_file(&config_path)
        .start()
        .await;
    let mut command_client = daemon.client().await;
    let mut logs_client = daemon.client().await;
    logs_client.subscribe(&[TOPIC_LOGS]).await.unwrap();

    let resp = command_client
        .send_command(cmd("reload_config", Value::Null))
        .await
        .unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok, "reload_config should succeed with valid config");
    assert_eq!(result.unwrap()["message"], "config reloaded");

    let event = logs_client.next_event().await.unwrap();
    match event {
        ServerMessage::Event { topic, data } => {
            assert_eq!(topic, Topic::Logs);
            let log_event: LogEvent = serde_json::from_value(data).unwrap();
            assert_eq!(log_event.level, LogLevel::Info);
            assert_eq!(log_event.message, "Config reloaded");
            assert_eq!(
                log_event.target.as_deref(),
                Some("obsctl_rs::server::command_executor")
            );
        }
        other => panic!("expected log event, got {other:?}"),
    }
}

#[tokio::test]
async fn reload_config_returns_config_invalid_for_bad_file() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("config.yml");
    std::fs::write(&config_path, VALID_TEST_CONFIG_YAML).unwrap();

    let daemon = TestDaemon::new(&dir)
        .config_file(&config_path)
        .start()
        .await;
    let mut client = daemon.client().await;

    // Overwrite with a config that will fail schema validation.
    std::fs::write(&config_path, "version: 99\n").unwrap();

    let resp = client
        .send_command(cmd("reload_config", Value::Null))
        .await
        .unwrap();
    let (ok, _, code) = extract_response(resp);
    assert!(!ok, "reload_config should fail for invalid config");
    assert_eq!(
        code.as_deref(),
        Some("CONFIG_INVALID"),
        "error code should be CONFIG_INVALID"
    );

    // Server should remain usable with the previous config still active.
    let resp = client.send_command(cmd("ping", Value::Null)).await.unwrap();
    let (ok, result, _) = extract_response(resp);
    assert!(ok, "server should still respond after failed reload");
    assert_eq!(result.unwrap()["message"], "pong");
}

/// `dump-config` rebuilds the file from OBS on top of what is on disk, then
/// reloads it. The snapshot has to follow that reload, or an alias edited by
/// hand since startup stays unknown to `scene` until the next `reload-config`.
#[tokio::test]
async fn a_dump_reprojects_hand_edited_metadata() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("config.yml");
    let with_alias = |alias: &str| {
        format!(
            "version: 1\nconnection:\n  password_env: \"\"\nscenes:\n  - name: \"Main\"\n    alias: \"{alias}\"\n"
        )
    };
    std::fs::write(&config_path, with_alias("old")).unwrap();

    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    let obs_client = connect_to(&config_for(fake_obs.addr)).await.client;
    let daemon = TestDaemon::new(&dir)
        .config_file(&config_path)
        .obs_client(obs_client)
        .seed(ObsSnapshot {
            connected: true,
            scenes: ["Main", "BRB"]
                .map(|name| SceneState {
                    name: name.to_string(),
                    ..SceneState::default()
                })
                .to_vec(),
            ..ObsSnapshot::default()
        })
        .start()
        .await;
    let mut client = daemon.client().await;

    std::fs::write(&config_path, with_alias("new")).unwrap();
    send_ok(&mut client, "dump_config", Value::Null).await;

    let snapshot = send_ok(&mut client, "get_snapshot", Value::Null).await;
    let main = snapshot["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|scene| scene["name"] == "Main")
        .unwrap();
    assert_eq!(main["alias"], "new");
    let result = send_ok(
        &mut client,
        "set_scene",
        serde_json::json!({ "target": "new" }),
    )
    .await;
    assert_eq!(result["message"], "scene set: Main");
    fake_obs.shutdown();
}
