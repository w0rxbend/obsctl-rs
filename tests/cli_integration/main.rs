//! CLI integration tests: the real `obsctl` binary run as a child process.

#[path = "../support/mod.rs"]
mod support;

mod local;
mod proxy_without_server;
mod with_fake_daemon;

use assert_cmd::Command;
use tempfile::TempDir;

pub(crate) fn obsctl() -> Command {
    Command::cargo_bin("obsctl").unwrap()
}

pub(crate) fn temp_config(dir: &TempDir) -> std::path::PathBuf {
    dir.path().join("config.yml")
}

/// A config whose socket path names no running daemon.
pub(crate) fn config_with_socket(dir: &TempDir) -> std::path::PathBuf {
    // Socket parents must be owner-only. A default temp directory is 0755.
    support::fs::private_mode(dir.path());
    let sock = dir.path().join("obsctl-nonexistent-test.sock");
    let path = temp_config(dir);
    let yaml = format!("version: 1\nserver:\n  socket_path: {}\n", sock.display());
    std::fs::write(&path, yaml).unwrap();
    path
}
