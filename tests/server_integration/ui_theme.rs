//! `set_ui_theme` is a config edit: it writes `ui.theme` and leaves every
//! other setting, including a scene profile saved in the same file, in place.

use serde_json::json;
use tempfile::TempDir;

use crate::scene_profiles::commands::{read_config_from_disk, start_scene_profile_server};
use crate::support::ipc::send_ok;

#[tokio::test]
async fn set_ui_theme_keeps_a_scene_profile_saved_in_the_same_file() {
    let dir = TempDir::new().unwrap();
    let (mut client, config_path, _daemon) = start_scene_profile_server(&dir).await;

    send_ok(
        &mut client,
        "save_scene_profile",
        json!({ "target": "podcast", "hidden": ["Utility BG"] }),
    )
    .await;

    let result = send_ok(
        &mut client,
        "set_ui_theme",
        json!({ "theme": "solarized-dark" }),
    )
    .await;
    assert_eq!(result["message"], "theme set: solarized-dark");
    assert_eq!(result["action"], "theme_set");
    assert_eq!(result["target"], "solarized-dark");

    let on_disk = read_config_from_disk(&config_path);
    assert_eq!(on_disk.ui.theme, "solarized-dark");
    let names: Vec<&str> = on_disk
        .scene_profiles
        .iter()
        .map(|profile| profile.name.as_str())
        .collect();
    assert!(
        names.contains(&"podcast"),
        "the profile saved before the theme must still be in the file, got {names:?}"
    );
    assert!(
        names.contains(&"streaming"),
        "the profile that was already in the file must survive, got {names:?}"
    );

    send_ok(
        &mut client,
        "save_scene_profile",
        json!({ "target": "night", "hidden": ["Main"] }),
    )
    .await;
    let after_save = read_config_from_disk(&config_path);
    assert_eq!(
        after_save.ui.theme, "solarized-dark",
        "a later scene-profile save must not put the old theme back"
    );
    assert!(
        after_save
            .scene_profiles
            .iter()
            .any(|profile| profile.name == "night")
    );
}
