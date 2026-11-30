//! Scene-profile edits that must leave the file right: no-op writes, delete,
//! rename, refusals, and surviving a dump or a hand edit.

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::ipc::protocol::MAX_HIDDEN_SCENES_PER_PROFILE;
use obsctl_rs::snapshot::ObsSnapshot;

use super::commands::{
    SCENE_PROFILE_CONFIG_YAML, read_config_from_disk, start_scene_profile_server,
};
use crate::support::daemon::TestDaemon;
use crate::support::fake_obs_server::{FakeObsAuth, spawn_fake_obs};
use crate::support::ipc::{cmd, extract_response, send_ok};
use crate::support::obs::{config_for, connect_to};
use crate::support::snapshots::scene_hidden;

/// A command that asks for a state the config file is already in must not
/// rewrite the file.
///
/// The write is not free: it re-serializes the whole config, replaces the file,
/// and moves its modification time, which wakes anything watching it for a
/// change that never happened. The check here is a comment line — `write_atomic`
/// rebuilds the file from the parsed model, so comments do not survive a
/// rewrite, and one that is still there is proof no rewrite happened.
#[tokio::test]
async fn a_scene_profile_command_that_changes_nothing_leaves_the_file_alone() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    send_ok(
        &mut client,
        "set_scene_profile",
        serde_json::json!({ "target": "streaming" }),
    )
    .await;

    // Marked after the daemon's own write, so only a *second* write can remove
    // it.
    const MARKER: &str = "# hand-written comment\n";
    let written = std::fs::read_to_string(&config_path).unwrap();
    std::fs::write(&config_path, format!("{MARKER}{written}")).unwrap();

    // Activating the profile that is already active, and clearing when there
    // is nothing to clear, are both legitimate requests — the caller asked for
    // a state and that state is already reached.
    let result = send_ok(
        &mut client,
        "set_scene_profile",
        serde_json::json!({ "target": "streaming" }),
    )
    .await;
    assert_eq!(result["message"], "scene profile set: streaming");
    assert!(
        std::fs::read_to_string(&config_path)
            .unwrap()
            .starts_with(MARKER),
        "re-activating the active profile rewrote the config file"
    );

    // The command still works: the daemon and its clients agree with the file.
    let snapshot = send_ok(&mut client, "get_snapshot", Value::Null).await;
    assert_eq!(snapshot["active_scene_profile"], "streaming");
    assert!(scene_hidden(&snapshot, "Main"));

    send_ok(&mut client, "clear_scene_profile", Value::Null).await;
    let cleared = std::fs::read_to_string(&config_path).unwrap();
    assert!(
        !cleared.starts_with(MARKER),
        "clearing an active profile is a real change and must be written"
    );

    std::fs::write(&config_path, format!("{MARKER}{cleared}")).unwrap();
    send_ok(&mut client, "clear_scene_profile", Value::Null).await;
    assert!(
        std::fs::read_to_string(&config_path)
            .unwrap()
            .starts_with(MARKER),
        "clearing when nothing is active rewrote the config file"
    );

    let snapshot = send_ok(&mut client, "get_snapshot", Value::Null).await;
    assert_eq!(snapshot["active_scene_profile"], Value::Null);
    assert!(
        scene_hidden(&snapshot, "Utility BG"),
        "and the per-scene baseline is deciding again"
    );
}

#[tokio::test]
async fn deleting_the_active_scene_profile_also_clears_it() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    send_ok(
        &mut client,
        "set_scene_profile",
        serde_json::json!({ "target": "streaming" }),
    )
    .await;

    let result = send_ok(
        &mut client,
        "delete_scene_profile",
        serde_json::json!({ "target": "STREAMING" }),
    )
    .await;
    assert_eq!(result["message"], "scene profile deleted: streaming");
    assert_eq!(
        result["deactivated"], true,
        "the profile that was switched on has to be switched off with it"
    );

    let snapshot = send_ok(&mut client, "get_snapshot", Value::Null).await;
    assert_eq!(snapshot["active_scene_profile"], Value::Null);
    assert_eq!(snapshot["scene_profiles"], serde_json::json!([]));
    assert!(scene_hidden(&snapshot, "Utility BG"), "baseline is back");

    let on_disk = read_config_from_disk(&config_path);
    assert!(on_disk.scene_profiles.is_empty());
    assert!(on_disk.active_scene_profile.is_none());
}

