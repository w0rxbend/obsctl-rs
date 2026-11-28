//! How OBS events reach the snapshot and each IPC topic.

use std::time::Duration;

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::ipc::protocol::{TOPIC_EVENTS, TOPIC_LOGS, TOPIC_STATE};
use obsctl_rs::ipc::unix_client::IpcClient;

use crate::support::daemon::{TestDaemon, TestDaemonHandle};
use crate::support::fake_obs_server::{
    FakeObsAuth, FakeObsHandle, PreparedResponse, spawn_fake_obs,
};
use crate::support::ipc::{
    drain_logs_until_marker, expect_obs_event, next_state_event_matching, publish_log_marker,
};
use crate::support::obs::config_for;

fn assert_logs_do_not_receive_obs_payloads(logs: &[Value], forbidden_types: &[&str]) {
    for data in logs {
        let payload_type = data.get("type").and_then(Value::as_str);
        assert!(
            !forbidden_types.contains(&payload_type.unwrap_or_default()),
            "logs-only subscriber received OBS event payload: {data}"
        );
    }
}

fn assert_logs_do_not_contain_text(logs: &[Value], forbidden: &str) {
    for data in logs {
        assert!(
            !data.to_string().contains(forbidden),
            "logs subscriber received forbidden payload text `{forbidden}`: {data}"
        );
    }
}

/// A scene change that arrives while a full refresh is in flight must not be
/// left overwritten by that refresh.
///
/// A full refresh is a dozen-plus obs-websocket round-trips, and it builds its
/// result from replies gathered across all of them. An event applied part-way
/// through is therefore not represented in it, and publishing it reverts that
/// event. Holding the store's write lock makes the swap atomic; it does not
/// make the data current, which is what two comments in the daemon used to
/// claim.
///
/// Holding `GetInputList` at a gate puts a window in the middle of the
/// refresh — after the current scene has been read, before the refresh
/// completes — and the scene change is emitted into it. The fake delivers that
/// event right after the held reply, before the refresh's next reply.
#[tokio::test]
async fn a_scene_change_during_a_refresh_is_not_left_reverted() {
    let mut fake_obs = spawn_fake_obs(FakeObsAuth::None).await;

    let mut cfg = config_for(fake_obs.addr);
    cfg.connection.request_timeout_ms = 4000;

    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(cfg)
        .with_supervisor()
        .start()
        .await;
    daemon.wait_for_obs_connected().await;

    // The next refresh stalls here, part-way through, after the scene list
    // and current scene have been read.
    let empty_inputs = PreparedResponse::success(serde_json::json!({ "inputs": [] }));
    let (held_inputs, gate) = empty_inputs.clone().gated();
    fake_obs.set_response("GetInputList", held_inputs).await;
    fake_obs
        .set_response(
            "GetSceneList",
            PreparedResponse::success(serde_json::json!({
                "currentProgramSceneName": "Main",
                "scenes": [
                    { "sceneName": "Main", "sceneIndex": 0 },
                    { "sceneName": "Live", "sceneIndex": 1 }
                ]
            })),
        )
        .await;

    // Start a full refresh. `SceneCreated` is one of the events the supervisor
    // answers with a complete re-fetch.
    fake_obs.forget_requests();
    fake_obs.emit_event("SceneCreated", serde_json::json!({ "sceneName": "Live" }));
    fake_obs
        .wait_for_request("GetInputList", Duration::from_secs(5))
        .await;

    // OBS switches scene mid-refresh. The in-flight fetch already read "Main"
    // and knows nothing about this. The re-fetch, if any, is not held.
    fake_obs
        .set_response(
            "GetCurrentProgramScene",
            PreparedResponse::success(serde_json::json!({
                "currentProgramSceneName": "Live"
            })),
        )
        .await;
    fake_obs.set_response("GetInputList", empty_inputs).await;
    fake_obs.emit_event(
        "CurrentProgramSceneChanged",
        serde_json::json!({ "sceneName": "Live" }),
    );
    gate.release();

    // The stale refresh lands and reverts the scene to "Main" — unavoidable,
    // its data predates the event. What must not happen is that it stays that
    // way: the daemon should notice it was overtaken and fetch again.
    //
    // Both halves of the condition matter. "Live" as the current scene alone
    // is also true for a moment right after the event and before the stale
    // refresh overwrites it, so it would pass without the fix; "Live" present
    // in the scene list proves a refresh has since completed. Only the
    // re-fetch produces both at once.
    daemon
        .wait_for_snapshot(
            "the overtaken refresh corrected to Live, with Live in the scene list",
            |snap| {
                snap.scenes.iter().any(|scene| scene.name == "Live")
                    && snap.current_scene.as_deref() == Some("Live")
            },
        )
        .await;

    daemon.shutdown.send(true).unwrap();
    fake_obs.shutdown();
}

