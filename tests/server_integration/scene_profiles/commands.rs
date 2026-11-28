//! Scene-profile commands against a seeded daemon; each checks the config file.

use std::path::{Path, PathBuf};

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::config::loader;
use obsctl_rs::config::model::Config;
use obsctl_rs::ipc::protocol::TOPIC_STATE;
use obsctl_rs::ipc::unix_client::IpcClient;
use obsctl_rs::obs::state::{ObsSnapshot, SceneState};

use crate::support::daemon::{TestDaemon, TestDaemonHandle};
use crate::support::ipc::{next_state_event_matching, send_ok};
use crate::support::snapshots::scene_hidden;

/// The config the scene-profile tests work on.
///
/// Two scenes whose per-scene `hidden` flags disagree with each other — that
/// is the baseline — and one scene profile that hides the *other* one. A
/// profile that only re-hid what the flags already hide could not tell the
/// two rules apart.
pub(crate) const SCENE_PROFILE_CONFIG_YAML: &str = r#"version: 1
connection:
  password_env: ""
scenes:
  - name: "Main"
    hidden: false
  - name: "Utility BG"
    hidden: true
scene_profiles:
  - name: "streaming"
    hidden:
      - "Main"
"#;

/// A daemon holding [`SCENE_PROFILE_CONFIG_YAML`], with the snapshot seeded as
/// if OBS had reported both scenes. Hands back the config file path, because
/// what these tests care about is what ends up written there.
pub(crate) async fn start_scene_profile_server(
    dir: &TempDir,
) -> (IpcClient, PathBuf, TestDaemonHandle) {
    let config_path = dir.path().join("config.yml");
    std::fs::write(&config_path, SCENE_PROFILE_CONFIG_YAML).unwrap();

    let daemon = TestDaemon::new(dir)
        .config_file(&config_path)
        .seed(ObsSnapshot {
            connected: true,
            scenes: vec![
                SceneState {
                    name: "Main".to_string(),
                    ..SceneState::default()
                },
                SceneState {
                    name: "Utility BG".to_string(),
                    ..SceneState::default()
                },
            ],
            ..ObsSnapshot::default()
        })
        .start()
        .await;

    (daemon.client().await, config_path, daemon)
}

/// What the config file itself says, loaded the way the daemon loads it.
///
/// The scene-profile commands are only useful if the change outlives the
/// process, so every one of these tests checks the file and not just the
/// daemon's answer.
pub(crate) fn read_config_from_disk(path: &Path) -> Config {
    loader::load_with_warnings(path)
        .expect("the config file the daemon just wrote must still load")
        .0
}

#[tokio::test]
async fn save_scene_profile_writes_the_config_and_appears_in_the_snapshot() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, daemon) = start_scene_profile_server(&dir).await;

    // Subscribed before the save, so the broadcast the save causes cannot be
    // missed. The initial snapshot pushed on subscribe arrives first and does
    // not carry the new profile, which is what the predicate skips past.
    let mut subscriber = daemon.client().await;
    subscriber.subscribe(&[TOPIC_STATE]).await.unwrap();

    let result = send_ok(
        &mut client,
        "save_scene_profile",
        serde_json::json!({ "target": "podcast", "hidden": ["Utility BG"] }),
    )
    .await;
    assert_eq!(result["message"], "scene profile saved: podcast");
    assert_eq!(result["created"], true);
    assert_eq!(result["hidden"], 1);

    let on_disk = read_config_from_disk(&config_path);
    let saved = on_disk
        .scene_profiles
        .iter()
        .find(|profile| profile.name == "podcast")
        .expect("the saved scene profile must be in the file");
    assert_eq!(saved.hidden, vec!["Utility BG".to_string()]);
    assert_eq!(
        on_disk.scene_profiles.len(),
        2,
        "saving a new profile must not disturb the existing one"
    );
    assert!(
        on_disk.active_scene_profile.is_none(),
        "saving must not switch the saved profile on"
    );

    let state = next_state_event_matching(&mut subscriber, "the saved scene profile", |data| {
        data["scene_profiles"]
            .as_array()
            .is_some_and(|profiles| profiles.iter().any(|p| p["name"] == "podcast"))
    })
    .await;
    assert_eq!(state["active_scene_profile"], Value::Null);
}

#[tokio::test]
async fn activating_a_scene_profile_hides_exactly_its_scenes_in_the_snapshot() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    let result = send_ok(
        &mut client,
        "set_scene_profile",
        serde_json::json!({ "target": "streaming" }),
    )
    .await;
    assert_eq!(result["message"], "scene profile set: streaming");
    assert_eq!(result["hidden"], 1);

    let snapshot = send_ok(&mut client, "get_snapshot", Value::Null).await;
    assert_eq!(snapshot["active_scene_profile"], "streaming");
    assert!(
        scene_hidden(&snapshot, "Main"),
        "the profile lists Main, so Main is hidden"
    );
    assert!(
        !scene_hidden(&snapshot, "Utility BG"),
        "an active profile replaces the per-scene flags rather than adding to \
         them, so a scene it omits is visible even though scenes: hides it"
    );

    assert_eq!(
        read_config_from_disk(&config_path).active_scene_profile,
        Some("streaming".to_string())
    );
}

