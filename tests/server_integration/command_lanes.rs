//! Issue #6: one client's slow command must not stop another client's, and one
//! client's commands keep their order.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use tempfile::TempDir;

use obsctl_rs::ipc::protocol::{ClientMessage, CommandPayload, ServerMessage};
use obsctl_rs::obs::state::{ObsSnapshot, SceneState};

use crate::support::daemon::{TestDaemon, TestDaemonHandle};
use crate::support::fake_obs_server::{FakeObsAuth, PreparedResponse, spawn_fake_obs};
use crate::support::ipc::{cmd, extract_response};
use crate::support::obs::{config_for, connect_to};

/// A daemon whose OBS can be made to hold one command open for as long as a
/// test likes.
///
/// Everything the test needs is parked here: the running daemon, the fake OBS
/// and the gate that holds its reply.
struct HoldableObsDaemon {
    running: TestDaemonHandle,
    fake_obs: crate::support::fake_obs_server::FakeObsHandle,
    /// Releases the held `SetCurrentProgramScene`.
    gate: crate::support::fake_obs_server::ResponseGate,
}

impl HoldableObsDaemon {
    /// Start a daemon connected to a fake OBS that holds `SetCurrentProgramScene`
    /// — and therefore the `set_scene` command — until [`Self::gate`] is
    /// released.
    async fn start(dir: &TempDir) -> Self {
        let fake_obs = spawn_fake_obs(FakeObsAuth::None).await;
        let (held, gate) = PreparedResponse::success(Value::Null).gated();
        fake_obs.set_response("SetCurrentProgramScene", held).await;

        let mut cfg = config_for(fake_obs.addr);
        // Comfortably longer than these tests take. The held command has to
        // stay held until the test says otherwise, rather than until the OBS
        // client gives up waiting on the reply.
        cfg.connection.request_timeout_ms = 30_000;

        let obs_client = connect_to(&cfg).await.client;

        let snapshot = ObsSnapshot {
            connected: true,
            current_scene: Some("Main".to_string()),
            scenes: vec![SceneState {
                name: "Main".to_string(),
                active: true,
                ..SceneState::default()
            }],
            ..ObsSnapshot::default()
        };

        let running = TestDaemon::new(dir)
            .config(cfg)
            .obs_client(obs_client)
            .seed(snapshot)
            .start()
            .await;

        Self {
            running,
            fake_obs,
            gate,
        }
    }

    /// The `set_scene` command whose OBS request the gate holds.
    fn held_command() -> CommandPayload {
        cmd("set_scene", serde_json::json!({ "target": "Main" }))
    }

    /// Wait until the held command has actually reached OBS.
    ///
    /// This is the readiness handle that makes the tests below deterministic
    /// rather than timed: once the fake OBS reports the request, the command is
    /// known to be inside the daemon and stuck there until the gate opens.
    async fn wait_until_command_is_held(&mut self) {
        self.fake_obs
            .wait_for_request("SetCurrentProgramScene", Duration::from_secs(5))
            .await;
    }
}

/// The bug in issue #6: every connection's commands went through one loop that
/// ran them one at a time, so a command that takes seconds — `dump-config` does
/// two OBS round trips and rewrites the config file — stopped every other
/// client for the whole of it, including the TUI's polling.
///
/// The slow command here is held open at OBS rather than made slow by a sleep,
/// so the test does not race anything: the `ping` either comes back while the
/// other client's command is provably still running, or it does not come back
/// at all.
#[tokio::test]
async fn a_slow_command_does_not_hold_up_another_clients_command() {
    let dir = TempDir::new().unwrap();
    let mut daemon = HoldableObsDaemon::start(&dir).await;

    let mut slow_client = daemon.running.client().await;
    let mut fast_client = daemon.running.client().await;

    let slow = tokio::spawn(async move {
        slow_client
            .send_command(HoldableObsDaemon::held_command())
            .await
    });
    daemon.wait_until_command_is_held().await;

    let pong = tokio::time::timeout(
        Duration::from_secs(5),
        fast_client.send_command(cmd("ping", Value::Null)),
    )
    .await
    .expect("a second client's ping waited for the first client's held command")
    .expect("ping failed");
    let (ok, result, _) = extract_response(pong);
    assert!(ok, "ping should succeed while another client is busy");
    assert_eq!(result.unwrap()["message"], "pong");

    // Only now is the held command allowed to finish, which shows the ping
    // really did overtake a command that had not yet returned.
    daemon.gate.release();
    let (ok, result, code) = extract_response(slow.await.unwrap().unwrap());
    assert!(ok, "the held command should still succeed: {code:?}");
    assert_eq!(result.unwrap()["message"], "scene set: Main");

    daemon.fake_obs.shutdown();
}

