//! Everything the TUI sends to the daemon, and how it renders what comes
//! back.
//!
//! The TUI is an IPC client like the CLI: it never opens a WebSocket to OBS
//! itself. Keeping the payload building, the target validation, and the
//! one-line reply rendering together means the rules about what may be put on
//! the wire are read in one place rather than beside the key bindings that
//! happen to use them.

mod palette;
mod replies;
mod requests;
mod scene_profiles;
pub mod session;
mod theme_persistence;

pub(in crate::tui) use palette::{PaletteOutcome, dispatch_palette_command};
pub(in crate::tui) use requests::{ReplyStyle, send_set_volume, send_simple_with_target};
pub(in crate::tui) use scene_profiles::{
    activate_scene_profile, clear_scene_profile, save_and_maybe_activate_scene_profile,
};
pub(in crate::tui) use theme_persistence::persist_theme_choice;

#[cfg(test)]
mod tests {
    use super::palette::command_to_payload;
    use super::requests::ReplyStyle;
    use super::scene_profiles::{SaveFollowUp, SceneProfileReply, save_follow_up};
    use crate::support::validation::MAX_TARGET_TOKEN_LENGTH;
    use crate::tui::palette::command::Command;
    use rust_i18n::t;
    use serde_json::json;

    /// A reply with neither a `message` nor a payload is acknowledged with the
    /// translated string, never a hard-coded literal — so dropping the key
    /// fails here rather than showing English inside a translated TUI.
    #[test]
    fn acknowledge_falls_back_to_the_translated_ok_line() {
        assert_eq!(
            ReplyStyle::Acknowledge.describe_success_with(None, &t!("tui.daemon.ok")),
            t!("tui.daemon.ok")
        );
    }

    #[test]
    fn command_to_payload_rejects_invalid_target_values() {
        let cmd = Command::SetScene {
            target: "  \t\n  ".to_string(),
        };
        assert!(command_to_payload(cmd).is_err());

        let cmd = Command::Mute {
            target: "Mic\nInput".to_string(),
        };
        assert!(command_to_payload(cmd).is_err());
    }

    #[test]
    fn command_to_payload_sanitizes_target_whitespace() {
        let cmd = Command::ToggleMute {
            target: "  Mic  ".to_string(),
        };
        let payload = command_to_payload(cmd).unwrap();
        assert_eq!(payload.name, "toggle_mute");
        assert_eq!(
            payload.args.get("target").and_then(|v| v.as_str()).unwrap(),
            "Mic"
        );
    }

    /// The palette's two scene-profile commands, which are `set_scene_profile`
    /// and `clear_scene_profile` on the wire — never `set_profile`, which is
    /// the OBS profile.
    #[test]
    fn command_to_payload_maps_the_scene_profile_commands() {
        let payload = command_to_payload(Command::SetSceneProfile {
            target: " streaming ".to_string(),
        })
        .unwrap();
        assert_eq!(payload.name, "set_scene_profile");
        assert_eq!(
            payload.args.get("target").and_then(|v| v.as_str()).unwrap(),
            "streaming"
        );

        let payload = command_to_payload(Command::ClearSceneProfile).unwrap();
        assert_eq!(payload.name, "clear_scene_profile");
    }

    #[test]
    fn command_to_payload_rejects_excessive_target_length() {
        let cmd = Command::SetVolume {
            target: "a".repeat(MAX_TARGET_TOKEN_LENGTH + 1),
            percent: 50,
        };
        assert!(command_to_payload(cmd).is_err());
    }

    #[test]
    fn command_to_payload_rejects_volume_percent_out_of_range() {
        let cmd = Command::SetVolume {
            target: "Mic".to_string(),
            percent: 101,
        };
        assert!(command_to_payload(cmd).is_err());
    }

    /// The exact payload `server::commands::cmd_save_scene_profile`
    /// answers a creating save with.
    fn created_save_reply() -> serde_json::Value {
        json!({
            "message": "scene profile saved: streaming",
            "hidden": 6,
            "created": true,
            "renamed": false,
            "warnings": [],
        })
    }

