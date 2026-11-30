//! OBS-reported names are not user input: surrounding spaces stay, and one
//! unusable name does not throw away the rest of the refresh.

use std::time::Duration;

use serde_json::json;
use tempfile::TempDir;

use obsctl_rs::support::validation::MAX_TARGET_TOKEN_LENGTH;

use crate::support::daemon::TestDaemon;
use crate::support::fake_obs_server::{FakeObsAuth, PreparedResponse, spawn_fake_obs};
use crate::support::ipc::send_ok;
use crate::support::obs::config_for;

#[tokio::test]
async fn one_bad_scene_name_leaves_the_other_scenes_loaded() {
    let mut fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    let over_long = "a".repeat(MAX_TARGET_TOKEN_LENGTH + 1);
    fake_obs
        .set_response(
            "GetSceneList",
            PreparedResponse::success(json!({
                "currentProgramSceneName": "Intro ",
                "scenes": [
                    { "sceneName": "Main", "sceneIndex": 0 },
                    { "sceneName": "Intro ", "sceneIndex": 1 },
                    { "sceneName": over_long, "sceneIndex": 2 },
                    { "sceneName": "Bad\nName", "sceneIndex": 3 }
                ]
            })),
        )
        .await;
    fake_obs
        .set_response(
            "GetCurrentProgramScene",
            PreparedResponse::success(json!({
                "currentProgramSceneName": "Intro "
            })),
        )
        .await;

    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(config_for(fake_obs.addr))
        .with_supervisor()
        .start()
        .await;

    let snapshot = daemon
        .wait_for_snapshot("spaced scene kept and bad names dropped", |snapshot| {
            snapshot.connected && snapshot.scenes.iter().any(|scene| scene.name == "Intro ")
        })
        .await;

    let names: Vec<&str> = snapshot
        .scenes
        .iter()
        .map(|scene| scene.name.as_str())
        .collect();
    assert_eq!(names, vec!["Main", "Intro "]);
    assert_eq!(snapshot.current_scene.as_deref(), Some("Intro "));
    assert!(
        snapshot
            .scenes
            .iter()
            .any(|scene| scene.name == "Intro " && scene.active)
    );

    let mut client = daemon.client().await;
    fake_obs.forget_requests();
    let result = send_ok(&mut client, "set_scene", json!({ "target": "Intro " })).await;
    assert_eq!(result["message"], "scene set: Intro ");
    let request = fake_obs
        .wait_for_request("SetCurrentProgramScene", Duration::from_secs(2))
        .await;
    assert_eq!(request["sceneName"], "Intro ");

    daemon.shutdown.send(true).unwrap();
    fake_obs.shutdown();
}
