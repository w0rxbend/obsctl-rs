//! Scene profiles end to end: fake OBS, real supervisor, real refresh.

use std::path::PathBuf;

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::ipc::protocol::{ServerMessage, TOPIC_STATE, Topic};
use obsctl_rs::ipc::unix_client::IpcClient;

use crate::scene_profiles::commands::read_config_from_disk;
use crate::support::daemon::{TestDaemon, TestDaemonHandle};
use crate::support::fake_obs_server::{FakeObsAuth, PreparedResponse, spawn_fake_obs};
use crate::support::ipc::{next_event_with_timeout, next_state_event_matching, send_ok};
use crate::support::snapshots::visible_scenes;

// ── scene profiles, end to end ──────────────────────────────────────────────
//
// The tests above check one command at a time against a seeded snapshot. These
// check the sentence the feature exists to make true: *build a scene profile,
// switch it on, and the scene list is the scenes you chose*. So the scene list
// here is the one a real OBS reported over a real websocket handshake (the
// fake OBS server), the config is a real file the daemon rewrites, and every
// assertion is on the content of a snapshot that arrived on the `state` topic
// — not on the fact that a broadcast happened.

/// Six scenes: three a viewer is meant to see and three that only exist to be
/// nested inside the others. Two of the three utility scenes are hidden by the
/// baseline `scenes[].hidden` flags, so a profile switching off is visibly
/// different from no filtering at all.
const END_TO_END_SCENES: &[&str] = &[
    "Main",
    "Talking Head",
    "BRB",
    "Utility BG",
    "Overlay Src",
    "Lower Third",
];

/// The config file the end-to-end tests start from: no scene profiles at all,
/// which is where a user who has never used the feature starts.
fn end_to_end_config_yaml(obs_port: u16) -> String {
    format!(
        r#"version: 1
connection:
  host: "127.0.0.1"
  port: {obs_port}
  password_env: ""
  request_timeout_ms: 2000
scenes:
  - name: "Main"
  - name: "Talking Head"
  - name: "BRB"
  - name: "Utility BG"
    hidden: true
  - name: "Overlay Src"
    hidden: true
  - name: "Lower Third"
scene_profiles: []
"#
    )
}

/// A running daemon, its fake OBS, its config file, and two clients: one that
/// sends commands and one that subscribed to `state` before anything happened.
struct SceneProfileWorld {
    commands: IpcClient,
    /// Subscribed to `state` at startup, so no broadcast a test causes can be
    /// missed. Its first event is the snapshot pushed on subscribe.
    state: IpcClient,
    config_path: PathBuf,
    daemon: TestDaemonHandle,
    fake_obs: crate::support::fake_obs_server::FakeObsHandle,
}

impl SceneProfileWorld {
    /// Stop the daemon and the fake OBS. Both handles are explicit, so a test
    /// never has to wait out a timer to know they are gone.
    fn close(self) {
        let _ = self.daemon.shutdown.send(true);
        self.fake_obs.shutdown();
    }
}

/// Start a daemon whose scene list comes from OBS: fake OBS first (so its
/// scene list is in place before anything connects), then the config file,
/// then the daemon and its supervisor.
async fn start_end_to_end_world(dir: &TempDir) -> SceneProfileWorld {
    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    fake_obs
        .set_response(
            "GetSceneList",
            PreparedResponse::success(serde_json::json!({
                "currentProgramSceneName": "Main",
                "scenes": END_TO_END_SCENES
                    .iter()
                    .enumerate()
                    .map(|(index, name)| serde_json::json!({
                        "sceneName": name,
                        "sceneIndex": index,
                    }))
                    .collect::<Vec<_>>(),
            })),
        )
        .await;

    let config_path = dir.path().join("config.yml");
    std::fs::write(&config_path, end_to_end_config_yaml(fake_obs.addr.port())).unwrap();
    // The daemon starts from the file it will later rewrite, exactly as it
    // does in production: `edit_config_file` rebuilds every write from what is
    // on disk, so an in-memory config that disagreed with the file would be
    // silently discarded at the first save.
    let daemon = TestDaemon::new(dir)
        .config_file(&config_path)
        .with_supervisor()
        .start()
        .await;

    let commands = daemon.client().await;
    let mut state = daemon.client().await;
    state.subscribe(&[TOPIC_STATE]).await.unwrap();

    SceneProfileWorld {
        commands,
        state,
        config_path,
        daemon,
        fake_obs,
    }
}