    /// A scene profile hides scenes, so the one number worth putting on the
    /// status line is how many of them just left the list. It comes from the
    /// reply's own field, never from parsing the daemon's English sentence.
    #[test]
    fn the_status_line_names_the_profile_and_counts_what_it_hides() {
        let payload = created_save_reply();
        let reply = SceneProfileReply::parse(Some(&payload));

        let line = reply.saved_and_activated_line("streaming");
        assert!(line.contains("streaming"), "got {line:?}");
        assert!(line.contains('6'), "got {line:?}");
        assert!(
            !line.to_lowercase().contains("warning"),
            "a clean save must not mention warnings, got {line:?}"
        );
    }

    /// The `warnings` array used to be dropped on the floor, so a config the
    /// daemon had just complained about looked exactly like a clean one.
    #[test]
    fn config_warnings_are_counted_onto_the_status_line() {
        let payload = json!({
            "message": "scene profile set: streaming",
            "hidden": 6,
            "warnings": ["ui.theme is not a known theme", "obs.port is unusual"],
        });
        let reply = SceneProfileReply::parse(Some(&payload));

        let line = reply.activated_line("streaming");
        assert!(
            line.contains('6'),
            "still counts the hidden scenes: {line:?}"
        );
        assert!(line.contains('2'), "and the warnings: {line:?}");
        assert!(line.to_lowercase().contains("warning"), "got {line:?}");
    }

    /// A reply that has lost or renamed a field still has to produce a line:
    /// the change happened, and silence is the failure this reporting exists
    /// to remove.
    #[test]
    fn a_reply_without_the_expected_fields_still_produces_a_line() {
        let reply = SceneProfileReply::parse(Some(&json!({ "message": "done" })));
        assert!(!reply.created);
        let line = reply.activated_line("streaming");
        assert!(line.contains("streaming"), "got {line:?}");

        let line = SceneProfileReply::parse(None).activated_line("streaming");
        assert!(line.contains("streaming"), "got {line:?}");
    }

    /// Saving the profile that is *already* switched on re-resolves the scene
    /// list as it writes, so the dashboard moves while the status line is
    /// being drawn. The line used to say "the active profile is unchanged" for
    /// this case, which is true of the pointer and false of everything the
    /// user was looking at.
    #[test]
    fn saving_the_active_scene_profile_says_the_scene_list_just_moved() {
        let payload = json!({
            "message": "scene profile saved: streaming",
            "hidden": 2,
            "listed": 2,
            "created": false,
            "renamed": false,
            "active": true,
            "warnings": [],
        });
        let SaveFollowUp::Done(line) =
            save_follow_up("streaming", &SceneProfileReply::parse(Some(&payload)))
        else {
            panic!("a save never switches a profile on, not even the active one");
        };
        assert!(line.contains("streaming"), "got {line:?}");
        assert!(line.contains('2'), "got {line:?}");
        assert!(
            !line.contains("unchanged"),
            "the scene list did change: {line:?}"
        );

        // The same save of a profile that is *not* in effect changes nothing
        // on screen, and that is the sentence it gets.
        let mut payload = payload;
        payload["active"] = json!(false);
        let SaveFollowUp::Done(line) =
            save_follow_up("streaming", &SceneProfileReply::parse(Some(&payload)))
        else {
            panic!("editing an existing profile must not change which one is active");
        };
        assert!(
            line.contains("unchanged"),
            "an inactive profile's save moves nothing: {line:?}"
        );
    }

    /// The rule the whole create flow turns on: a profile that did not exist
    /// before the keypress gets switched on, and an edit of one that did is
    /// left alone — which is why the edit's line has to say that the active
    /// profile did not change, or an unmoved scene list reads as a failed
    /// save.
    #[test]
    fn only_a_newly_created_scene_profile_is_switched_on_after_saving() {
        let payload = created_save_reply();
        let created = SceneProfileReply::parse(Some(&payload));
        assert!(matches!(
            save_follow_up("streaming", &created),
            SaveFollowUp::Activate
        ));

        let payload = json!({
            "message": "scene profile saved: streaming",
            "hidden": 6,
            "created": false,
            "renamed": false,
            "warnings": [],
        });
        let edited = SceneProfileReply::parse(Some(&payload));
        let SaveFollowUp::Done(line) = save_follow_up("streaming", &edited) else {
            panic!("editing an existing profile must not change which one is active");
        };
        assert!(line.contains("streaming"), "got {line:?}");
        assert!(line.contains('6'), "got {line:?}");
    }
}
