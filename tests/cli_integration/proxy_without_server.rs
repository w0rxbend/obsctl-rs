//! Proxy commands with no daemon to talk to: exit 3 and say so.

use predicates::prelude::PredicateBooleanExt as _;
use predicates::str::contains;
use tempfile::TempDir;

use crate::{config_with_socket, obsctl, temp_config};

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

/// `--json` still prints the failure envelope when the config cannot be
/// loaded. Scripts get `CONFIG_INVALID` and exit 2, not an empty stdout
/// and the generic exit 1.
#[test]
fn json_flag_wraps_config_load_failure_in_envelope() {
    let dir = crate::support::fs::private_tempdir();
    let config = temp_config(&dir);
    std::fs::write(&config, "version: 99\n").unwrap();

    let assert = obsctl()
        .args(["--json", "--config", config.to_str().unwrap(), "status"])
        .assert()
        .failure()
        .code(2)
        .stderr(predicates::str::is_empty());

    let parsed: serde_json::Value =
        serde_json::from_slice(assert.get_output().stdout.trim_ascii()).unwrap();
    assert_eq!(parsed["ok"], false);
    assert_eq!(parsed["result"], serde_json::Value::Null);
    assert_eq!(parsed["error"]["code"], "CONFIG_INVALID");
    assert_eq!(parsed["exit_code"], 2);
    assert_eq!(
        parsed["error"]["message"],
        "config invalid: unsupported config version: 99"
    );
}

/// The same config failure without `--json` is one stderr line and exit 2.
/// It is not the generic local failure (exit 1).
#[test]
fn config_load_failure_without_json_uses_the_config_exit_code() {
    let dir = crate::support::fs::private_tempdir();
    let config = temp_config(&dir);
    std::fs::write(&config, "version: 99\n").unwrap();

    obsctl()
        .args(["--config", config.to_str().unwrap(), "status"])
        .assert()
        .failure()
        .code(2)
        .stdout(predicates::str::is_empty())
        .stderr(contains(
            "error: config invalid: unsupported config version: 99",
        ));
}

/// A target with a control character never reaches the daemon. It is a
/// command-parse failure (exit 5, `COMMAND_PARSE_ERROR`), not a config error
/// (exit 2) and not a missing daemon (exit 3).
#[test]
fn malformed_scene_target_is_a_command_parse_error() {
    let dir = TempDir::new().unwrap();
    let config = config_with_socket(&dir);

    let assert = obsctl()
        .args([
            "--json",
            "--config",
            config.to_str().unwrap(),
            "scene",
            "main\t",
        ])
        .assert()
        .failure()
        .code(5)
        .stderr(predicates::str::is_empty());

    let parsed: serde_json::Value =
        serde_json::from_slice(assert.get_output().stdout.trim_ascii()).unwrap();
    assert_eq!(parsed["ok"], false);
    assert_eq!(parsed["result"], serde_json::Value::Null);
    assert_eq!(parsed["error"]["code"], "COMMAND_PARSE_ERROR");
    assert_eq!(parsed["exit_code"], 5);
    let message = parsed["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("control characters"),
        "unexpected message: {message}"
    );
    assert!(
        !message.contains("config invalid"),
        "a typed target must not be reported as a config error: {message}"
    );
}

/// A socket path the client refuses to use is reported as such, not as a
/// daemon that is not running: the user would otherwise go start a daemon
/// that is already up.
#[test]
fn a_socket_path_that_is_not_a_socket_says_so() {
    let dir = TempDir::new().unwrap();
    // The parent check runs before the file-type check.
    crate::support::fs::private_mode(dir.path());
    let not_a_socket = dir.path().join("obsctl.sock");
    std::fs::write(&not_a_socket, "").unwrap();
    let config = temp_config(&dir);
    std::fs::write(
        &config,
        format!(
            "version: 1\nserver:\n  socket_path: {}\n",
            not_a_socket.display()
        ),
    )
    .unwrap();

    obsctl()
        .args(["--config", config.to_str().unwrap(), "status"])
        .assert()
        .failure()
        .code(3)
        .stderr(contains("not a Unix socket").and(contains("not running").not()));
}
