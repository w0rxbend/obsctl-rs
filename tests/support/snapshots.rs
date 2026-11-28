//! Reading fields out of a snapshot the daemon sent as JSON.

use serde_json::Value;

/// The `hidden` flag the snapshot reports for one scene.
pub fn scene_hidden(snapshot: &Value, name: &str) -> bool {
    snapshot["scenes"]
        .as_array()
        .expect("scenes array")
        .iter()
        .find(|scene| scene["name"] == name)
        .unwrap_or_else(|| panic!("no scene named {name} in the snapshot"))["hidden"]
        .as_bool()
        .expect("hidden is a bool")
}

/// The scene names a snapshot says are visible, in the order it lists them —
/// which is what the TUI's Scenes panel renders and what the user is really
/// asking about.
pub fn visible_scenes(snapshot: &Value) -> Vec<String> {
    snapshot["scenes"]
        .as_array()
        .expect("scenes array")
        .iter()
        .filter(|scene| !scene["hidden"].as_bool().expect("hidden is a bool"))
        .map(|scene| scene["name"].as_str().expect("scene name").to_string())
        .collect()
}
