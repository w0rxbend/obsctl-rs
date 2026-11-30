//! The published snapshot has to fit in one IPC frame.
//!
//! The scene-profile caps exist so a legal config, next to a realistic OBS
//! scene and input list, still encodes under `MAX_IPC_LINE_BYTES`. A snapshot
//! that does not fit is not delivered, and the daemon says so on `logs`.

use std::time::Duration;

use obsctl_rs::config::model::SceneProfileConfig;
use obsctl_rs::ipc::protocol::{
    MAX_HIDDEN_SCENES_PER_PROFILE, MAX_SCENE_PROFILES, ServerMessage, Topic,
};
use obsctl_rs::snapshot::{ObsSnapshot, SceneState};
use obsctl_rs::support::validation::MAX_TARGET_TOKEN_LENGTH;
use tempfile::TempDir;

use crate::support::daemon::TestDaemon;
use crate::support::fake_obs_server::{FakeObsAuth, spawn_fake_obs};
use crate::support::ipc::next_state_event_matching;
use crate::support::obs::config_for;

/// Same counts `FakeObsHandle::with_scenes` / `with_inputs` are documented
/// for, and the same counts the lib frame-budget test builds by hand.
const REALISTIC_SCENES: usize = 32;
const REALISTIC_INPUTS: usize = 16;

/// A name of the maximum accepted length, unique per `index`.
fn max_token(prefix: &str, index: usize) -> String {
    let suffix = format!("{prefix}{index:04}");
    let mut name = "n".repeat(MAX_TARGET_TOKEN_LENGTH.saturating_sub(suffix.len()));
    name.push_str(&suffix);
    name.truncate(MAX_TARGET_TOKEN_LENGTH);
    name
}

fn profiles_at_the_caps() -> Vec<SceneProfileConfig> {
    let hidden: Vec<String> = (0..MAX_HIDDEN_SCENES_PER_PROFILE)
        .map(|index| max_token("h", index))
        .collect();
    (0..MAX_SCENE_PROFILES)
        .map(|index| SceneProfileConfig {
            name: max_token("p", index),
            hidden: hidden.clone(),
        })
        .collect()
}

/// A daemon fed by the fake OBS, with every profile the caps allow, delivers
/// that snapshot on `state`. Arrival is the proof the frame fit.
#[tokio::test]
async fn a_snapshot_at_the_scene_profile_caps_is_delivered() {
    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    fake_obs.with_scenes(REALISTIC_SCENES).await;
    fake_obs.with_inputs(REALISTIC_INPUTS).await;

    let mut config = config_for(fake_obs.addr);
    config.scene_profiles = profiles_at_the_caps();

    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(config)
        .with_supervisor()
        .start()
        .await;
    daemon
        .wait_for_snapshot("refresh of the capped scene list", |snapshot| {
            snapshot.connected
                && snapshot.scenes.len() == REALISTIC_SCENES
                && snapshot.audio_inputs.len() == REALISTIC_INPUTS
                && snapshot.scene_profiles.len() == MAX_SCENE_PROFILES
        })
        .await;

    let mut client = daemon.client().await;
    client.subscribe(&[Topic::State]).await.unwrap();
    let data = next_state_event_matching(&mut client, "the capped snapshot", |data| {
        data["scenes"]
            .as_array()
            .is_some_and(|scenes| scenes.len() == REALISTIC_SCENES)
            && data["audio_inputs"]
                .as_array()
                .is_some_and(|inputs| inputs.len() == REALISTIC_INPUTS)
            && data["scene_profiles"].as_array().is_some_and(|profiles| {
                profiles.len() == MAX_SCENE_PROFILES
                    && profiles.iter().all(|profile| {
                        profile["hidden"]
                            .as_array()
                            .is_some_and(|hidden| hidden.len() == MAX_HIDDEN_SCENES_PER_PROFILE)
                    })
            })
    })
    .await;
    assert_eq!(data["connected"], true);

    let _ = daemon.shutdown.send(true);
    fake_obs.shutdown();
}

/// A snapshot that cannot fit is not dropped quietly: the subscriber of
/// `logs` gets a warning, and no `state` frame is delivered.
#[tokio::test]
async fn an_oversized_state_snapshot_warns_on_the_logs_topic() {
    let dir = TempDir::new().unwrap();
    let mut snapshot = ObsSnapshot::default();
    snapshot.scenes.push(SceneState {
        name: "s".repeat(80_000),
        ..SceneState::default()
    });
    let daemon = TestDaemon::new(&dir).seed(snapshot).start().await;
    let mut client = daemon.client().await;
    client
        .subscribe(&[Topic::State, Topic::Logs])
        .await
        .unwrap();

    let event = tokio::time::timeout(Duration::from_secs(5), client.next_event())
        .await
        .expect("an oversized state snapshot must be reported, not dropped silently")
        .expect("the session stays open");
    match event {
        ServerMessage::Event { topic, data } => {
            assert_eq!(topic, Topic::Logs, "the state frame must not be delivered");
            assert_eq!(data["level"], "warn");
            let message = data["message"].as_str().expect("log message");
            assert!(
                message.contains("state snapshot exceeds the frame limit"),
                "{message}"
            );
        }
        other => panic!("expected a logs warning, got {other:?}"),
    }

    let _ = daemon.shutdown.send(true);
}
