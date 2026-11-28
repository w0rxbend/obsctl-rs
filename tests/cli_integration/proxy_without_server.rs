//! Proxy commands with no daemon to talk to: exit 3 and say so.

use predicates::str::contains;
use tempfile::TempDir;

use crate::{config_with_socket, obsctl};

#[test]
fn status_without_server_exits_3() {
    let dir = TempDir::new().unwrap();
    let config = config_with_socket(&dir);

    obsctl()
        .args(["--config", config.to_str().unwrap(), "status"])
        .assert()
        .failure()
        .code(3)
        .stderr(contains("obsctl server is not running"));
}

#[test]
fn obs_status_without_server_exits_3() {
    let dir = TempDir::new().unwrap();
    let config = config_with_socket(&dir);

    obsctl()
        .args(["--config", config.to_str().unwrap(), "obs-status"])
        .assert()
        .failure()
        .code(3);
}

#[test]
fn server_status_without_server_exits_3() {
    let dir = TempDir::new().unwrap();
    let config = config_with_socket(&dir);

    obsctl()
        .args(["--config", config.to_str().unwrap(), "server-status"])
        .assert()
        .failure()
        .code(3);
}

#[test]
fn scene_without_server_exits_3() {
    let dir = TempDir::new().unwrap();
    let config = config_with_socket(&dir);

    obsctl()
        .args(["--config", config.to_str().unwrap(), "scene", "Main"])
        .assert()
        .failure()
        .code(3);
}

#[test]
fn mute_without_server_exits_3() {
    let dir = TempDir::new().unwrap();
    let config = config_with_socket(&dir);

    obsctl()
        .args(["--config", config.to_str().unwrap(), "mute", "Mic"])
        .assert()
        .failure()
        .code(3);
}

#[test]
fn scene_profile_without_server_exits_3() {
    let dir = TempDir::new().unwrap();
    let config = config_with_socket(&dir);

    // Every form reaches the daemon, so every form must fail the same way when
    // there is no daemon. That includes the argument-less one: it asks the
    // daemon which profile is active rather than answering from the config
    // file, so "no daemon" is a failure there too, not "nothing to do".
    for args in [
        vec!["scene-profile", "streaming"],
        vec!["scene-profile"],
        vec!["scene-profile", "--off"],
        vec!["scene-profile", "--delete", "night"],
        vec!["scene-profiles"],
    ] {
        let mut command = obsctl();
        command.args(["--config", config.to_str().unwrap()]);
        command.args(&args);
        command.assert().failure().code(3);
    }
}

#[test]
fn vol_without_server_exits_3() {
    let dir = TempDir::new().unwrap();
    let config = config_with_socket(&dir);

    obsctl()
        .args(["--config", config.to_str().unwrap(), "vol", "Mic", "70"])
        .assert()
        .failure()
        .code(3);
}
