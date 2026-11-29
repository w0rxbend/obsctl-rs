//! The TUI's event session against a real daemon: what the TUI model ends up
//! holding, not just that broadcasts arrived.

use std::time::Duration;

use tempfile::TempDir;

use obsctl_rs::tui::{
    event_applier::apply_server_message, gateway::session::TuiEventSession, model::TuiModel,
};

use crate::support::daemon::TestDaemon;
use crate::support::fake_obs_server::{FakeObsAuth, spawn_fake_obs};
use crate::support::obs::config_for;

/// Feed the session into the model until `done` holds. Panics after 5 s.
async fn apply_until(
    session: &mut TuiEventSession,
    model: &mut TuiModel,
    description: &str,
    done: impl Fn(&TuiModel) -> bool,
) {
    let reached = tokio::time::timeout(Duration::from_secs(5), async {
        while !done(model) {
            let message = session
                .next_event()
                .await
                .expect("the session reads an event");
            apply_server_message(model, message);
        }
    })
    .await;
    assert!(
        reached.is_ok(),
        "the TUI model never reached: {description}"
    );
}

#[tokio::test]
async fn the_tui_session_follows_a_scene_change_in_obs() {
    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(config_for(fake_obs.addr))
        .with_supervisor()
        .start()
        .await;
    daemon.wait_for_obs_connected().await;
    let mut session = TuiEventSession::connect(&daemon.socket_path)
        .await
        .expect("the TUI subscribes");
    let mut model = TuiModel::default();

    apply_until(
        &mut session,
        &mut model,
        "the fake's two scenes, Main current",
        |m| m.current_scene() == Some("Main") && m.scenes().len() == 2,
    )
    .await;

    fake_obs.emit_event(
        "CurrentProgramSceneChanged",
        serde_json::json!({ "sceneName": "BRB" }),
    );
    apply_until(&mut session, &mut model, "BRB current", |m| {
        m.current_scene() == Some("BRB")
    })
    .await;

    assert_eq!(model.scenes().len(), 2);
    daemon.shutdown.send(true).unwrap();
    fake_obs.shutdown();
}
