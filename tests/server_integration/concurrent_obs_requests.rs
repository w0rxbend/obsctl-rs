//! A full refresh must overlap OBS requests that do not depend on each other.
//!
//! Ignored: the bound is a wall clock. `cargo test` stays fast.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::support::daemon::TestDaemon;
use crate::support::fake_obs_server::{
    FakeObsAuth, FakeObsHandle, PreparedResponse, spawn_fake_obs,
};
use crate::support::obs::config_for;

const REPLY_DELAY: Duration = Duration::from_millis(20);

/// Delays on the requests one full refresh issues against the default world
/// (two inputs), when those requests do not overlap.
///
/// Scene list, then current scene, then input list, then one mute and one
/// volume (the two inputs already overlap each other), then profiles,
/// collections, stream and record.
const SEQUENTIAL_DELAYS: u32 = 9;

#[tokio::test]
#[ignore = "timing: 20ms delayed OBS replies; a sequential refresh exceeds the bound"]
async fn full_refresh_overlaps_independent_obs_requests() {
    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(config_for(fake_obs.addr))
        .with_supervisor()
        .start()
        .await;
    daemon.wait_for_obs_connected().await;

    delay_refresh_replies(&fake_obs).await;

    let started = Instant::now();
    fake_obs.emit_event("SceneCreated", json!({ "sceneName": "Late" }));
    daemon
        .wait_for_snapshot("the refresh published Late and both inputs", |snapshot| {
            snapshot.scenes.iter().any(|scene| scene.name == "Late")
                && snapshot
                    .audio_inputs
                    .iter()
                    .any(|input| input.name == "Mic")
                && snapshot
                    .audio_inputs
                    .iter()
                    .any(|input| input.name == "Desktop")
        })
        .await;
    let elapsed = started.elapsed();
    println!("full refresh with {REPLY_DELAY:?} delayed replies took {elapsed:?}");

    // Delays only, no per-request overhead. A serial run of these nine reads
    // cannot finish under this (measured 275ms before the overlap). The
    // overlapped critical path is two delays; measured runs landed at 89–110ms.
    let sequential = REPLY_DELAY * SEQUENTIAL_DELAYS;
    assert!(
        elapsed < sequential,
        "full refresh took {elapsed:?}; independent OBS requests still look sequential \
         (sequential lower bound {sequential:?})"
    );

    daemon.shutdown.send(true).unwrap();
    fake_obs.shutdown();
}

async fn delay_refresh_replies(fake_obs: &FakeObsHandle) {
    delay(
        fake_obs,
        "GetSceneList",
        json!({
            "currentProgramSceneName": "Main",
            "scenes": [
                { "sceneName": "Main", "sceneIndex": 0 },
                { "sceneName": "BRB", "sceneIndex": 1 },
                { "sceneName": "Late", "sceneIndex": 2 }
            ]
        }),
    )
    .await;
    delay(
        fake_obs,
        "GetCurrentProgramScene",
        json!({ "currentProgramSceneName": "Main" }),
    )
    .await;
    delay(
        fake_obs,
        "GetInputList",
        json!({
            "inputs": [
                { "inputName": "Mic", "inputKind": "alsa_input_capture" },
                { "inputName": "Desktop", "inputKind": "pulse_output_capture" }
            ]
        }),
    )
    .await;
    delay(fake_obs, "GetInputMute", json!({ "inputMuted": false })).await;
    delay(
        fake_obs,
        "GetInputVolume",
        json!({ "inputVolumeMul": 1.0, "inputVolumeDb": 0.0 }),
    )
    .await;
    delay(
        fake_obs,
        "GetProfileList",
        json!({
            "currentProfileName": "Default",
            "profiles": ["Default", "Streaming"]
        }),
    )
    .await;
    delay(
        fake_obs,
        "GetSceneCollectionList",
        json!({
            "currentSceneCollectionName": "Podcast",
            "sceneCollections": ["Podcast", "Gaming"]
        }),
    )
    .await;
    let idle_output = json!({
        "outputActive": false,
        "outputDuration": 0,
        "outputBytes": 0
    });
    delay(fake_obs, "GetStreamStatus", idle_output.clone()).await;
    delay(fake_obs, "GetRecordStatus", idle_output).await;
}

async fn delay(fake_obs: &FakeObsHandle, request_type: &str, data: Value) {
    fake_obs
        .set_response(
            request_type,
            PreparedResponse::success(data).delayed(REPLY_DELAY),
        )
        .await;
}