/// The rename the TUI's editor performs, end to end: one command, and the
/// profile keeps the hold it had on the scene list.
///
/// Renaming used to be a save under the new name followed by a delete of the
/// old one, and deleting the active profile switches it off — so renaming the
/// profile in effect quietly stopped hiding anything.
#[tokio::test]
async fn renaming_the_active_scene_profile_keeps_it_active() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    send_ok(
        &mut client,
        "set_scene_profile",
        serde_json::json!({ "target": "streaming" }),
    )
    .await;

    let result = send_ok(
        &mut client,
        "save_scene_profile",
        serde_json::json!({
            "target": "night",
            "hidden": ["Main"],
            "rename_from": "streaming",
        }),
    )
    .await;
    assert_eq!(result["message"], "scene profile saved: night");
    assert_eq!(
        result["created"], false,
        "the entry moved, it was not added"
    );
    assert_eq!(result["renamed"], true);

    let snapshot = send_ok(&mut client, "get_snapshot", Value::Null).await;
    assert_eq!(snapshot["active_scene_profile"], "night");
    assert!(
        scene_hidden(&snapshot, "Main"),
        "the renamed profile still hides what it hid"
    );
    assert!(
        !scene_hidden(&snapshot, "Utility BG"),
        "and the per-scene baseline is still not the one deciding"
    );

    let on_disk = read_config_from_disk(&config_path);
    assert_eq!(on_disk.active_scene_profile, Some("night".to_string()));
    let names: Vec<&str> = on_disk
        .scene_profiles
        .iter()
        .map(|profile| profile.name.as_str())
        .collect();
    assert_eq!(names, vec!["night"], "renaming leaves one profile, not two");
}

/// A rename that lands on a name a *different* profile already answers to is
/// refused. Doing it would replace that profile's hidden list with this one's
/// and then delete the entry being renamed away from — two profiles collapsing
/// into one, with no backup file to get the lost one back from.
#[tokio::test]
async fn renaming_a_scene_profile_onto_an_existing_name_is_refused() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    send_ok(
        &mut client,
        "save_scene_profile",
        serde_json::json!({ "target": "podcast", "hidden": ["Utility BG"] }),
    )
    .await;

    let resp = client
        .send_command(cmd(
            "save_scene_profile",
            serde_json::json!({
                "target": "PODCAST",
                "hidden": ["Main"],
                "rename_from": "streaming",
            }),
        ))
        .await
        .unwrap();
    let (ok, _, code) = extract_response(resp);
    assert!(!ok, "renaming onto an existing name must be refused");
    assert_eq!(code.as_deref(), Some("CONFIG_INVALID"));

    let on_disk = read_config_from_disk(&config_path);
    let podcast = on_disk
        .scene_profiles
        .iter()
        .find(|profile| profile.name == "podcast")
        .expect("the profile that was aimed at is still there");
    assert_eq!(
        podcast.hidden,
        vec!["Utility BG".to_string()],
        "and still hides what it hid"
    );
    assert_eq!(
        on_disk.scene_profiles.len(),
        2,
        "the profile being renamed is still there too"
    );
}

/// Saving over the *same* profile is not a rename, however differently it is
/// spelled, so it neither trips the collision check nor loses the active
/// pointer. A hand-written config can store a name with surrounding
/// whitespace, and the client passes that stored spelling back verbatim.
#[tokio::test]
async fn saving_a_scene_profile_under_its_own_name_is_not_a_rename() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    send_ok(
        &mut client,
        "set_scene_profile",
        serde_json::json!({ "target": "streaming" }),
    )
    .await;

    let result = send_ok(
        &mut client,
        "save_scene_profile",
        serde_json::json!({
            "target": "streaming",
            "hidden": ["Utility BG"],
            "rename_from": "  STREAMING  ",
        }),
    )
    .await;
    assert_eq!(result["created"], false);
    assert_eq!(result["renamed"], false);

    let on_disk = read_config_from_disk(&config_path);
    assert_eq!(on_disk.scene_profiles.len(), 1);
    assert_eq!(
        on_disk.scene_profiles[0].hidden,
        vec!["Utility BG".to_string()]
    );
    assert_eq!(
        on_disk.active_scene_profile,
        Some("streaming".to_string()),
        "the profile that was on is still on"
    );
}

