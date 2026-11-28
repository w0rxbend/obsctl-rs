//! How OBS events reach the snapshot and each IPC topic.

use std::time::Duration;

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::ipc::protocol::{TOPIC_EVENTS, TOPIC_LOGS, TOPIC_STATE};

use crate::support::daemon::TestDaemon;
use crate::support::fake_obs_server::{FakeObsAuth, PreparedResponse, spawn_fake_obs};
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

#[tokio::test]
async fn obs_supervisor_publishes_obs_events_only_to_events_subscribers() {
    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;

    let mut cfg = config_for(fake_obs.addr);
    cfg.connection.request_timeout_ms = 500;

    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(cfg)
        .with_supervisor()
        .start()
        .await;
    let state = &daemon.state;
    daemon.wait_for_obs_connected().await;

    let mut events_client = daemon.client().await;
    events_client.subscribe(&[TOPIC_EVENTS]).await.unwrap();
    let mut state_client = daemon.client().await;
    state_client.subscribe(&[TOPIC_STATE]).await.unwrap();
    let mut logs_client = daemon.client().await;
    logs_client.subscribe(&[TOPIC_LOGS]).await.unwrap();

    fake_obs.emit_event(
        "CurrentProgramSceneChanged",
        serde_json::json!({ "sceneName": "BRB" }),
    );

    expect_obs_event(
        &mut events_client,
        serde_json::json!({
            "type": "CurrentProgramSceneChanged",
            "scene_name": "BRB"
        }),
    )
    .await;

    let scene_state =
        next_state_event_matching(&mut state_client, "current_scene updated to BRB", |data| {
            data["current_scene"] == "BRB"
        })
        .await;
    assert_eq!(scene_state["current_scene"], "BRB");

    fake_obs.emit_event(
        "InputMuteStateChanged",
        serde_json::json!({ "inputName": "Mic", "inputMuted": true }),
    );

    expect_obs_event(
        &mut events_client,
        serde_json::json!({
            "type": "InputMuteStateChanged",
            "input_name": "Mic",
            "muted": true
        }),
    )
    .await;

    let muted_state = next_state_event_matching(&mut state_client, "Mic input muted", |data| {
        data["audio_inputs"].as_array().is_some_and(|inputs| {
            inputs
                .iter()
                .any(|input| input["name"] == "Mic" && input["muted"] == true)
        })
    })
    .await;
    let mic = muted_state["audio_inputs"]
        .as_array()
        .expect("audio_inputs array")
        .iter()
        .find(|input| input["name"] == "Mic")
        .expect("Mic input");
    assert_eq!(mic["muted"], true);

    fake_obs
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
    fake_obs
        .set_response(
            "GetCurrentProgramScene",
            PreparedResponse::success(serde_json::json!({
                "currentProgramSceneName": "BRB"
            })),
        )
        .await;
    fake_obs.emit_event(
        "SceneCreated",
        serde_json::json!({ "sceneName": "Interview" }),
    );

    expect_obs_event(
        &mut events_client,
        serde_json::json!({
            "type": "SceneListChanged"
        }),
    )
    .await;

    let scene_list_state =
        next_state_event_matching(&mut state_client, "scene list mutation broadcast", |data| {
            data["connected"] == true
                && data["current_scene"] == "BRB"
                && data["scenes"]
                    .as_array()
                    .is_some_and(|scenes| scenes.iter().any(|scene| scene["name"] == "Interview"))
        })
        .await;
    assert_eq!(scene_list_state["current_scene"], "BRB");
    assert!(
        scene_list_state["scenes"]
            .as_array()
            .expect("scenes array")
            .iter()
            .any(|scene| scene["name"] == "Interview")
    );

    fake_obs.emit_event(
        "InputCreated",
        serde_json::json!({ "inputName": "Browser Audio" }),
    );

    expect_obs_event(
        &mut events_client,
        serde_json::json!({
            "type": "InputCreated",
            "input_name": "Browser Audio"
        }),
    )
    .await;

    let input_created_state =
        next_state_event_matching(&mut state_client, "Browser Audio input created", |data| {
            data["audio_inputs"]
                .as_array()
                .is_some_and(|inputs| inputs.iter().any(|input| input["name"] == "Browser Audio"))
        })
        .await;
    assert!(
        input_created_state["audio_inputs"]
            .as_array()
            .expect("audio_inputs array")
            .iter()
            .any(|input| input["name"] == "Browser Audio")
    );

    fake_obs.emit_event(
        "InputVolumeChanged",
        serde_json::json!({
            "inputName": "Browser Audio",
            "inputVolumeMul": 0.42,
            "inputVolumeDb": -7.5
        }),
    );

    expect_obs_event(
        &mut events_client,
        serde_json::json!({
            "type": "InputVolumeChanged",
            "input_name": "Browser Audio",
            "volume_mul": 0.42,
            "volume_db": -7.5
        }),
    )
    .await;

    let volume_state =
        next_state_event_matching(&mut state_client, "Browser Audio volume updated", |data| {
            data["audio_inputs"].as_array().is_some_and(|inputs| {
                inputs.iter().any(|input| {
                    input["name"] == "Browser Audio"
                        && input["volume_mul"] == 0.42
                        && input["volume_db"] == -7.5
                        && input["volume_percent"] == 65
                })
            })
        })
        .await;
    let browser = volume_state["audio_inputs"]
        .as_array()
        .expect("audio_inputs array")
        .iter()
        .find(|input| input["name"] == "Browser Audio")
        .expect("Browser Audio input");
    assert_eq!(browser["volume_mul"], 0.42);
    assert_eq!(browser["volume_db"], -7.5);
    assert_eq!(browser["volume_percent"], 65);

    fake_obs.emit_event(
        "InputRemoved",
        serde_json::json!({ "inputName": "Browser Audio" }),
    );

    expect_obs_event(
        &mut events_client,
        serde_json::json!({
            "type": "InputRemoved",
            "input_name": "Browser Audio"
        }),
    )
    .await;

    let input_removed_state =
        next_state_event_matching(&mut state_client, "Browser Audio input removed", |data| {
            data["audio_inputs"]
                .as_array()
                .is_some_and(|inputs| inputs.iter().all(|input| input["name"] != "Browser Audio"))
        })
        .await;
    assert!(
        input_removed_state["audio_inputs"]
            .as_array()
            .expect("audio_inputs array")
            .iter()
            .all(|input| input["name"] != "Browser Audio")
    );

    let known_events_log_marker = "obs-event-routing-known-events-complete";
    publish_log_marker(&daemon.hub, known_events_log_marker);
    let logs_before_marker =
        drain_logs_until_marker(&mut logs_client, known_events_log_marker).await;
    assert_logs_do_not_receive_obs_payloads(
        &logs_before_marker,
        &[
            "CurrentProgramSceneChanged",
            "InputMuteStateChanged",
            "SceneListChanged",
            "InputCreated",
            "InputVolumeChanged",
            "InputRemoved",
        ],
    );

    let state_before_unknown = state.snapshot().await;
    let mut unknown_events_client = daemon.client().await;
    unknown_events_client
        .subscribe(&[TOPIC_EVENTS])
        .await
        .unwrap();
    let mut unknown_logs_client = daemon.client().await;
    unknown_logs_client.subscribe(&[TOPIC_LOGS]).await.unwrap();

    fake_obs.emit_event(
        "VendorSpecificEvent",
        serde_json::json!({
            "sceneName": "SHOULD_NOT_APPEAR",
            "inputName": "SHOULD_NOT_APPEAR",
            "inputMuted": false
        }),
    );
    // Events are applied in the order OBS sent them, so once this later,
    // known event shows up, the unknown one has been dealt with.
    fake_obs.emit_event(
        "InputMuteStateChanged",
        serde_json::json!({ "inputName": "Mic", "inputMuted": true }),
    );

    expect_obs_event(
        &mut unknown_events_client,
        serde_json::json!({
            "type": "InputMuteStateChanged",
            "input_name": "Mic",
            "muted": true
        }),
    )
    .await;

    assert_eq!(
        state
            .snapshot()
            .await
            .audio_inputs
            .iter()
            .find(|input| input.name == "Mic")
            .and_then(|input| input.muted),
        Some(true)
    );
    let state_after = state.snapshot().await;
    assert!(
        !serde_json::to_string(&state_after)
            .unwrap()
            .contains("SHOULD_NOT_APPEAR"),
        "the unknown event left a trace in the snapshot"
    );
    assert_eq!(
        state_after.current_scene,
        state_before_unknown.current_scene
    );
    let unknown_event_log_marker = "obs-event-routing-unknown-event-complete";
    publish_log_marker(&daemon.hub, unknown_event_log_marker);
    let unknown_logs_before_marker =
        drain_logs_until_marker(&mut unknown_logs_client, unknown_event_log_marker).await;
    assert_logs_do_not_contain_text(&unknown_logs_before_marker, "VendorSpecificEvent");

    let _ = daemon.shutdown.send(true);
    fake_obs.shutdown();
}