/// A daemon connected to a fake OBS through its real supervisor, with one
/// client subscribed to each topic.
struct RoutingWorld {
    fake_obs: FakeObsHandle,
    daemon: TestDaemonHandle,
    events: IpcClient,
    state: IpcClient,
    logs: IpcClient,
}

impl RoutingWorld {
    async fn start(dir: &TempDir) -> Self {
        let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
        let mut cfg = config_for(fake_obs.addr);
        cfg.connection.request_timeout_ms = 500;
        let daemon = TestDaemon::new(dir)
            .config(cfg)
            .with_supervisor()
            .start()
            .await;
        daemon.wait_for_obs_connected().await;

        let mut events = daemon.client().await;
        events.subscribe(&[TOPIC_EVENTS]).await.unwrap();
        let mut state = daemon.client().await;
        state.subscribe(&[TOPIC_STATE]).await.unwrap();
        let mut logs = daemon.client().await;
        logs.subscribe(&[TOPIC_LOGS]).await.unwrap();
        Self {
            fake_obs,
            daemon,
            events,
            state,
            logs,
        }
    }

    fn emit(&self, event_type: &str, data: Value) {
        self.fake_obs.emit_event(event_type, data);
    }

    /// The next `state` broadcast that satisfies `matches`.
    async fn state_where(&mut self, description: &str, matches: impl Fn(&Value) -> bool) -> Value {
        next_state_event_matching(&mut self.state, description, matches).await
    }

    /// Every log event published before `marker`.
    async fn logs_before_marker(&mut self, marker: &str) -> Vec<Value> {
        publish_log_marker(&self.daemon.hub, marker);
        drain_logs_until_marker(&mut self.logs, marker).await
    }

    fn close(self) {
        let _ = self.daemon.shutdown.send(true);
        self.fake_obs.shutdown();
    }
}

fn input<'a>(state: &'a Value, name: &str) -> Option<&'a Value> {
    state["audio_inputs"]
        .as_array()
        .expect("audio_inputs array")
        .iter()
        .find(|input| input["name"] == name)
}

#[tokio::test]
async fn a_scene_change_reaches_events_and_state() {
    let dir = TempDir::new().unwrap();
    let mut world = RoutingWorld::start(&dir).await;

    world.emit(
        "CurrentProgramSceneChanged",
        serde_json::json!({ "sceneName": "BRB" }),
    );

    expect_obs_event(
        &mut world.events,
        serde_json::json!({ "type": "CurrentProgramSceneChanged", "scene_name": "BRB" }),
    )
    .await;
    let state = world
        .state_where("current_scene updated to BRB", |data| {
            data["current_scene"] == "BRB"
        })
        .await;
    assert_eq!(state["current_scene"], "BRB");
    world.close();
}

#[tokio::test]
async fn a_mute_change_reaches_events_and_state() {
    let dir = TempDir::new().unwrap();
    let mut world = RoutingWorld::start(&dir).await;

    world.emit(
        "InputMuteStateChanged",
        serde_json::json!({ "inputName": "Mic", "inputMuted": true }),
    );

    expect_obs_event(
        &mut world.events,
        serde_json::json!({ "type": "InputMuteStateChanged", "input_name": "Mic", "muted": true }),
    )
    .await;
    let state = world
        .state_where("Mic input muted", |data| {
            input(data, "Mic").is_some_and(|mic| mic["muted"] == true)
        })
        .await;
    assert_eq!(input(&state, "Mic").unwrap()["muted"], true);
    world.close();
}

