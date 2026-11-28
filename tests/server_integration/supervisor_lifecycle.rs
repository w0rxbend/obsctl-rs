//! The OBS supervisor's connect loop and its shutdown.

use std::time::Duration;

use tempfile::TempDir;

use crate::support::daemon::TestDaemon;
use crate::support::fake_obs_server::spawn_silent_obs;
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
