//! The OBS supervisor's connect loop and its shutdown.

use std::time::Duration;

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::ipc::protocol::{TOPIC_EVENTS, TOPIC_STATE};

use crate::support::daemon::TestDaemon;
use crate::support::fake_obs_server::{FakeObsAuth, spawn_fake_obs, spawn_silent_obs};
use crate::support::ipc::{expect_obs_event, send_ok};
use crate::support::obs::config_for;

#[tokio::test]
async fn shutdown_ends_the_supervisor_while_a_connection_attempt_is_stalled() {
    // A fake OBS that accepts the socket and then never sends Hello: the
    // supervisor gets past the connect step and sits in the handshake.
    let mut fake_obs = spawn_silent_obs().await;

    let mut cfg = config_for(fake_obs.addr);
    // Far longer than the test is willing to wait, so the handshake timeout
    // cannot be what ends the attempt — only the shutdown signal can.
    cfg.connection.connect_timeout_ms = 600_000;

    let dir = TempDir::new().unwrap();
    let mut daemon = TestDaemon::new(&dir)
        .config(cfg)
        .with_supervisor()
        .start()
        .await;
    let supervising = daemon.supervisor.take().expect("started with a supervisor");

    // Deterministic readiness: the attempt is provably in flight once the fake
    // server has a client on the other end of a completed WebSocket upgrade.
    fake_obs.wait_for_connection().await;
    daemon.shutdown.send(true).unwrap();

    tokio::time::timeout(Duration::from_secs(5), supervising)
        .await
        .expect("shutdown must interrupt a stalled connection attempt")
        .expect("supervisor task should not panic");

    fake_obs.shutdown();
}

/// `reconnect_obs` replaces the OBS connection rather than adding to it: the
/// old WebSocket closes, and one OBS event reaches clients once.
#[tokio::test]
async fn reconnecting_closes_the_previous_obs_connection() {
    let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir)
        .config(config_for(fake_obs.addr))
        .with_supervisor()
        .start()
        .await;
    daemon.wait_for_obs_connected().await;
    let mut client = daemon.client().await;

    for handshakes in [2, 3] {
        send_ok(&mut client, "reconnect_obs", Value::Null).await;
        fake_obs.wait_for_handshakes(handshakes).await;
        fake_obs.wait_for_active_connections(1).await;
    }

    daemon.wait_for_obs_connected().await;
    let mut events = daemon.client().await;
    events.subscribe(&[TOPIC_EVENTS]).await.unwrap();
    fake_obs.emit_event(
        "CurrentProgramSceneChanged",
        serde_json::json!({ "sceneName": "BRB" }),
    );
    fake_obs.emit_event(
        "CurrentProgramSceneChanged",
        serde_json::json!({ "sceneName": "Main" }),
    );
    expect_obs_event(
        &mut events,
        serde_json::json!({ "type": "CurrentProgramSceneChanged", "scene_name": "BRB" }),
    )
    .await;
    // A leaked event pump would deliver the first event a second time here.
    expect_obs_event(
        &mut events,
        serde_json::json!({ "type": "CurrentProgramSceneChanged", "scene_name": "Main" }),
    )
    .await;

    daemon.shutdown.send(true).unwrap();
    fake_obs.shutdown();
}

/// Shutdown reaches connected clients: a subscribed session closes, so the
/// client sees end-of-stream instead of the daemon waiting for it to leave.
#[tokio::test]
async fn shutdown_closes_subscribed_client_sessions() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;
    client.subscribe(&[TOPIC_STATE]).await.unwrap();
    // The initial snapshot pushed on subscribe.
    client.next_event().await.unwrap();

    daemon.shutdown.send(true).unwrap();

    let closed = tokio::time::timeout(Duration::from_secs(1), client.next_event())
        .await
        .expect("the session should close on shutdown, not wait for the client");
    assert!(closed.is_err(), "expected end of stream, got {closed:?}");
}
