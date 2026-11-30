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

/// `--force` is a global flag, but only `init` reads it. Help must say so.
/// Other commands accept the flag and ignore it; that is the kept behavior.
#[test]
fn force_help_says_it_applies_to_init_only() {
    obsctl()
        .arg("--help")
        .assert()
        .success()
        .stdout(contains("Overwrite an existing config (init only)"));
}

/// `--json` is a global flag, but only proxy commands read it.
#[test]
fn json_help_says_other_commands_ignore_it() {
    obsctl()
        .arg("--help")
        .assert()
        .success()
        .stdout(contains("other commands ignore it"));
}

/// README is the contract for the two facts this task keeps instead of
/// changing: ignored global flags, and exit code 2 shared with clap.
#[test]
fn readme_documents_ignored_globals_and_exit_code_2_collision() {
    let readme = include_str!("../../README.md");
    assert!(
        readme.contains("Only `init` reads `--force`"),
        "README must say other commands ignore --force"
    );
    assert!(
        readme.contains("accept `--json` and ignore it"),
        "README must say non-proxy commands ignore --json"
    );
    assert!(
        readme.contains("usage error also exits 2"),
        "README must document the clap exit-code 2 collision"
    );
}

/// A malformed command line exits 2, clap's usage code, which is the same
/// number as a config error. `--json` does not wrap that failure: stdout
/// stays empty and the message is clap's text on stderr.
#[test]
fn clap_usage_error_exits_2_without_json_envelope() {
    obsctl()
        .args(["--json", "--not-a-flag"])
        .assert()
        .failure()
        .code(2)
        .stdout(predicates::str::is_empty())
        .stderr(contains("unexpected argument"));

    obsctl()
        .args(["--json", "scene"])
        .assert()
        .failure()
        .code(2)
        .stdout(predicates::str::is_empty())
        .stderr(contains("required arguments"));

    obsctl()
        .args(["vol", "Mic", "101"])
        .assert()
        .failure()
        .code(2)
        .stdout(predicates::str::is_empty())
        .stderr(contains("not in 0..=100"));
}

/// `init` is the only command that reads `--force`. `--json` on `init` stays
/// the human sentence, not an envelope.
#[test]
fn init_honors_force_and_ignores_json() {
    let dir = TempDir::new().unwrap();
    let path = temp_config(&dir);

    obsctl()
        .args(["--config", path.to_str().unwrap(), "init"])
        .assert()
        .success();

    obsctl()
        .args(["--json", "--config", path.to_str().unwrap(), "init"])
        .assert()
        .failure()
        .code(1)
        .stdout(predicates::str::is_empty())
        .stderr(contains("--force"));

    obsctl()
        .args([
            "--json",
            "--force",
            "--config",
            path.to_str().unwrap(),
            "init",
        ])
        .assert()
        .success()
        .stdout(contains("Initialized config"))
        .stderr(predicates::str::is_empty());
}

/// `validate-config` accepts `--json` and `--force` and does not use either.
/// A bad file is still a config error (exit 2) on stderr, not a JSON envelope
/// and not a usage error.
#[test]
fn validate_config_ignores_json_and_force() {
    let dir = TempDir::new().unwrap();
    let path = temp_config(&dir);
    std::fs::write(&path, "version: [\n").unwrap();

    obsctl()
        .args([
            "--json",
            "--force",
            "--config",
            path.to_str().unwrap(),
            "validate-config",
        ])
        .assert()
        .failure()
        .code(2)
        .stdout(predicates::str::is_empty())
        .stderr(contains("config invalid"));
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