/// The guarantee the fix must not trade away: two commands sent down one
/// connection run in the order that connection sent them.
///
/// `ping` and `get_server_status` never touch OBS, so nothing but the daemon's
/// own ordering can be keeping them behind the held `set_scene`. Spawning every
/// command onto its own task would answer both of them immediately and fail
/// this test.
#[tokio::test]
async fn one_clients_commands_run_in_the_order_it_sent_them() {
    let dir = TempDir::new().unwrap();
    let mut daemon = HoldableObsDaemon::start(&dir).await;

    let mut client = PipelinedClient::connect(&daemon.running.socket_path).await;
    client
        .send("cmd-1", HoldableObsDaemon::held_command())
        .await;
    client.send("cmd-2", cmd("ping", Value::Null)).await;
    client
        .send("cmd-3", cmd("get_server_status", Value::Null))
        .await;

    daemon.wait_until_command_is_held().await;

    let early = tokio::time::timeout(Duration::from_millis(500), client.next_response()).await;
    assert!(
        early.is_err(),
        "a later command from the same connection answered before the earlier one had finished: {early:?}"
    );

    daemon.gate.release();

    for expected in ["cmd-1", "cmd-2", "cmd-3"] {
        let answered = tokio::time::timeout(Duration::from_secs(5), client.next_response())
            .await
            .unwrap_or_else(|_| panic!("no response for {expected}"));
        match answered {
            ServerMessage::Response { id, ok, .. } => {
                assert_eq!(id, expected, "responses came back out of order");
                assert!(ok, "{expected} failed");
            }
            other => panic!("expected a response, got {other:?}"),
        }
    }

    daemon.fake_obs.shutdown();
}

/// An IPC client that sends commands without waiting for the answers.
///
/// `IpcClient` sends one command and reads until that command's response, which
/// cannot show what order the daemon *ran* things in. This writes all the
/// requests first and then reads the replies in the order they arrive on the
/// socket, which is exactly what the ordering test needs to see.
struct PipelinedClient {
    reader: tokio::io::BufReader<tokio::net::unix::OwnedReadHalf>,
    writer: tokio::net::unix::OwnedWriteHalf,
}

impl PipelinedClient {
    async fn connect(socket_path: &Path) -> Self {
        let stream = tokio::net::UnixStream::connect(socket_path).await.unwrap();
        let (reader, writer) = stream.into_split();
        Self {
            reader: tokio::io::BufReader::new(reader),
            writer,
        }
    }

    async fn send(&mut self, id: &str, command: CommandPayload) {
        use tokio::io::AsyncWriteExt;

        let frame = obsctl_rs::ipc::codec::encode(&ClientMessage::Command {
            id: id.to_string(),
            command,
        })
        .unwrap();
        self.writer.write_all(frame.as_bytes()).await.unwrap();
    }

    async fn next_response(&mut self) -> ServerMessage {
        use tokio::io::AsyncBufReadExt;

        let mut line = String::new();
        let read = self.reader.read_line(&mut line).await.unwrap();
        assert!(read > 0, "the daemon closed the connection");
        obsctl_rs::ipc::codec::decode::<ServerMessage>(&line).unwrap()
    }
}
