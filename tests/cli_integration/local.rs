//! Commands the CLI runs on its own: init, validate-config, help, version.

use predicates::prelude::PredicateBooleanExt as _;
use predicates::str::contains;
use tempfile::TempDir;

use crate::{config_with_socket, obsctl, temp_config};

#[test]
fn init_creates_config() {
    let dir = TempDir::new().unwrap();
    let path = temp_config(&dir);

    obsctl()
        .args(["--config", path.to_str().unwrap(), "init"])
        .assert()
        .success()
        .stdout(contains("Initialized config"));

    assert!(path.exists(), "config file should exist after init");
}

#[test]
fn init_fails_without_force_when_config_exists() {
    let dir = TempDir::new().unwrap();
    let path = temp_config(&dir);

    // First init succeeds.
    obsctl()
        .args(["--config", path.to_str().unwrap(), "init"])
        .assert()
        .success();

    // Second init without --force fails.
    obsctl()
        .args(["--config", path.to_str().unwrap(), "init"])
        .assert()
        .failure()
        .stderr(contains("--force"));
}

#[test]
fn init_force_overwrites_existing_config() {
    let dir = TempDir::new().unwrap();
    let path = temp_config(&dir);

    obsctl()
        .args(["--config", path.to_str().unwrap(), "init"])
        .assert()
        .success();

    obsctl()
        .args(["--config", path.to_str().unwrap(), "--force", "init"])
        .assert()
        .success();
}

#[test]
fn validate_config_passes_for_default() {
    let dir = TempDir::new().unwrap();
    let path = temp_config(&dir);

    obsctl()
        .args(["--config", path.to_str().unwrap(), "init"])
        .assert()
        .success();

    obsctl()
        .env("OBS_WEBSOCKET_PASSWORD", "testpassword")
        .args(["--config", path.to_str().unwrap(), "validate-config"])
        .assert()
        .success()
        .stdout(contains("valid"));
}

#[test]
fn validate_config_fails_for_missing_file() {
    let dir = TempDir::new().unwrap();
    let path = temp_config(&dir);

    obsctl()
        .args(["--config", path.to_str().unwrap(), "validate-config"])
        .assert()
        .failure()
        .code(2);
}

#[test]
fn validate_config_fails_for_bad_yaml() {
    let dir = TempDir::new().unwrap();
    let path = temp_config(&dir);
    std::fs::write(&path, "version: [\n").unwrap();

    obsctl()
        .args(["--config", path.to_str().unwrap(), "validate-config"])
        .assert()
        .failure()
        .code(2);
}

#[test]
fn validate_config_rejects_bad_version() {
    let dir = TempDir::new().unwrap();
    let path = temp_config(&dir);
    let yaml = "version: 99\n";
    std::fs::write(&path, yaml).unwrap();

    obsctl()
        .args(["--config", path.to_str().unwrap(), "validate-config"])
        .assert()
        .failure()
        .code(2);
}

#[test]
fn help_flag_works() {
    obsctl()
        .arg("--help")
        .assert()
        .success()
        .stdout(contains("obsctl"));
}

#[test]
fn version_flag_works() {
    obsctl().arg("--version").assert().success();
}

#[test]
fn volume_alias_works() {
    let dir = TempDir::new().unwrap();
    let config = config_with_socket(&dir);

    // `volume` is an alias for `vol`, should fail with exit 3 (no server), not 5 (parse error).
    obsctl()
        .args(["--config", config.to_str().unwrap(), "volume", "Mic", "50"])
        .assert()
        .failure()
        .code(3);
}

/// A config the TUI cannot load is a generic local failure (exit 1). The TUI
/// does not print the `--json` envelope. A failure returned by the TUI itself
/// uses `ObsctlError::exit_code()` instead of a fixed 1.
#[test]
fn tui_config_load_failure_is_a_generic_local_failure() {
    let dir = crate::support::fs::private_tempdir();
    let path = temp_config(&dir);
    std::fs::write(&path, "version: 99\n").unwrap();

    obsctl()
        .args(["--json", "--config", path.to_str().unwrap(), "tui"])
        .assert()
        .failure()
        .code(1)
        .stdout(predicates::str::is_empty())
        .stderr(contains("failed to load config").and(contains("unsupported config version: 99")));
}

/// `obsctl server` reports a config it cannot load with the exit code of the
/// failure's own class (README, Exit Codes), not one code for every failure.
#[test]
fn server_exit_code_follows_the_config_load_failure() {
    let dir = TempDir::new().unwrap();

    let invalid = dir.path().join("invalid.yml");
    std::fs::write(&invalid, "version: 99\n").unwrap();
    obsctl()
        .args([
            "--config",
            invalid.to_str().unwrap(),
            "server",
            "--headless",
        ])
        .assert()
        .failure()
        .code(2);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let unreadable = dir.path().join("unreadable.yml");
        std::fs::write(&unreadable, "version: 1\n").unwrap();
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
        // An I/O failure is a generic failure (1), not a config error (2).
        if std::fs::read(&unreadable).is_err() {
            obsctl()
                .args([
                    "--config",
                    unreadable.to_str().unwrap(),
                    "server",
                    "--headless",
                ])
                .assert()
                .failure()
                .code(1);
        }
    }
}
