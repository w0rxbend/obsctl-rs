//! The connect-path refresh and the event-driven refresh worker share one OBS
//! connection and do not share a queue. A list change during the initial
//! fetch starts a second refresh. If that second refresh publishes first, the
//! initial fetch must not be the list that stays.

use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;

use obsctl_rs::snapshot::ObsSnapshot;

use crate::support::daemon::{TestDaemon, TestDaemonHandle};
use crate::support::fake_obs_server::{FakeObsAuth, PreparedResponse, spawn_fake_obs};
use crate::support::ipc::{cmd, extract_response};
use crate::support::obs::config_for;

fn scene_list(current: &str, names: &[&str]) -> Value {
    json!({
        "currentProgramSceneName": current,
        "scenes": names
            .iter()
            .enumerate()
            .map(|(index, name)| json!({ "sceneName": name, "sceneIndex": index }))
            .collect::<Vec<_>>(),
    })
}

fn has_scene(snapshot: &ObsSnapshot, name: &str) -> bool {
    snapshot.scenes.iter().any(|scene| scene.name == name)
}

/// The scene list fetched after a list-changed event is the one that stays,
/// even when the connect-path fetch started earlier and lands later.
///
/// `GetProfileList` on the connect-path fetch is parked, so that fetch already
/// holds the pre-event scene list and cannot publish. The worker is then
/// told the list changed and allowed to publish the post-event list. Releasing
/// the park lets the older fetch land. The snapshot after the daemon has
/// installed the OBS client — which it does only once that fetch, including
/// any retry, has returned — must still be the post-event list.
#[tokio::test]
async fn an_older_connect_refresh_does_not_overwrite_the_newer_scene_list() {
    let mut fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    fake_obs
        .set_response(
            "GetSceneList",
            PreparedResponse::success(scene_list("Stale", &["Stale", "Main"])),
        )
        .await;
    fake_obs
        .set_response(
            "GetCurrentProgramScene",
            PreparedResponse::success(json!({ "currentProgramSceneName": "Stale" })),
        )
        .await;
    let profiles = PreparedResponse::success(json!({
        "currentProfileName": "Default",
        "profiles": ["Default", "Streaming"],
    }));
    let (parked_profiles, gate) = profiles.clone().parked();
    fake_obs
        .set_response("GetProfileList", parked_profiles)
        .await;

    let mut cfg = config_for(fake_obs.addr);
    // The parked reply has to outlive the wait for the newer refresh. The
    // default request timeout is shorter than a stalled run of this test.
    cfg.connection.request_timeout_ms = 10_000;

    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(cfg)
        .with_supervisor()
        .start()
        .await;

    // The connect-path refresh has read the pre-event scene list and is held
    // on the parked profile reply. Requests recorded before that are its own.
    fake_obs
        .wait_for_request("GetSceneList", Duration::from_secs(5))
        .await;
    fake_obs
        .wait_for_request("GetProfileList", Duration::from_secs(5))
        .await;
    fake_obs.forget_requests();

    fake_obs
        .set_response(
            "GetSceneList",
            PreparedResponse::success(scene_list("Main", &["Main", "Overlap"])),
        )
        .await;
    fake_obs
        .set_response(
            "GetCurrentProgramScene",
            PreparedResponse::success(json!({ "currentProgramSceneName": "Main" })),
        )
        .await;
    // Later fetches, including the worker's, must not park on the same reply.
    fake_obs.set_response("GetProfileList", profiles).await;
    fake_obs.emit_event("SceneCreated", json!({ "sceneName": "Overlap" }));

    fake_obs
        .wait_for_request("GetSceneList", Duration::from_secs(5))
        .await;
    daemon
        .wait_for_snapshot(
            "the worker published the post-event scene list",
            |snapshot| has_scene(snapshot, "Overlap"),
        )
        .await;

    gate.release();
    wait_until_obs_accepts_scene(&daemon).await;

    let settled = daemon.state.snapshot().await;
    assert!(
        has_scene(&settled, "Overlap") && !has_scene(&settled, "Stale"),
        "the connect-path refresh landed after the worker and left its older \
         scene list in place: {:?}",
        settled
            .scenes
            .iter()
            .map(|scene| scene.name.as_str())
            .collect::<Vec<_>>()
    );
    assert_eq!(settled.last_error, None);

    daemon.shutdown.send(true).unwrap();
    fake_obs.shutdown();
}

/// `set_scene` reaches OBS only after the supervisor has installed the client,
/// and that install happens after the connect-path refresh returns.
async fn wait_until_obs_accepts_scene(daemon: &TestDaemonHandle) {
    let mut client = daemon.client().await;
    let accepted = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let response = client
                .send_command(cmd("set_scene", json!({ "target": "Main" })))
                .await
                .expect("the daemon accepts IPC");
            let (ok, _, code) = extract_response(response);
            if ok {
                return;
            }
            assert_eq!(
                code.as_deref(),
                Some("OBS_UNAVAILABLE"),
                "set_scene failed before the client was installed"
            );
            tokio::task::yield_now().await;
        }
    })
    .await;
    accepted.expect("the connect-path refresh did not finish");
}