#[tokio::test]
async fn a_created_scene_refreshes_the_scene_list() {
    let dir = TempDir::new().unwrap();
    let mut world = RoutingWorld::start(&dir).await;
    world
        .fake_obs
        .set_response(
            "GetSceneList",
            PreparedResponse::success(serde_json::json!({
                "currentProgramSceneName": "BRB",
                "scenes": [
                    { "sceneName": "Main", "sceneIndex": 0 },
                    { "sceneName": "BRB", "sceneIndex": 1 },
                    { "sceneName": "Interview", "sceneIndex": 2 }
                ]
            })),
        )
        .await;
    world
        .fake_obs
        .set_response(
            "GetCurrentProgramScene",
            PreparedResponse::success(serde_json::json!({ "currentProgramSceneName": "BRB" })),
        )
        .await;

    world.emit(
        "SceneCreated",
        serde_json::json!({ "sceneName": "Interview" }),
    );

    expect_obs_event(
        &mut world.events,
        serde_json::json!({ "type": "SceneListChanged" }),
    )
    .await;
    let state = world
        .state_where("scene list mutation broadcast", |data| {
            data["connected"] == true
                && data["current_scene"] == "BRB"
                && data["scenes"]
                    .as_array()
                    .is_some_and(|scenes| scenes.iter().any(|scene| scene["name"] == "Interview"))
        })
        .await;
    assert_eq!(state["current_scene"], "BRB");
    world.close();
}

#[tokio::test]
async fn a_created_input_is_added() {
    let dir = TempDir::new().unwrap();
    let mut world = RoutingWorld::start(&dir).await;

    world.emit(
        "InputCreated",
        serde_json::json!({ "inputName": "Browser Audio" }),
    );

    expect_obs_event(
        &mut world.events,
        serde_json::json!({ "type": "InputCreated", "input_name": "Browser Audio" }),
    )
    .await;
    let state = world
        .state_where("Browser Audio input created", |data| {
            input(data, "Browser Audio").is_some()
        })
        .await;
    assert!(input(&state, "Browser Audio").is_some());
    world.close();
}

#[tokio::test]
async fn a_volume_change_sets_all_three_level_fields() {
    let dir = TempDir::new().unwrap();
    let mut world = RoutingWorld::start(&dir).await;

    world.emit(
        "InputVolumeChanged",
        serde_json::json!({ "inputName": "Mic", "inputVolumeMul": 0.42, "inputVolumeDb": -7.5 }),
    );

    expect_obs_event(
        &mut world.events,
        serde_json::json!({
            "type": "InputVolumeChanged",
            "input_name": "Mic",
            "volume_mul": 0.42,
            "volume_db": -7.5
        }),
    )
    .await;
    let state = world
        .state_where("Mic volume updated", |data| {
            input(data, "Mic").is_some_and(|mic| mic["volume_mul"] == 0.42)
        })
        .await;
    let mic = input(&state, "Mic").unwrap();
    assert_eq!(mic["volume_mul"], 0.42);
    assert_eq!(
        mic["volume_db"], -7.5,
        "OBS's own dB is kept, not recomputed"
    );
    assert_eq!(mic["volume_percent"], 65);
    world.close();
}

#[tokio::test]
async fn a_removed_input_is_dropped() {
    let dir = TempDir::new().unwrap();
    let mut world = RoutingWorld::start(&dir).await;

    world.emit(
        "InputRemoved",
        serde_json::json!({ "inputName": "Desktop" }),
    );

    expect_obs_event(
        &mut world.events,
        serde_json::json!({ "type": "InputRemoved", "input_name": "Desktop" }),
    )
    .await;
    let state = world
        .state_where("Desktop input removed", |data| {
            input(data, "Desktop").is_none()
        })
        .await;
    assert!(input(&state, "Desktop").is_none());
    world.close();
}