/// Wait until the supervisor's first refresh has landed, i.e. until a snapshot
/// carrying every scene OBS reports has been broadcast. Event-driven: the
/// client is already subscribed, so this reads what arrives rather than
/// polling for it.
async fn await_obs_scene_list(client: &mut IpcClient) -> Value {
    next_state_event_matching(client, "every scene the fake OBS reports", |data| {
        let Some(scenes) = data["scenes"].as_array() else {
            return false;
        };
        END_TO_END_SCENES
            .iter()
            .all(|wanted| scenes.iter().any(|scene| scene["name"] == *wanted))
    })
    .await
}

/// Wait for the snapshot in which `profile` is the active scene profile
/// (`None` for "no profile at all") and return what it says is visible.
async fn await_visible_under(
    client: &mut IpcClient,
    profile: Option<&str>,
) -> (Value, Vec<String>) {
    let expected = profile.map_or(Value::Null, |name| Value::String(name.to_string()));
    let description = match profile {
        Some(name) => format!("the scene profile `{name}` switched on"),
        None => "no scene profile switched on".to_string(),
    };
    let snapshot = next_state_event_matching(client, &description, |data| {
        data["active_scene_profile"] == expected
    })
    .await;
    let visible = visible_scenes(&snapshot);
    (snapshot, visible)
}

/// The two commands the TUI sends when the user builds a profile in the editor
/// and presses Enter: save it, then — because it is new — switch it on. See
/// `src/tui/daemon.rs::save_and_maybe_activate_scene_profile`.
async fn create_and_activate(client: &mut IpcClient, name: &str, hidden: &[&str]) {
    let saved = send_ok(
        client,
        "save_scene_profile",
        serde_json::json!({ "target": name, "hidden": hidden }),
    )
    .await;
    assert_eq!(
        saved["created"], true,
        "a name the config does not have yet must come back as a creation, \
         because that is the only thing that tells the TUI to switch it on"
    );
    send_ok(
        client,
        "set_scene_profile",
        serde_json::json!({ "target": name }),
    )
    .await;
}

/// The user's own sentence: make a profile, switch it on, and see only the
/// scenes it did not hide.
#[tokio::test]
async fn a_scene_profile_switched_on_leaves_exactly_its_unhidden_scenes_visible() {
    let dir = TempDir::new().unwrap();
    let mut world = start_end_to_end_world(&dir).await;

    let before = await_obs_scene_list(&mut world.state).await;
    assert_eq!(
        visible_scenes(&before),
        vec![
            "Main".to_string(),
            "Talking Head".to_string(),
            "BRB".to_string(),
            "Lower Third".to_string(),
        ],
        "before any profile exists, the per-scene `hidden` flags are what decides"
    );

    create_and_activate(
        &mut world.commands,
        "streaming",
        &["BRB", "Utility BG", "Overlay Src", "Lower Third"],
    )
    .await;

    let (snapshot, visible) = await_visible_under(&mut world.state, Some("streaming")).await;
    assert_eq!(
        visible,
        vec!["Main".to_string(), "Talking Head".to_string()],
        "the list the user is looking at is now exactly the scenes the profile left alone"
    );
    assert_eq!(
        snapshot["scene_profiles"]
            .as_array()
            .expect("the snapshot advertises the profiles")
            .len(),
        1
    );

    // And it is durable: a restart reads this back rather than the baseline.
    let on_disk = read_config_from_disk(&world.config_path);
    assert_eq!(on_disk.active_scene_profile, Some("streaming".to_string()));
    assert_eq!(
        on_disk.scene_profiles[0].hidden,
        vec![
            "BRB".to_string(),
            "Utility BG".to_string(),
            "Overlay Src".to_string(),
            "Lower Third".to_string(),
        ]
    );

    world.close();
}