#[tokio::test]
async fn clearing_the_scene_profile_restores_the_per_scene_baseline() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    send_ok(
        &mut client,
        "set_scene_profile",
        serde_json::json!({ "target": "streaming" }),
    )
    .await;

    let result = send_ok(&mut client, "clear_scene_profile", Value::Null).await;
    assert_eq!(result["message"], "scene profile cleared");

    let snapshot = send_ok(&mut client, "get_snapshot", Value::Null).await;
    assert_eq!(snapshot["active_scene_profile"], Value::Null);
    assert!(!scene_hidden(&snapshot, "Main"));
    assert!(scene_hidden(&snapshot, "Utility BG"));

    let on_disk = read_config_from_disk(&config_path);
    assert!(on_disk.active_scene_profile.is_none());
    assert_eq!(
        on_disk.scene_profiles.len(),
        1,
        "clearing switches a profile off, it does not delete it"
    );
}

/// The count a client puts on its status line has to be the number of rows the
/// user will watch disappear, not the number of lines the config file holds.
///
/// A profile's `hidden` list outlives the scenes it names: rename a scene in
/// OBS and its old spelling stays in the file, hiding nothing. Reporting the
/// entries made the TUI's status line say "hiding 2 scenes" while its own
/// badge — which counts the rows that actually went — said 1.
#[tokio::test]
async fn a_scene_profile_reports_the_scenes_it_really_hides_not_what_it_lists() {
    let dir = TempDir::new().unwrap();
    let (mut client, _config_path, _daemon) = start_scene_profile_server(&dir).await;

    // "Renamed Away" is not one of the two scenes the daemon has been told
    // about, so it can never hide anything.
    let result = send_ok(
        &mut client,
        "save_scene_profile",
        serde_json::json!({
            "target": "podcast",
            "hidden": ["Utility BG", "Renamed Away"],
        }),
    )
    .await;
    assert_eq!(
        result["hidden"], 1,
        "only one of the two entries names a scene OBS has"
    );
    assert_eq!(
        result["listed"], 2,
        "and the file's own count is reported beside it, not instead of it"
    );

    let result = send_ok(
        &mut client,
        "set_scene_profile",
        serde_json::json!({ "target": "podcast" }),
    )
    .await;
    assert_eq!(result["hidden"], 1);
    assert_eq!(result["listed"], 2);

    // Which is exactly what the snapshot then shows: one scene hidden.
    let snapshot = send_ok(&mut client, "get_snapshot", Value::Null).await;
    assert!(scene_hidden(&snapshot, "Utility BG"));
    assert!(!scene_hidden(&snapshot, "Main"));
}

/// A save reports whether it just changed the profile that is *in effect*.
///
/// Saving never switches a profile on, but editing the one already on
/// re-resolves the scene list as it writes — the rows move while the reply is
/// on its way back. A client that answered every save with "the active profile
/// is unchanged" was describing the pointer while the user watched the list.
#[tokio::test]
async fn a_save_says_whether_it_touched_the_profile_in_effect() {
    let dir = TempDir::new().unwrap();
    let (mut client, _config_path, _daemon) = start_scene_profile_server(&dir).await;

    // Nothing is active yet, so this save moves nothing on screen.
    let result = send_ok(
        &mut client,
        "save_scene_profile",
        serde_json::json!({ "target": "streaming", "hidden": ["Main"] }),
    )
    .await;
    assert_eq!(result["active"], false);

    send_ok(
        &mut client,
        "set_scene_profile",
        serde_json::json!({ "target": "streaming" }),
    )
    .await;

    // The same save now lands on the profile in effect, and the scene list
    // really does change under it.
    let result = send_ok(
        &mut client,
        "save_scene_profile",
        serde_json::json!({ "target": "streaming", "hidden": ["Utility BG"] }),
    )
    .await;
    assert_eq!(result["active"], true);
    assert_eq!(result["created"], false);

    let snapshot = send_ok(&mut client, "get_snapshot", Value::Null).await;
    assert!(
        !scene_hidden(&snapshot, "Main"),
        "the scene the profile used to hide is back"
    );
    assert!(
        scene_hidden(&snapshot, "Utility BG"),
        "and the one it hides now is gone from the list"
    );

    // A rename carries `active_scene_profile` with it, so the renamed profile
    // is still the one in effect and the reply has to say so.
    let result = send_ok(
        &mut client,
        "save_scene_profile",
        serde_json::json!({
            "target": "night",
            "hidden": ["Utility BG"],
            "rename_from": "streaming",
        }),
    )
    .await;
    assert_eq!(result["renamed"], true);
    assert_eq!(result["active"], true);
}

#[tokio::test]
async fn list_scene_profiles_reports_what_the_config_holds() {
    let dir = TempDir::new().unwrap();
    let (mut client, _config_path, _daemon) = start_scene_profile_server(&dir).await;

    let listing = send_ok(&mut client, "list_scene_profiles", Value::Null).await;
    assert_eq!(listing["active"], Value::Null);
    assert_eq!(
        listing["profiles"],
        serde_json::json!([{ "name": "streaming", "hidden": ["Main"] }])
    );

    send_ok(
        &mut client,
        "set_scene_profile",
        serde_json::json!({ "target": "streaming" }),
    )
    .await;

    let listing = send_ok(&mut client, "list_scene_profiles", Value::Null).await;
    assert_eq!(listing["active"], "streaming");
}
