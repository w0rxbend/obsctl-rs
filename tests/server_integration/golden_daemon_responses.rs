//! Golden daemon replies: the fixtures client tests answer with.

use std::path::Path;

use serde_json::Value;
use tempfile::TempDir;

use crate::commands_characterization::start_characterization_daemon;
use crate::scene_profiles::commands::start_scene_profile_server;
use crate::support::daemon::TestDaemon;
use crate::support::ipc::send_ok;

/// Fields whose value differs per run, pinned to one valid value of their type
/// so the fixtures stay deserializable.
const VOLATILE_FIELDS: &[(&str, &str)] = &[
    ("updated_at", "\"2026-01-01T00:00:00Z\""),
    ("pid", "4242"),
    ("uptime_seconds", "0"),
    ("socket_path", "\"/run/user/1000/obsctl/obsctl.sock\""),
];

fn normalize_volatile(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, field) in map.iter_mut() {
                match VOLATILE_FIELDS.iter().find(|(name, _)| name == key) {
                    Some((_, pinned)) => *field = serde_json::from_str(pinned).unwrap(),
                    None => normalize_volatile(field),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(normalize_volatile),
        _ => {}
    }
}

/// Compare a reply with `tests/fixtures/ipc/responses/<name>.json`, or write
/// the file when `OBSCTL_BLESS=1`.
fn assert_golden(name: &str, mut reply: Value) {
    normalize_volatile(&mut reply);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ipc/responses")
        .join(format!("{name}.json"));
    let rendered = format!("{}\n", serde_json::to_string_pretty(&reply).unwrap());
    if std::env::var_os("OBSCTL_BLESS").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, rendered).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("missing {}; run with OBSCTL_BLESS=1", path.display()));
    assert_eq!(
        rendered, expected,
        "the daemon's {name} reply changed; review it, then re-bless with OBSCTL_BLESS=1"
    );
}

#[tokio::test]
async fn golden_replies_of_the_daemon_without_obs() {
    let dir = TempDir::new().unwrap();
    let daemon = TestDaemon::new(&dir).start().await;
    let mut client = daemon.client().await;

    for (fixture, command) in [
        ("get_snapshot", "get_snapshot"),
        ("get_obs_status", "get_obs_status"),
        ("get_server_status", "get_server_status"),
    ] {
        assert_golden(fixture, send_ok(&mut client, command, Value::Null).await);
    }
}

#[tokio::test]
async fn golden_replies_of_obs_commands() {
    let dir = TempDir::new().unwrap();
    let (daemon, fake_obs) = start_characterization_daemon(&dir).await;
    let mut client = daemon.client().await;

    for (fixture, command, args) in [
        (
            "set_scene",
            "set_scene",
            serde_json::json!({ "target": "Main" }),
        ),
        ("mute", "mute", serde_json::json!({ "target": "Mic" })),
        (
            "set_volume",
            "set_volume",
            serde_json::json!({ "target": "Mic", "percent": 70 }),
        ),
    ] {
        assert_golden(fixture, send_ok(&mut client, command, args).await);
    }
    fake_obs.shutdown();
}

#[tokio::test]
async fn golden_replies_of_scene_profile_commands() {
    let dir = TempDir::new().unwrap();
    let (mut client, _config_path, _daemon) = start_scene_profile_server(&dir).await;

    for (fixture, command, args) in [
        (
            "set_scene_profile",
            "set_scene_profile",
            serde_json::json!({ "target": "streaming" }),
        ),
        ("list_scene_profiles", "list_scene_profiles", Value::Null),
        ("clear_scene_profile", "clear_scene_profile", Value::Null),
        (
            "delete_scene_profile",
            "delete_scene_profile",
            serde_json::json!({ "target": "streaming" }),
        ),
    ] {
        assert_golden(fixture, send_ok(&mut client, command, args).await);
    }
}
