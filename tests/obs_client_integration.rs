// OBS WebSocket client integration tests — Phase 4.
//
// Uses FakeObsServer to exercise the obs::client handshake, request/response
// correlation, event dispatch, and error paths without requiring a real OBS.

mod support;

use std::time::Duration;

use std::net::SocketAddr;

use futures_util::StreamExt;
use tokio::sync::mpsc;

use obsctl_rs::obs::client::{ObsSession, handshake};
use obsctl_rs::obs::connection::{ObsConnectionParams, connect};
use obsctl_rs::obs::error::ObsError;
use obsctl_rs::obs::events::ObsEvent;
use obsctl_rs::obs::protocol::RequestData;
use obsctl_rs::obs::requests;
use support::fake_obs_server::{
    FakeObsAuth, PreparedResponse, spawn_fake_obs, spawn_fake_obs_with_hello_padding,
    spawn_silent_obs,
};

// ── helpers ──────────────────────────────────────────────────────────────────

/// An identified client and the event channel it reports into.
#[derive(Debug)]
struct FakeSession {
    session: ObsSession,
    events: mpsc::Receiver<ObsEvent>,
}

/// Open a WebSocket to the fake and run the client handshake.
async fn try_handshake(
    addr: SocketAddr,
    password: Option<&str>,
    request_timeout_ms: u64,
) -> Result<FakeSession, ObsError> {
    try_handshake_with_event_capacity(addr, password, request_timeout_ms, 32).await
}

async fn try_handshake_with_event_capacity(
    addr: SocketAddr,
    password: Option<&str>,
    request_timeout_ms: u64,
    event_capacity: usize,
) -> Result<FakeSession, ObsError> {
    let url = format!("ws://{addr}");
    let ws_stream = tokio_tungstenite::connect_async(&url)
        .await
        .expect("ws connect")
        .0;
    let (sink, stream) = ws_stream.split();
    let (events_tx, events) = mpsc::channel(event_capacity);
    let session = handshake(sink, stream, password, events_tx, request_timeout_ms).await?;
    Ok(FakeSession { session, events })
}

async fn connect_to_fake(addr: SocketAddr, password: Option<&str>) -> FakeSession {
    connect_to_fake_with_timeout(addr, password, 2500).await
}

async fn connect_to_fake_with_timeout(
    addr: SocketAddr,
    password: Option<&str>,
    request_timeout_ms: u64,
) -> FakeSession {
    try_handshake(addr, password, request_timeout_ms)
        .await
        .expect("handshake")
}

/// `eventType` + `eventData` for one valid meter sample.
fn meter_event() -> serde_json::Value {
    serde_json::json!({
        "eventType": "InputVolumeMeters",
        "eventData": {
            "inputs": [
                { "inputName": "Mic", "inputLevelsMul": [[0.4, 0.5, 0.6]] }
            ]
        }
    })
}

/// Wait until the client's WebSocket task has seen the close.
async fn closed(disconnect: tokio::sync::oneshot::Receiver<()>) {
    tokio::time::timeout(Duration::from_secs(2), disconnect)
        .await
        .expect("the client noticed the close")
        .ok();
}

// ── tests ─────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn unauthenticated_handshake_succeeds() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let session = connect_to_fake(server.addr, None).await.session;
    let (studio_ver, ws_ver) = (session.obs_studio_version, session.obs_websocket_version);
    assert!(!studio_ver.is_empty());
    assert!(!ws_ver.is_empty());
    server.shutdown();
}

#[tokio::test]
async fn authenticated_handshake_succeeds_with_correct_password() {
    let server = spawn_fake_obs(FakeObsAuth::password("supersecretpassword")).await;
    let session = connect_to_fake(server.addr, Some("supersecretpassword"))
        .await
        .session;
    let (studio_ver, ws_ver) = (session.obs_studio_version, session.obs_websocket_version);
    assert_eq!(studio_ver, "30.0.0");
    assert!(!ws_ver.is_empty());
    server.shutdown();
}

#[tokio::test]
async fn authenticated_handshake_fails_with_wrong_password() {
    let server = spawn_fake_obs(FakeObsAuth::password("correct")).await;

    let result = try_handshake(server.addr, Some("wrong"), 2500).await;
    assert!(result.is_err(), "expected error for wrong password");
    server.shutdown();
}

#[tokio::test]
async fn configured_password_refuses_an_obs_that_sends_no_auth_challenge() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let err = try_handshake(server.addr, Some("configured-password"), 2500)
        .await
        .expect_err("a configured password must not continue when OBS sends no challenge");
    assert!(matches!(err, ObsError::AuthenticationFailed));
    server.shutdown();
}

