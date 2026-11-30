//! A second daemon on a socket another process already claimed.

use std::time::Duration;

use obsctl_rs::error::ObsctlError;
use obsctl_rs::server::daemon;
use obsctl_rs::server::options::ServerOptions;

use crate::support::fs::private_tempdir;

#[tokio::test]
async fn a_second_daemon_on_the_same_socket_exits_nonzero() {
    let dir = private_tempdir();
    let socket = dir.path().join("obsctl.sock");
    let config_path = dir.path().join("config.yml");
    let yaml = format!(
        "version: 1\nconnection:\n  password_env: \"\"\nserver:\n  socket_path: \"{}\"\n",
        socket.display()
    );
    std::fs::write(&config_path, yaml).unwrap();

    let _held = obsctl_rs::ipc::socket_path::prepare(&socket)
        .await
        .expect("the first daemon holds the instance lock");

    let code = tokio::time::timeout(
        Duration::from_secs(3),
        daemon::run(ServerOptions {
            config_path: Some(config_path),
        }),
    )
    .await
    .expect("the second daemon must fail fast instead of starting");

    assert_eq!(
        code,
        ObsctlError::IpcConnectionFailed(String::new()).exit_code()
    );
}