#[tokio::test]
async fn logs_subscribers_receive_no_obs_payloads() {
    let dir = TempDir::new().unwrap();
    let mut world = RoutingWorld::start(&dir).await;
    let events = [
        (
            "CurrentProgramSceneChanged",
            serde_json::json!({ "sceneName": "BRB" }),
            serde_json::json!({ "type": "CurrentProgramSceneChanged", "scene_name": "BRB" }),
        ),
        (
            "InputMuteStateChanged",
            serde_json::json!({ "inputName": "Mic", "inputMuted": true }),
            serde_json::json!({ "type": "InputMuteStateChanged", "input_name": "Mic", "muted": true }),
        ),
        (
            "SceneCreated",
            serde_json::json!({ "sceneName": "Interview" }),
            serde_json::json!({ "type": "SceneListChanged" }),
        ),
        (
            "InputCreated",
            serde_json::json!({ "inputName": "Browser Audio" }),
            serde_json::json!({ "type": "InputCreated", "input_name": "Browser Audio" }),
        ),
        (
            "InputVolumeChanged",
            serde_json::json!({ "inputName": "Mic", "inputVolumeMul": 0.42, "inputVolumeDb": -7.5 }),
            serde_json::json!({
                "type": "InputVolumeChanged",
                "input_name": "Mic",
                "volume_mul": 0.42,
                "volume_db": -7.5
            }),
        ),
        (
            "InputRemoved",
            serde_json::json!({ "inputName": "Desktop" }),
            serde_json::json!({ "type": "InputRemoved", "input_name": "Desktop" }),
        ),
    ];
    for (event_type, data, forwarded) in events {
        world.emit(event_type, data);
        // Waiting for each forwarded event keeps the marker below after all six.
        expect_obs_event(&mut world.events, forwarded).await;
    }

    let logs = world
        .logs_before_marker("obs-event-routing-known-events-complete")
        .await;
    assert_logs_do_not_receive_obs_payloads(
        &logs,
        &[
            "CurrentProgramSceneChanged",
            "InputMuteStateChanged",
            "SceneListChanged",
            "InputCreated",
            "InputVolumeChanged",
            "InputRemoved",
        ],
    );
    world.close();
}

#[tokio::test]
async fn an_unknown_event_is_neither_forwarded_nor_applied() {
    let dir = TempDir::new().unwrap();
    let mut world = RoutingWorld::start(&dir).await;
    let before = world.daemon.state.snapshot().await;

    world.emit(
        "VendorSpecificEvent",
        serde_json::json!({
            "sceneName": "SHOULD_NOT_APPEAR",
            "inputName": "SHOULD_NOT_APPEAR",
            "inputMuted": false
        }),
    );
    // Events are applied in the order OBS sent them, so once this later,
    // known event shows up, the unknown one has been dealt with.
    world.emit(
        "InputMuteStateChanged",
        serde_json::json!({ "inputName": "Mic", "inputMuted": true }),
    );

    expect_obs_event(
        &mut world.events,
        serde_json::json!({ "type": "InputMuteStateChanged", "input_name": "Mic", "muted": true }),
    )
    .await;
    let after = world
        .daemon
        .wait_for_snapshot("Mic muted", |snap| {
            snap.audio_inputs
                .iter()
                .any(|input| input.name == "Mic" && input.muted == Some(true))
        })
        .await;
    assert!(
        !serde_json::to_string(&after)
            .unwrap()
            .contains("SHOULD_NOT_APPEAR"),
        "the unknown event left a trace in the snapshot"
    );
    assert_eq!(after.current_scene, before.current_scene);
    let logs = world
        .logs_before_marker("obs-event-routing-unknown-event-complete")
        .await;
    assert_logs_do_not_contain_text(&logs, "VendorSpecificEvent");
    world.close();
}