#[tokio::test]
async fn oversized_websocket_frame_is_rejected() {
    // One byte over the documented 1 MiB frame cap. The Hello stays valid, so
    // an unbounded client would identify; only the cap turns this into an error.
    let server = spawn_fake_obs_with_hello_padding(FakeObsAuth::None, (1 << 20) + 1).await;
    let (event_tx, _events) = mpsc::channel(1);
    let err = connect(
        &ObsConnectionParams {
            url: format!("ws://{}", server.addr),
            password: None,
            connect_timeout_ms: 3_000,
            request_timeout_ms: 2_500,
            client_certificate: None,
            relay_fingerprints: Vec::new(),
        },
        event_tx,
    )
    .await
    .expect_err("a frame over 1 MiB must fail the connection");
    match err {
        ObsError::ConnectionFailed(message) => {
            assert!(
                message.contains("Message too long"),
                "expected a frame-size rejection, got {message}"
            );
        }
        other => panic!("expected ConnectionFailed, got {other:?}"),
    }
    server.shutdown();
}

#[tokio::test]
async fn get_scene_list_request_returns_scenes() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let result = client.request(requests::get_scene_list()).await;
    let data = result.expect("get_scene_list");
    let scenes = data
        .get("scenes")
        .and_then(|s| s.as_array())
        .expect("scenes array");
    assert!(!scenes.is_empty(), "expected at least one scene");
    server.shutdown();
}

#[tokio::test]
async fn get_current_program_scene_returns_scene_name() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let result = client
        .request(requests::get_current_program_scene())
        .await
        .expect("get_current_program_scene");
    let name = result
        .get("currentProgramSceneName")
        .and_then(|v| v.as_str())
        .expect("scene name");
    assert_eq!(name, "Main");
    server.shutdown();
}

#[tokio::test]
async fn get_stats_request_returns_performance_fields() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let result = client
        .request(requests::get_stats())
        .await
        .expect("get_stats");
    assert_eq!(result.get("cpuUsage").and_then(|v| v.as_f64()), Some(12.5));
    assert_eq!(result.get("activeFps").and_then(|v| v.as_f64()), Some(60.0));
    server.shutdown();
}

#[tokio::test]
async fn get_profile_list_request_returns_profiles_and_current() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let result = client
        .request(requests::get_profile_list())
        .await
        .expect("get_profile_list");
    assert_eq!(
        result.get("currentProfileName").and_then(|v| v.as_str()),
        Some("Default")
    );
    let profiles = result
        .get("profiles")
        .and_then(|v| v.as_array())
        .expect("profiles array");
    assert_eq!(profiles.len(), 2);
    server.shutdown();
}

#[tokio::test]
async fn set_current_profile_request_is_dispatched() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let result = client
        .request(requests::set_current_profile("Streaming").unwrap())
        .await;
    assert!(result.is_ok(), "expected SetCurrentProfile to succeed");
    server.shutdown();
}

#[tokio::test]
async fn get_scene_collection_list_request_returns_collections_and_current() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let result = client
        .request(requests::get_scene_collection_list())
        .await
        .expect("get_scene_collection_list");
    assert_eq!(
        result
            .get("currentSceneCollectionName")
            .and_then(|v| v.as_str()),
        Some("Podcast")
    );
    let collections = result
        .get("sceneCollections")
        .and_then(|v| v.as_array())
        .expect("sceneCollections array");
    assert_eq!(collections.len(), 2);
    server.shutdown();
}

#[tokio::test]
async fn set_current_scene_collection_request_is_dispatched() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let result = client
        .request(requests::set_current_scene_collection("Gaming").unwrap())
        .await;
    assert!(
        result.is_ok(),
        "expected SetCurrentSceneCollection to succeed"
    );
    server.shutdown();
}

#[tokio::test]
async fn set_current_program_scene_request_is_dispatched() {
    let mut server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    client
        .request(requests::set_current_program_scene("BRB").unwrap())
        .await
        .expect("set scene");

    let data = server
        .wait_for_request("SetCurrentProgramScene", Duration::from_secs(2))
        .await;
    assert_eq!(data["sceneName"], "BRB");
    server.shutdown();
}

/// OBS fails a request type it does not know; so does the fake, so no test
/// can pass by sending a request the real OBS would reject.
#[tokio::test]
async fn unknown_request_type_fails_like_obs() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let result = client
        .request(RequestData {
            request_type: "GetNoSuchThing".to_string(),
            request_id: "unknown-1".to_string(),
            request_data: None,
        })
        .await;

    let error = result
        .expect_err("an unknown request type must fail")
        .to_string();
    assert!(
        error.contains("GetNoSuchThing"),
        "the failure names the request type: {error}"
    );
    server.shutdown();
}