/// A config file that is there but unparseable is left alone rather than
/// replaced with the daemon's startup copy. Unlike `dump-config`, a
/// scene-profile save writes no backup, so overwriting would destroy every
/// hand edit made since the daemon started with nothing to restore from.
#[tokio::test]
async fn a_scene_profile_save_refuses_to_overwrite_an_unreadable_config() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    let hand_edited = format!("{SCENE_PROFILE_CONFIG_YAML}      - \"unterminated\n");
    std::fs::write(&config_path, &hand_edited).unwrap();

    let resp = client
        .send_command(cmd(
            "save_scene_profile",
            serde_json::json!({ "target": "podcast", "hidden": ["Utility BG"] }),
        ))
        .await
        .unwrap();
    let (ok, _, code) = extract_response(resp);
    assert!(!ok, "the save must not proceed onto a file it cannot read");
    assert_eq!(code.as_deref(), Some("CONFIG_INVALID"));

    assert_eq!(
        std::fs::read_to_string(&config_path).unwrap(),
        hand_edited,
        "the file is byte-for-byte what the user left"
    );
}

#[tokio::test]
async fn set_scene_profile_for_an_unknown_name_returns_config_invalid() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    let resp = client
        .send_command(cmd(
            "set_scene_profile",
            serde_json::json!({ "target": "does-not-exist" }),
        ))
        .await
        .unwrap();
    let (ok, _, code) = extract_response(resp);
    assert!(!ok);
    assert_eq!(code.as_deref(), Some("CONFIG_INVALID"));

    assert!(
        read_config_from_disk(&config_path)
            .active_scene_profile
            .is_none(),
        "a rejected edit must leave the file exactly as it was"
    );
}

#[tokio::test]
async fn save_scene_profile_rejects_an_oversized_hidden_list() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    // One past the hidden-scene cap the save path enforces.
    let hidden: Vec<String> = (0..=MAX_HIDDEN_SCENES_PER_PROFILE)
        .map(|index| format!("Scene {index}"))
        .collect();

    let resp = client
        .send_command(cmd(
            "save_scene_profile",
            serde_json::json!({ "target": "too-big", "hidden": hidden }),
        ))
        .await
        .unwrap();
    let (ok, _, code) = extract_response(resp);
    assert!(!ok);
    assert_eq!(code.as_deref(), Some("COMMAND_PARSE_ERROR"));

    assert_eq!(
        read_config_from_disk(&config_path).scene_profiles.len(),
        1,
        "a malformed payload must not reach the file"
    );
}

#[tokio::test]
async fn a_scene_profile_survives_dump_config() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("config.yml");
    std::fs::write(
        &config_path,
        SCENE_PROFILE_CONFIG_YAML.replace(
            "scene_profiles:",
            "active_scene_profile: streaming\nscene_profiles:",
        ),
    )
    .unwrap();

    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    let mut cfg = config_for(fake_obs.addr);
    cfg.connection.request_timeout_ms = 500;
    let obs_client = connect_to(&cfg).await.client;

    let daemon = TestDaemon::new(&dir)
        .config(cfg)
        .config_path(&config_path)
        .obs_client(obs_client)
        .seed(ObsSnapshot {
            connected: true,
            ..ObsSnapshot::default()
        })
        .start()
        .await;
    let mut client = daemon.client().await;

    send_ok(&mut client, "dump_config", Value::Null).await;

    // A dump rewrites the whole file from what OBS reports; scene profiles are
    // not something OBS knows about, so they have to ride through untouched.
    let on_disk = read_config_from_disk(&config_path);
    assert_eq!(on_disk.active_scene_profile, Some("streaming".to_string()));
    assert_eq!(on_disk.scene_profiles.len(), 1);
    assert_eq!(on_disk.scene_profiles[0].hidden, vec!["Main".to_string()]);
    assert!(
        on_disk.scenes.iter().any(|scene| scene.name == "BRB"),
        "the dump still recorded what OBS has"
    );
}

#[tokio::test]
async fn reload_config_picks_up_a_hand_edited_scene_profile() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    // Spelled in a different case than the profile it names, because a user
    // editing the file by hand is not required to match it exactly.
    std::fs::write(
        &config_path,
        format!("{SCENE_PROFILE_CONFIG_YAML}active_scene_profile: \"STREAMING\"\n"),
    )
    .unwrap();

    send_ok(&mut client, "reload_config", Value::Null).await;

    let snapshot = send_ok(&mut client, "get_snapshot", Value::Null).await;
    assert_eq!(
        snapshot["active_scene_profile"], "streaming",
        "the snapshot advertises the spelling the profile is stored under"
    );
    assert!(scene_hidden(&snapshot, "Main"));
    assert!(!scene_hidden(&snapshot, "Utility BG"));
}