/// Switching profiles is not "hide some more": the second profile's list
/// replaces the first one's, so a scene the old profile hid comes back and a
/// scene it showed goes away.
#[tokio::test]
async fn switching_scene_profiles_swaps_which_scenes_are_hidden() {
    let dir = TempDir::new().unwrap();
    let mut world = start_end_to_end_world(&dir).await;
    await_obs_scene_list(&mut world.state).await;

    create_and_activate(
        &mut world.commands,
        "streaming",
        &["BRB", "Utility BG", "Overlay Src", "Lower Third"],
    )
    .await;
    let (_, streaming) = await_visible_under(&mut world.state, Some("streaming")).await;
    assert_eq!(
        streaming,
        vec!["Main".to_string(), "Talking Head".to_string()]
    );

    // Saving a second profile does not switch it on — that is what `a` in the
    // picker and `P` on the dashboard are for — so the switch is its own step.
    send_ok(
        &mut world.commands,
        "save_scene_profile",
        serde_json::json!({
            "target": "break",
            "hidden": ["Main", "Talking Head", "Utility BG", "Overlay Src"],
        }),
    )
    .await;
    send_ok(
        &mut world.commands,
        "set_scene_profile",
        serde_json::json!({ "target": "break" }),
    )
    .await;

    let (_, on_break) = await_visible_under(&mut world.state, Some("break")).await;
    assert_eq!(
        on_break,
        vec!["BRB".to_string(), "Lower Third".to_string()],
        "the second profile's list replaces the first one's rather than adding to it"
    );
    for revealed in &on_break {
        assert!(
            !streaming.contains(revealed),
            "`{revealed}` was hidden a moment ago and is the proof the sets swapped"
        );
    }

    world.close();
}

/// Switching off is not the same as switching to a profile that hides nothing:
/// the per-scene `hidden` flags start deciding again, so the two scenes the
/// config marks hidden go back to being hidden.
#[tokio::test]
async fn clearing_the_scene_profile_puts_the_per_scene_baseline_back() {
    let dir = TempDir::new().unwrap();
    let mut world = start_end_to_end_world(&dir).await;
    await_obs_scene_list(&mut world.state).await;

    // This profile hides a scene the baseline shows and shows two the baseline
    // hides, so neither state can be mistaken for the other.
    create_and_activate(&mut world.commands, "everything-but-main", &["Main"]).await;
    let (_, under_profile) =
        await_visible_under(&mut world.state, Some("everything-but-main")).await;
    assert_eq!(
        under_profile,
        vec![
            "Talking Head".to_string(),
            "BRB".to_string(),
            "Utility BG".to_string(),
            "Overlay Src".to_string(),
            "Lower Third".to_string(),
        ],
        "an active profile replaces the per-scene flags, so it can reveal a scene too"
    );

    send_ok(&mut world.commands, "clear_scene_profile", Value::Null).await;

    let (snapshot, baseline) = await_visible_under(&mut world.state, None).await;
    assert_eq!(
        baseline,
        vec![
            "Main".to_string(),
            "Talking Head".to_string(),
            "BRB".to_string(),
            "Lower Third".to_string(),
        ],
        "with nothing switched on, `scenes[].hidden` is the answer again"
    );
    assert_eq!(
        snapshot["scene_profiles"]
            .as_array()
            .expect("the profiles are still listed")
            .len(),
        1,
        "switching off must not throw the profile away"
    );
    assert!(
        read_config_from_disk(&world.config_path)
            .active_scene_profile
            .is_none()
    );

    world.close();
}

/// A TUI started *after* the profile was switched on gets the filtered list in
/// the snapshot pushed on subscribe. Without this the feature would look like
/// it worked until the next restart.
#[tokio::test]
async fn a_client_that_connects_later_is_pushed_the_filtered_scene_list() {
    let dir = TempDir::new().unwrap();
    let mut world = start_end_to_end_world(&dir).await;
    await_obs_scene_list(&mut world.state).await;

    create_and_activate(
        &mut world.commands,
        "streaming",
        &["BRB", "Utility BG", "Overlay Src", "Lower Third"],
    )
    .await;
    await_visible_under(&mut world.state, Some("streaming")).await;

    let mut latecomer = world.daemon.client().await;
    latecomer.subscribe(&[TOPIC_STATE]).await.unwrap();

    // The *first* event, deliberately: this is the initial push, not a change
    // broadcast, and it is the only state a freshly started TUI has to draw
    // from until something in OBS moves.
    let initial = match next_event_with_timeout(&mut latecomer).await {
        ServerMessage::Event { topic, data } => {
            assert_eq!(topic, Topic::State);
            data
        }
        other => panic!("expected the snapshot pushed on subscribe, got {other:?}"),
    };
    assert_eq!(initial["active_scene_profile"], "streaming");
    assert_eq!(
        visible_scenes(&initial),
        vec!["Main".to_string(), "Talking Head".to_string()],
        "the snapshot pushed on subscribe is already filtered"
    );

    world.close();
}