#[tokio::test]
async fn obs_request_failure_returns_error() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    server
        .set_response(
            "SetCurrentProgramScene",
            PreparedResponse::error("scene not found"),
        )
        .await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let result = client
        .request(requests::set_current_program_scene("NonExistent").unwrap())
        .await;
    assert!(
        matches!(
            &result,
            Err(ObsError::ObsRequestFailed(message)) if message.contains("scene not found")
        ),
        "OBS's comment reaches the caller: {result:?}"
    );
    server.shutdown();
}

#[tokio::test]
async fn event_is_delivered_to_event_channel() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    server
        .push_event(
            "CurrentProgramSceneChanged",
            serde_json::json!({ "sceneName": "BRB" }),
        )
        .await;

    let mut ev_rx = connect_to_fake(server.addr, None).await.events;

    // The event should arrive within a short time
    let event = tokio::time::timeout(Duration::from_millis(500), ev_rx.recv())
        .await
        .expect("event timeout")
        .expect("no event received");

    match event {
        ObsEvent::CurrentProgramSceneChanged { scene_name } => {
            assert_eq!(scene_name, "BRB");
        }
        other => panic!("unexpected event: {other:?}"),
    }
    server.shutdown();
}

#[tokio::test]
async fn get_input_list_returns_inputs() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let data = client
        .request(requests::get_input_list())
        .await
        .expect("get_input_list");
    let inputs = data
        .get("inputs")
        .and_then(|v| v.as_array())
        .expect("inputs");
    assert!(!inputs.is_empty());
    server.shutdown();
}

#[tokio::test]
async fn get_input_mute_returns_mute_state() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    let data = client
        .request(requests::get_input_mute("Mic").unwrap())
        .await
        .expect("get_input_mute");
    assert!(data.get("inputMuted").is_some());
    server.shutdown();
}

#[tokio::test]
async fn multiple_requests_are_correlated_correctly() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let client = connect_to_fake(server.addr, None).await.session.client;

    // Fire multiple requests concurrently
    let c1 = client.clone();
    let c2 = client.clone();
    let (r1, r2) = tokio::join!(
        c1.request(requests::get_scene_list()),
        c2.request(requests::get_input_list()),
    );

    assert!(r1.is_ok(), "scene list: {r1:?}");
    assert!(r2.is_ok(), "input list: {r2:?}");
    server.shutdown();
}

// ── reconnect / disconnect race tests ─────────────────────────────────────────

#[tokio::test]
async fn requests_fail_when_server_drops_connection() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;
    let session = connect_to_fake(server.addr, None).await.session;
    let client = session.client;

    // Force-close all active connections while keeping the listener alive.
    server.disconnect_all();
    closed(session.disconnect).await;

    // Subsequent requests must fail, not hang forever.
    let result = tokio::time::timeout(
        Duration::from_secs(2),
        client.request(requests::get_scene_list()),
    )
    .await;

    match result {
        Ok(Err(_)) => {} // expected: request fails with OBS_UNAVAILABLE or similar
        Ok(Ok(_)) => panic!("request should have failed after server dropped the connection"),
        Err(_) => panic!("request timed out — pending request map may not clean up on close"),
    }
    server.shutdown();
}

#[tokio::test]
async fn auth_string_not_exposed_in_error_messages() {
    let server = spawn_fake_obs(FakeObsAuth::password("correct_pw")).await;

    let result = try_handshake(server.addr, Some("wrong_pw"), 2500).await;
    assert!(result.is_err());
    // The error message must not contain the wrong password
    let err_str = result.unwrap_err().to_string();
    assert!(
        !err_str.contains("wrong_pw"),
        "error message must not contain password: {err_str}"
    );
    server.shutdown();
}

// ── reconnect after disconnect ────────────────────────────────────────────────

#[tokio::test]
async fn new_connection_succeeds_after_previous_drops() {
    let server = spawn_fake_obs(FakeObsAuth::None).await;

    // First connection
    let session = connect_to_fake(server.addr, None).await.session;
    let client1 = session.client;

    // Disconnect all active connections.
    server.disconnect_all();
    closed(session.disconnect).await;

    // First client should be stale — requests return an error.
    let stale = tokio::time::timeout(
        Duration::from_secs(2),
        client1.request(requests::get_scene_list()),
    )
    .await;
    assert!(
        matches!(stale, Ok(Err(_)) | Err(_)),
        "stale client should error: {stale:?}"
    );

    // A new connection to the same server (listener still running) must succeed.
    let client2 = connect_to_fake(server.addr, None).await.session.client;
    let r = client2.request(requests::get_scene_list()).await;
    assert!(r.is_ok(), "new client request after reconnect: {r:?}");

    server.shutdown();
}

// ── request timeout ───────────────────────────────────────────────────────────

#[tokio::test]
async fn request_timeout_fires_when_server_does_not_reply() {
    // Use a very short timeout so the test completes quickly.
    const TIMEOUT_MS: u64 = 100;

    let server = spawn_fake_obs(FakeObsAuth::None).await;
    // Tell the server to silently discard GetSceneList without replying.
    server
        .set_response("GetSceneList", PreparedResponse::no_reply())
        .await;

    let client = connect_to_fake_with_timeout(server.addr, None, TIMEOUT_MS)
        .await
        .session
        .client;

    let start = std::time::Instant::now();
    let result = client.request(requests::get_scene_list()).await;
    let elapsed = start.elapsed();

    assert!(
        matches!(result, Err(ObsError::RequestTimeout)),
        "expected RequestTimeout, got: {result:?}"
    );
    // No upper bound: wall-clock lateness is scheduler noise, not a defect.
    assert!(
        elapsed >= Duration::from_millis(TIMEOUT_MS),
        "timeout fired too early: {elapsed:?}"
    );

    server.shutdown();
}

#[tokio::test]
async fn late_response_after_request_timeout_does_not_poison_next_request() {
    const TIMEOUT_MS: u64 = 75;

    let server = spawn_fake_obs(FakeObsAuth::None).await;
    // Held until after the client has given up on it: the reply is late.
    let (late, gate) = PreparedResponse::success(serde_json::Value::Null).gated();
    server.set_response("SetCurrentProgramScene", late).await;

    let client = connect_to_fake_with_timeout(server.addr, None, TIMEOUT_MS)
        .await
        .session
        .client;

    let timed_out = client
        .request(requests::set_current_program_scene("BRB").unwrap())
        .await;
    assert!(
        matches!(timed_out, Err(ObsError::RequestTimeout)),
        "expected RequestTimeout, got: {timed_out:?}"
    );

    // The next request is answered right after the late reply, on the
    // same connection, so the late reply reaches the client first.
    gate.release();

    let data = client
        .request(requests::get_scene_list())
        .await
        .expect("subsequent request after late timeout response");
    let scenes = data
        .get("scenes")
        .and_then(|s| s.as_array())
        .expect("scenes array");
    assert_eq!(scenes.len(), 2);

    server.shutdown();
}

#[tokio::test]
async fn a_meter_flood_does_not_delay_the_request_response() {
    const TIMEOUT_MS: u64 = 1_000;
    // One buffered meter, and more meters than that on the wire ahead of the
    // reply. A client that awaits the event send stops reading here.
    const EVENT_CAPACITY: usize = 1;
    const METER_FLOOD: usize = 8;

    let server = spawn_fake_obs(FakeObsAuth::None).await;
    server
        .set_response(
            "GetSceneList",
            PreparedResponse::success(serde_json::json!({
                "currentProgramSceneName": "Main",
                "scenes": [{ "sceneName": "Main", "sceneIndex": 0 }],
            }))
            .events_before_reply((0..METER_FLOOD).map(|_| meter_event()).collect()),
        )
        .await;

    // `connected.events` stays open. Dropping it makes a full channel fail the
    // send instead of parking the client task, which hides the stall.
    let connected =
        try_handshake_with_event_capacity(server.addr, None, TIMEOUT_MS, EVENT_CAPACITY)
            .await
            .expect("handshake");

    let data = connected
        .session
        .client
        .request(requests::get_scene_list())
        .await
        .expect("meter events ahead of the reply must not consume the request timeout");
    assert_eq!(data["currentProgramSceneName"].as_str(), Some("Main"));

    server.shutdown();
}

#[tokio::test]
async fn handshake_against_a_silent_server_fails_instead_of_hanging() {
    // The server accepts the socket and then says nothing, so the connect
    // step succeeds and the obs-websocket handshake is left waiting for a
    // Hello that never arrives.
    let mut server = spawn_silent_obs().await;

    let params = ObsConnectionParams {
        url: format!("ws://{}", server.addr),
        password: None,
        connect_timeout_ms: 250,
        request_timeout_ms: 2500,
        client_certificate: None,
        relay_fingerprints: Vec::new(),
    };
    let (event_tx, _event_rx) = mpsc::channel(8);

    let started = std::time::Instant::now();
    // The outer bound is the test's own safety net: twenty times the
    // configured timeout, so it can only fire if the handshake is unbounded.
    let outcome = tokio::time::timeout(Duration::from_secs(5), connect(&params, event_tx))
        .await
        .expect("connect must give up on a silent server, not wait forever");

    let error = outcome.expect_err("a server that never sends Hello cannot connect");
    assert!(
        matches!(error, ObsError::ConnectionFailed(_)),
        "a stalled handshake should look like any other failed connection, got {error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the attempt should end near the configured timeout, took {:?}",
        started.elapsed()
    );

    server.wait_for_connection().await;
    server.shutdown();
}
