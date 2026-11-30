//! The IPC wire protocol: the published language between the daemon and its
//! clients. One file per concept; every item is re-exported here, so
//! `ipc::protocol::X` paths are unchanged.

mod command;
mod envelope;
mod error_code;
mod events;
mod limits;
mod replies;
mod token;
mod topic;

pub use command::*;
pub use envelope::*;
pub use error_code::*;
pub use events::*;
pub use limits::*;
pub use replies::*;
pub use token::*;
pub use topic::*;

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use serde::Serialize;
    use serde_json::Value;
    use time::OffsetDateTime;

    use crate::error::{ObsctlError, public_error_code};

    use super::*;
    use crate::snapshot::{AudioState, ObsSnapshot, SceneProfileState, SceneState};
    use crate::support::redaction::REDACTED_SECRET;
    use serde_json::json;
    use time::macros::datetime;

    /// The five command replies below carry a public wire shape: these tests
    /// pin the exact key sets, null-valued keys included, so a renamed or
    /// dropped field fails here instead of at a client.
    fn assert_keys(value: &Value, expected: &[&str]) {
        let mut actual: Vec<&str> = value
            .as_object()
            .expect("result serializes to a JSON object")
            .keys()
            .map(String::as_str)
            .collect();
        actual.sort_unstable();
        let mut expected: Vec<&str> = expected.to_vec();
        expected.sort_unstable();
        assert_eq!(actual, expected);
    }

    #[test]
    fn dump_config_result_matches_wire_shape() {
        let value = serde_json::to_value(DumpConfigResult {
            message: "config dumped: 2 scenes, 1 inputs".to_string(),
            action: reply_action::CONFIG_DUMPED.to_string(),
            target: None,
            merge_base_error: None,
            reload_failed: false,
            warnings: vec![],
            reload_error: None,
            scenes: 2,
            inputs: 1,
        })
        .unwrap();
        assert_eq!(
            value,
            json!({
                "message": "config dumped: 2 scenes, 1 inputs",
                "action": "config_dumped",
                "target": null,
                "merge_base_error": null,
                "reload_failed": false,
                "warnings": [],
                "reload_error": null,
                "scenes": 2,
                "inputs": 1,
            })
        );
        assert_keys(
            &value,
            &[
                "message",
                "action",
                "target",
                "merge_base_error",
                "reload_failed",
                "warnings",
                "reload_error",
                "scenes",
                "inputs",
            ],
        );
    }

    #[test]
    fn dump_config_result_reports_errors() {
        let value = serde_json::to_value(DumpConfigResult {
            message: "config dumped: 0 scenes, 0 inputs".to_string(),
            action: reply_action::CONFIG_DUMPED.to_string(),
            target: None,
            merge_base_error: Some("unreadable base".to_string()),
            reload_failed: true,
            warnings: vec!["unknown scene".to_string()],
            reload_error: Some("parse failed".to_string()),
            scenes: 0,
            inputs: 0,
        })
        .unwrap();
        assert_eq!(
            value,
            json!({
                "message": "config dumped: 0 scenes, 0 inputs",
                "action": "config_dumped",
                "target": null,
                "merge_base_error": "unreadable base",
                "reload_failed": true,
                "warnings": ["unknown scene"],
                "reload_error": "parse failed",
                "scenes": 0,
                "inputs": 0,
            })
        );
    }

    #[test]
    fn set_scene_profile_result_matches_wire_shape() {
        let value = serde_json::to_value(SetSceneProfileResult {
            message: "scene profile set: Stream".to_string(),
            action: reply_action::SCENE_PROFILE_SET.to_string(),
            target: Some("Stream".to_string()),
            hidden: 2,
            listed: 3,
            warnings: vec!["unknown scene: Old".to_string()],
        })
        .unwrap();
        assert_eq!(
            value,
            json!({
                "message": "scene profile set: Stream",
                "action": "scene_profile_set",
                "target": "Stream",
                "hidden": 2,
                "listed": 3,
                "warnings": ["unknown scene: Old"],
            })
        );
        assert_keys(
            &value,
            &[
                "message", "action", "target", "hidden", "listed", "warnings",
            ],
        );
    }

    #[test]
    fn save_scene_profile_result_matches_wire_shape() {
        let value = serde_json::to_value(SaveSceneProfileResult {
            message: "scene profile saved: Stream".to_string(),
            action: reply_action::SCENE_PROFILE_SAVED.to_string(),
            target: Some("Stream".to_string()),
            hidden: 1,
            listed: 1,
            created: true,
            renamed: false,
            active: true,
            warnings: vec![],
        })
        .unwrap();
        assert_eq!(
            value,
            json!({
                "message": "scene profile saved: Stream",
                "action": "scene_profile_saved",
                "target": "Stream",
                "hidden": 1,
                "listed": 1,
                "created": true,
                "renamed": false,
                "active": true,
                "warnings": [],
            })
        );
        assert_keys(
            &value,
            &[
                "message", "action", "target", "hidden", "listed", "created", "renamed", "active",
                "warnings",
            ],
        );
    }

    #[test]
    fn delete_scene_profile_result_matches_wire_shape() {
        let value = serde_json::to_value(DeleteSceneProfileResult {
            message: "scene profile deleted: Stream".to_string(),
            action: reply_action::SCENE_PROFILE_DELETED.to_string(),
            target: Some("Stream".to_string()),
            deactivated: true,
        })
        .unwrap();
        assert_eq!(
            value,
            json!({
                "message": "scene profile deleted: Stream",
                "action": "scene_profile_deleted",
                "target": "Stream",
                "deactivated": true,
            })
        );
        assert_keys(&value, &["message", "action", "target", "deactivated"]);
    }

    #[test]
    fn scene_profile_listing_matches_wire_shape() {
        let value = serde_json::to_value(SceneProfileListing {
            active: None,
            profiles: vec![SceneProfileEntry {
                name: "Stream".to_string(),
                hidden: vec!["BRB".to_string()],
            }],
        })
        .unwrap();
        assert_eq!(
            value,
            json!({
                "active": null,
                "profiles": [{ "name": "Stream", "hidden": ["BRB"] }],
            })
        );
        assert_keys(&value, &["active", "profiles"]);
        assert_keys(&value["profiles"][0], &["name", "hidden"]);
    }

    // Compile-time exhaustiveness guards: fail to compile when a new variant is
    // added without updating this match, forcing the test cases to be updated too.
    #[allow(dead_code)]
    fn _obs_event_payload_variant_guard(p: ObsEventPayload) {
        match p {
            ObsEventPayload::CurrentProgramSceneChanged { .. } => {}
            ObsEventPayload::SceneListChanged => {}
            ObsEventPayload::InputCreated { .. } => {}
            ObsEventPayload::InputRemoved { .. } => {}
            ObsEventPayload::InputMuteStateChanged { .. } => {}
            ObsEventPayload::InputVolumeChanged { .. } => {}
            ObsEventPayload::InputVolumeMeters { .. } => {}
            ObsEventPayload::StreamStateChanged { .. } => {}
            ObsEventPayload::RecordStateChanged { .. } => {}
            ObsEventPayload::CurrentProfileChanged { .. } => {}
            ObsEventPayload::ProfileListChanged => {}
            ObsEventPayload::CurrentSceneCollectionChanged { .. } => {}
            ObsEventPayload::SceneCollectionListChanged => {}
        }
    }

    /// Compile-time guard: a new `ServerCommand` variant fails to compile here
    /// until it is added to the match, which is the prompt to add its row to
    /// `COMMANDS` too. `every_command_has_a_spec` then proves the row exists.
    #[allow(dead_code)]
    fn _server_command_variant_guard(c: ServerCommand) {
        match c {
            ServerCommand::Ping => {}
            ServerCommand::GetServerStatus => {}
            ServerCommand::GetObsStatus => {}
            ServerCommand::GetSnapshot => {}
            ServerCommand::SetScene => {}
            ServerCommand::SetProfile => {}
            ServerCommand::SetSceneCollection => {}
            ServerCommand::Mute => {}
            ServerCommand::Unmute => {}
            ServerCommand::ToggleMute => {}
            ServerCommand::SetVolume => {}
            ServerCommand::ValidateConfig => {}
            ServerCommand::ReloadConfig => {}
            ServerCommand::ReconnectObs => {}
            ServerCommand::ShutdownServer => {}
            ServerCommand::DumpConfig => {}
            ServerCommand::ToggleStream => {}
            ServerCommand::ToggleRecord => {}
            ServerCommand::SetSceneProfile => {}
            ServerCommand::ClearSceneProfile => {}
            ServerCommand::SaveSceneProfile => {}
            ServerCommand::DeleteSceneProfile => {}
            ServerCommand::ListSceneProfiles => {}
            ServerCommand::SetUiTheme => {}
        }
    }

    #[test]
    fn every_command_has_a_spec_and_round_trips_through_its_name() {
        const SERVER_COMMAND_VARIANT_COUNT: usize = 24;
        assert_eq!(COMMANDS.len(), SERVER_COMMAND_VARIANT_COUNT);

        for spec in COMMANDS {
            // `name()` panics if a variant has no row, so this exercises the
            // lookup in both directions for every command.
            assert_eq!(spec.command.name(), spec.name);
            assert_eq!(ServerCommand::parse(spec.name), Some(spec.command));
            assert!(
                validate_command_name(spec.name).is_ok(),
                "{} is not a legal wire name",
                spec.name
            );
        }

        let names: HashSet<&str> = COMMANDS.iter().map(|spec| spec.name).collect();
        assert_eq!(names.len(), COMMANDS.len(), "duplicate command name");
    }

    #[test]
    fn command_payload_constructors_use_the_shared_vocabulary() {
        assert_eq!(
            CommandPayload::simple(ServerCommand::Ping).name,
            ServerCommand::Ping.name()
        );

        let payload = CommandPayload::with_target(ServerCommand::SetScene, "Main");
        assert_eq!(payload.name, "set_scene");
        assert_eq!(payload.args["target"], "Main");

        let payload = CommandPayload::set_ui_theme("solarized-dark");
        assert_eq!(payload.name, "set_ui_theme");
        assert_eq!(payload.args["theme"], "solarized-dark");

        let payload = CommandPayload::set_volume("Mic", 42);
        assert_eq!(payload.name, "set_volume");
        assert_eq!(payload.args["target"], "Mic");
        assert_eq!(payload.args["percent"], 42);

        let payload = CommandPayload::save_scene_profile(
            "streaming",
            &["Utility BG".to_string(), "Overlay Src".to_string()],
            None,
        );
        assert_eq!(payload.name, "save_scene_profile");
        assert_eq!(payload.args["target"], "streaming");
        assert_eq!(payload.args["hidden"], json!(["Utility BG", "Overlay Src"]));
        assert_eq!(payload.args.get(RENAME_FROM), None);
    }

    /// The one command whose payload carries a list. Pinned verbatim because
    /// the array — its key, and the fact that it sits beside `target` in the
    /// flattened command object rather than under a nested `args` — is the
    /// part of the wire contract a client could otherwise guess wrong.
    #[test]
    fn save_scene_profile_request_wire_json_is_stable() {
        let message = ClientMessage::Command {
            id: "req-000007".to_string(),
            command: CommandPayload::save_scene_profile(
                "streaming",
                &["Utility BG".to_string(), "Overlay Src".to_string()],
                None,
            ),
        };

        assert_wire_json(
            &message,
            r#"{"type":"command","id":"req-000007","command":{"name":"save_scene_profile","hidden":["Utility BG","Overlay Src"],"target":"streaming"}}"#,
            json!({
                "type": "command",
                "id": "req-000007",
                "command": {
                    "name": "save_scene_profile",
                    "target": "streaming",
                    "hidden": ["Utility BG", "Overlay Src"]
                }
            }),
        );
    }

    /// An empty list is still a list: `save_scene_profile` declares `hidden`
    /// as a required argument, so "this profile hides nothing" travels as `[]`
    /// rather than as a missing key.
    #[test]
    fn save_scene_profile_sends_an_empty_hidden_list_as_an_empty_array() {
        let payload = CommandPayload::save_scene_profile("everything", &[], None);

        assert_eq!(payload.args["hidden"], json!([]));
    }

    /// The optional argument, which is what makes a rename one command. It is
    /// left out entirely rather than sent as `null` when there is nothing to
    /// rename, so a daemon that has never heard of it still accepts the
    /// payloads every other save produces.
    #[test]
    fn save_scene_profile_carries_the_renamed_from_name_only_when_renaming() {
        let payload = CommandPayload::save_scene_profile("night", &[], Some("streaming"));

        assert_eq!(payload.args[RENAME_FROM], "streaming");
        assert_eq!(payload.args["target"], "night");
    }

    #[test]
    fn parse_rejects_unknown_command_names() {
        assert_eq!(ServerCommand::parse("does-not-exist"), None);
        assert_eq!(ServerCommand::parse("set_scene "), None);
        assert_eq!(ServerCommand::parse(""), None);
    }

    fn assert_wire_json<T>(message: &T, expected_raw: &str, expected_value: serde_json::Value)
    where
        T: Serialize,
    {
        let raw = serde_json::to_string(message).unwrap();

        assert_eq!(raw, expected_raw);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&raw).unwrap(),
            expected_value
        );
    }

    fn fixed_log_event() -> LogEvent {
        LogEvent {
            level: LogLevel::Info,
            message: "daemon listening".to_string(),
            target: Some("obsctl_rs::server".to_string()),
            timestamp: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn command_request_wire_json_is_stable() {
        let message = ClientMessage::Command {
            id: "req-000001".to_string(),
            command: CommandPayload {
                name: "set_scene".to_string(),
                args: json!({ "target": "main" }),
            },
        };

        assert_wire_json(
            &message,
            r#"{"type":"command","id":"req-000001","command":{"name":"set_scene","target":"main"}}"#,
            json!({
                "type": "command",
                "id": "req-000001",
                "command": {
                    "name": "set_scene",
                    "target": "main"
                }
            }),
        );
    }

    #[test]
    fn subscribe_request_wire_json_is_stable() {
        let message = ClientMessage::Subscribe {
            id: "req-000002".to_string(),
            topics: vec![
                TOPIC_STATE.to_string(),
                TOPIC_EVENTS.to_string(),
                TOPIC_LOGS.to_string(),
            ],
        };

        assert_wire_json(
            &message,
            r#"{"type":"subscribe","id":"req-000002","topics":["state","events","logs"]}"#,
            json!({
                "type": "subscribe",
                "id": "req-000002",
                "topics": ["state", "events", "logs"]
            }),
        );
    }

    #[test]
    fn success_response_wire_json_is_stable() {
        let message = ServerMessage::Response {
            id: "req-000001".to_string(),
            ok: true,
            result: Some(json!({ "message": "ok" })),
            error: None,
        };

        assert_wire_json(
            &message,
            r#"{"type":"response","id":"req-000001","ok":true,"result":{"message":"ok"}}"#,
            json!({
                "type": "response",
                "id": "req-000001",
                "ok": true,
                "result": {
                    "message": "ok"
                }
            }),
        );
    }

    #[test]
    fn error_response_wire_json_covers_all_public_error_codes() {
        assert_eq!(PublicErrorCode::ALL.len(), 15);

        for code in PublicErrorCode::ALL {
            let message = ServerMessage::Response {
                id: "req-error".to_string(),
                ok: false,
                result: None,
                error: Some(ErrorPayload::new(code, "representative error")),
            };
            let value = serde_json::to_value(&message).unwrap();

            assert_eq!(
                value,
                json!({
                    "type": "response",
                    "id": "req-error",
                    "ok": false,
                    "error": {
                        "code": code.as_str(),
                        "message": "representative error"
                    }
                })
            );
            assert_eq!(value["error"]["code"], code.as_str());
            assert!(PublicErrorCode::parse(value["error"]["code"].as_str().unwrap()).is_some());
        }
    }

    #[test]
    fn state_event_wire_json_is_stable() {
        let snapshot = ObsSnapshot {
            connected: true,
            obs_studio_version: Some("30.1.2".to_string()),
            obs_websocket_version: Some("5.3.0".to_string()),
            current_scene: Some("Main".to_string()),
            scenes: vec![SceneState {
                name: "Main".to_string(),
                alias: Some("main".to_string()),
                shortcut: Some("1".to_string()),
                group: Some("live".to_string()),
                active: true,
                hidden: false,
            }],
            audio_inputs: vec![AudioState {
                name: "Mic".to_string(),
                alias: Some("mic".to_string()),
                shortcut: Some("m".to_string()),
                kind: Some("wasapi_input_capture".to_string()),
                muted: Some(false),
                volume_mul: Some(0.75),
                volume_db: Some(-2.5),
                volume_percent: Some(75),
            }],
            streaming: false,
            recording: false,
            scene_profiles: vec![SceneProfileState {
                name: "streaming".to_string(),
                hidden: vec!["Utility BG".to_string()],
            }],
            active_scene_profile: Some("streaming".to_string()),
            updated_at: datetime!(2024-01-02 03:04:05 UTC),
            ..ObsSnapshot::default()
        };
        let message = ServerMessage::Event {
            topic: Topic::State,
            data: serde_json::to_value(snapshot).unwrap(),
        };
        let value = serde_json::to_value(&message).unwrap();

        assert_eq!(
            value,
            json!({
                "type": "event",
                "topic": "state",
                "data": {
                    "connected": true,
                    "obs_studio_version": "30.1.2",
                    "obs_websocket_version": "5.3.0",
                    "current_scene": "Main",
                    "scenes": [
                        {
                            "name": "Main",
                            "alias": "main",
                            "shortcut": "1",
                            "group": "live",
                            "active": true,
                            "hidden": false
                        }
                    ],
                    "audio_inputs": [
                        {
                            "name": "Mic",
                            "alias": "mic",
                            "shortcut": "m",
                            "kind": "wasapi_input_capture",
                            "muted": false,
                            "volume_mul": 0.75,
                            "volume_db": -2.5,
                            "volume_percent": 75
                        }
                    ],
                    "streaming": false,
                    "recording": false,
                    "profiles": [],
                    "current_profile": null,
                    "scene_collections": [],
                    "current_scene_collection": null,
                    "scene_profiles": [
                        {
                            "name": "streaming",
                            "hidden": ["Utility BG"]
                        }
                    ],
                    "active_scene_profile": "streaming",
                    "last_error": null,
                    "stats": null,
                    "stream_bitrate_kbps": null,
                    "stream_duration_ms": null,
                    "record_duration_ms": null,
                    "updated_at": "2024-01-02T03:04:05Z"
                }
            })
        );
        assert_eq!(value["topic"], TOPIC_STATE);
    }

    #[test]
    fn obs_event_wire_json_covers_public_payload_variants() {
        let cases = [
            (
                ObsEventPayload::CurrentProgramSceneChanged {
                    scene_name: "BRB".to_string(),
                },
                json!({
                    "type": "CurrentProgramSceneChanged",
                    "scene_name": "BRB"
                }),
            ),
            (
                ObsEventPayload::SceneListChanged,
                json!({
                    "type": "SceneListChanged"
                }),
            ),
            (
                ObsEventPayload::InputCreated {
                    input_name: "Mic".to_string(),
                },
                json!({
                    "type": "InputCreated",
                    "input_name": "Mic"
                }),
            ),
            (
                ObsEventPayload::InputRemoved {
                    input_name: "Mic".to_string(),
                },
                json!({
                    "type": "InputRemoved",
                    "input_name": "Mic"
                }),
            ),
            (
                ObsEventPayload::InputMuteStateChanged {
                    input_name: "Mic".to_string(),
                    muted: true,
                },
                json!({
                    "type": "InputMuteStateChanged",
                    "input_name": "Mic",
                    "muted": true
                }),
            ),
            (
                ObsEventPayload::InputVolumeChanged {
                    input_name: "Desktop Audio".to_string(),
                    volume_mul: 0.75,
                    volume_db: -2.5,
                },
                json!({
                    "type": "InputVolumeChanged",
                    "input_name": "Desktop Audio",
                    "volume_mul": 0.75,
                    "volume_db": -2.5
                }),
            ),
            (
                ObsEventPayload::InputVolumeMeters {
                    inputs: vec![InputMeterLevel {
                        name: "Mic".to_string(),
                        level: 0.4,
                    }],
                },
                json!({
                    "type": "InputVolumeMeters",
                    "inputs": [{ "name": "Mic", "level": 0.4f32 }]
                }),
            ),
            (
                ObsEventPayload::StreamStateChanged { active: true },
                json!({ "type": "StreamStateChanged", "active": true }),
            ),
            (
                ObsEventPayload::RecordStateChanged { active: false },
                json!({ "type": "RecordStateChanged", "active": false }),
            ),
            (
                ObsEventPayload::CurrentProfileChanged {
                    profile_name: "Streaming".to_string(),
                },
                json!({
                    "type": "CurrentProfileChanged",
                    "profile_name": "Streaming"
                }),
            ),
            (
                ObsEventPayload::ProfileListChanged,
                json!({ "type": "ProfileListChanged" }),
            ),
            (
                ObsEventPayload::CurrentSceneCollectionChanged {
                    scene_collection_name: "Podcast".to_string(),
                },
                json!({
                    "type": "CurrentSceneCollectionChanged",
                    "scene_collection_name": "Podcast"
                }),
            ),
            (
                ObsEventPayload::SceneCollectionListChanged,
                json!({ "type": "SceneCollectionListChanged" }),
            ),
        ];

        for (payload, expected_data) in cases {
            let message = ServerMessage::obs_event(payload).expect("event payload serializes");
            let value = serde_json::to_value(&message).unwrap();

            assert_eq!(
                value,
                json!({
                    "type": "event",
                    "topic": "events",
                    "data": expected_data
                })
            );
        }
    }

    #[test]
    fn log_event_wire_json_keeps_generic_event_envelope() {
        let message = ServerMessage::log_event(fixed_log_event()).expect("log payload serializes");
        let value = serde_json::to_value(&message).unwrap();

        assert_eq!(value["type"], "event");
        assert_eq!(value["topic"], TOPIC_LOGS);
        assert_eq!(value["data"]["level"], "info");
        assert_eq!(value["data"]["message"], "daemon listening");
        assert_eq!(value["data"]["target"], "obsctl_rs::server");
        assert_eq!(value["data"]["timestamp"], "1970-01-01T00:00:00Z");

        assert_wire_json(
            &message,
            r#"{"type":"event","topic":"logs","data":{"level":"info","message":"daemon listening","target":"obsctl_rs::server","timestamp":"1970-01-01T00:00:00Z"}}"#,
            json!({
                "type": "event",
                "topic": "logs",
                "data": {
                    "level": "info",
                    "message": "daemon listening",
                    "target": "obsctl_rs::server",
                    "timestamp": "1970-01-01T00:00:00Z"
                }
            }),
        );
    }

    #[test]
    fn log_event_without_target_omits_optional_target_field() {
        let message = ServerMessage::log_event(LogEvent {
            level: LogLevel::Warn,
            message: "OBS unavailable".to_string(),
            target: None,
            timestamp: OffsetDateTime::UNIX_EPOCH,
        })
        .expect("log payload serializes");

        assert_wire_json(
            &message,
            r#"{"type":"event","topic":"logs","data":{"level":"warn","message":"OBS unavailable","timestamp":"1970-01-01T00:00:00Z"}}"#,
            json!({
                "type": "event",
                "topic": "logs",
                "data": {
                    "level": "warn",
                    "message": "OBS unavailable",
                    "timestamp": "1970-01-01T00:00:00Z"
                }
            }),
        );
    }

    #[test]
    fn log_event_round_trips_through_server_message_serde() {
        let event = fixed_log_event();
        let encoded = serde_json::to_string(
            &ServerMessage::log_event(event.clone()).expect("log payload serializes"),
        )
        .unwrap();
        let decoded: ServerMessage = serde_json::from_str(&encoded).unwrap();

        match decoded {
            ServerMessage::Event { topic, data } => {
                assert_eq!(topic, Topic::Logs);
                let decoded_event: LogEvent = serde_json::from_value(data).unwrap();
                assert_eq!(decoded_event, event);
            }
            ServerMessage::Response { .. } => panic!("expected event message"),
        }
    }

    #[test]
    fn log_event_constructor_redacts_obvious_secret_values() {
        let event = LogEvent::new(
            LogLevel::Warn,
            "password=hunter2 authentication: \"abc123\" auth='bearer' token=shh",
        );

        assert!(!event.message.contains("hunter2"));
        assert!(!event.message.contains("abc123"));
        assert!(!event.message.contains("bearer"));
        assert!(!event.message.contains("shh"));
        assert_eq!(event.message.matches(REDACTED_SECRET).count(), 4);
    }
    #[test]
    fn error_payload_constructor_redacts_config_like_secret_values() {
        let payload = ErrorPayload::new(
            PublicErrorCode::ConfigInvalid,
            "config invalid: connection.password: hunter2; token = abc.def",
        );

        assert_eq!(payload.code, "CONFIG_INVALID");
        assert!(!payload.message.contains("hunter2"));
        assert!(!payload.message.contains("abc.def"));
        assert_eq!(
            payload.message,
            "config invalid: connection.password: [REDACTED]; token = [REDACTED]"
        );
    }

    #[test]
    fn error_payload_constructor_redacts_url_credentials() {
        let payload = ErrorPayload::new(
            PublicErrorCode::ObsUnavailable,
            "connect failed for ws://studio:hunter2@localhost:4455/obs",
        );

        assert!(!payload.message.contains("studio"));
        assert!(!payload.message.contains("hunter2"));
        assert_eq!(
            payload.message,
            "connect failed for ws://[REDACTED]@localhost:4455/obs"
        );
    }

    #[test]
    fn error_payload_constructor_redacts_bearer_tokens() {
        let payload = ErrorPayload::new(
            PublicErrorCode::ServerError,
            "upstream rejected Authorization: Bearer eyJ.secret.token",
        );

        assert!(!payload.message.contains("eyJ.secret.token"));
        assert_eq!(
            payload.message,
            "upstream rejected Authorization: Bearer [REDACTED]"
        );
    }

    #[test]
    fn error_payload_constructor_redacts_mixed_case_sensitive_keys() {
        let payload = ErrorPayload::new(
            PublicErrorCode::ServerError,
            "Password='hunter2' AUTH: abc123",
        );

        assert!(!payload.message.contains("hunter2"));
        assert!(!payload.message.contains("abc123"));
        assert_eq!(payload.message, "Password='[REDACTED]' AUTH: [REDACTED]");
    }

    #[test]
    fn error_payload_constructor_makes_osc52_inert() {
        let payload = ErrorPayload::from_code(
            "OBS_REQUEST_FAILED",
            "OBS rejected scene \u{1b}]52;c;Zm9v\u{7}",
        );
        let again = ErrorPayload::from_code(&payload.code, &payload.message);

        assert_eq!(
            payload.message,
            "OBS rejected scene \u{FFFD}]52;c;Zm9v\u{FFFD}"
        );
        assert_eq!(again.message, payload.message);
        assert!(!payload.message.contains('\u{1b}'));
        assert!(!payload.message.contains('\u{7}'));
    }

    #[test]
    fn log_event_constructor_strips_controls_and_keeps_newlines() {
        let event = LogEvent::new(LogLevel::Error, "scene \u{1b}[2J\nnext");
        let again = LogEvent::new(event.level, &event.message);

        assert_eq!(event.message, "scene \u{FFFD}[2J\nnext");
        assert_eq!(again.message, event.message);
    }
    #[test]
    fn log_level_serializes_as_lowercase_strings() {
        assert_eq!(
            serde_json::to_value(LogLevel::Trace).unwrap(),
            json!("trace")
        );
        assert_eq!(
            serde_json::to_value(LogLevel::Debug).unwrap(),
            json!("debug")
        );
        assert_eq!(serde_json::to_value(LogLevel::Info).unwrap(), json!("info"));
        assert_eq!(serde_json::to_value(LogLevel::Warn).unwrap(), json!("warn"));
        assert_eq!(
            serde_json::to_value(LogLevel::Error).unwrap(),
            json!("error")
        );
    }

    // Compile-time exhaustiveness guard: a new `PublicErrorCode` variant makes
    // this match fail to compile, which is the reminder to add its row to
    // `ERROR_CODES` too. `every_public_error_code_has_a_spec` then proves the
    // row exists.
    #[allow(dead_code)]
    fn _public_error_code_variant_guard(c: PublicErrorCode) {
        match c {
            PublicErrorCode::ConfigInvalid => {}
            PublicErrorCode::ServerUnavailable => {}
            PublicErrorCode::ObsUnavailable => {}
            PublicErrorCode::RequestTimeout => {}
            PublicErrorCode::ObsRequestFailed => {}
            PublicErrorCode::SceneNotFound => {}
            PublicErrorCode::AudioInputNotFound => {}
            PublicErrorCode::ProfileNotFound => {}
            PublicErrorCode::SceneCollectionNotFound => {}
            PublicErrorCode::AliasAmbiguous => {}
            PublicErrorCode::CommandParseError => {}
            PublicErrorCode::IpcTimeout => {}
            PublicErrorCode::IpcProtocolError => {}
            PublicErrorCode::ShutdownDisabled => {}
            PublicErrorCode::ServerError => {}
        }
    }

    #[test]
    fn every_public_error_code_has_a_spec_and_documented_cli_exit_code() {
        const PUBLIC_ERROR_CODE_VARIANT_COUNT: usize = 15;
        assert_eq!(ERROR_CODES.len(), PUBLIC_ERROR_CODE_VARIANT_COUNT);
        assert_eq!(PublicErrorCode::ALL.len(), ERROR_CODES.len());

        for (index, spec) in ERROR_CODES.iter().enumerate() {
            // `as_str()` panics if a variant has no row, so this exercises the
            // lookup in both directions for every code.
            assert_eq!(spec.code.as_str(), spec.wire);
            assert_eq!(PublicErrorCode::parse(spec.wire), Some(spec.code));
            assert_eq!(spec.code.exit_code(), spec.exit_code, "{}", spec.wire);
            assert_eq!(
                exit_code_for_public_error_code(spec.wire),
                spec.exit_code,
                "{}",
                spec.wire
            );
            assert_eq!(PublicErrorCode::ALL[index], spec.code);
        }

        let wire_strings: HashSet<&str> = ERROR_CODES.iter().map(|spec| spec.wire).collect();
        assert_eq!(
            wire_strings.len(),
            ERROR_CODES.len(),
            "duplicate error code wire string"
        );

        // The documented exit codes, spelled out once so a silent edit to a
        // row in `ERROR_CODES` shows up as a failing expectation here.
        assert_eq!(PublicErrorCode::ConfigInvalid.exit_code(), 2);
        assert_eq!(PublicErrorCode::ServerUnavailable.exit_code(), 3);
        assert_eq!(PublicErrorCode::ObsUnavailable.exit_code(), 4);
        assert_eq!(PublicErrorCode::RequestTimeout.exit_code(), 4);
        assert_eq!(PublicErrorCode::ObsRequestFailed.exit_code(), 4);
        assert_eq!(PublicErrorCode::SceneNotFound.exit_code(), 4);
        assert_eq!(PublicErrorCode::AudioInputNotFound.exit_code(), 4);
        assert_eq!(PublicErrorCode::ProfileNotFound.exit_code(), 4);
        assert_eq!(PublicErrorCode::SceneCollectionNotFound.exit_code(), 4);
        assert_eq!(PublicErrorCode::AliasAmbiguous.exit_code(), 1);
        assert_eq!(PublicErrorCode::CommandParseError.exit_code(), 5);
        assert_eq!(PublicErrorCode::IpcTimeout.exit_code(), 6);
        assert_eq!(PublicErrorCode::IpcProtocolError.exit_code(), 6);
        assert_eq!(PublicErrorCode::ShutdownDisabled.exit_code(), 1);
        assert_eq!(PublicErrorCode::ServerError.exit_code(), 1);

        assert_eq!(exit_code_for_public_error_code("UNKNOWN_CODE"), 1);
    }

    #[test]
    fn obsctl_errors_map_to_public_ipc_error_codes() {
        const OBSCTL_ERROR_VARIANT_COUNT: usize = 21;

        let cases = [
            (
                ObsctlError::ConfigNotFound("/tmp/missing.yml".to_string()),
                PublicErrorCode::ConfigInvalid,
            ),
            (
                ObsctlError::ConfigInvalid("bad".to_string()),
                PublicErrorCode::ConfigInvalid,
            ),
            (
                ObsctlError::ServerUnavailable {
                    socket_path: "/tmp/obsctl.sock".to_string(),
                    message: "connect failed".to_string(),
                },
                PublicErrorCode::ServerUnavailable,
            ),
            (
                ObsctlError::IpcConnectionFailed("connection refused".to_string()),
                PublicErrorCode::ServerUnavailable,
            ),
            (
                ObsctlError::IpcTimeout { seconds: 30 },
                PublicErrorCode::IpcTimeout,
            ),
            (
                ObsctlError::IpcProtocolError("bad frame".to_string()),
                PublicErrorCode::IpcProtocolError,
            ),
            (
                ObsctlError::ConnectionFailed("connect failed".to_string()),
                PublicErrorCode::ObsUnavailable,
            ),
            (
                ObsctlError::AuthenticationFailed,
                PublicErrorCode::ObsUnavailable,
            ),
            (ObsctlError::ObsUnavailable, PublicErrorCode::ObsUnavailable),
            (ObsctlError::RequestTimeout, PublicErrorCode::RequestTimeout),
            (
                ObsctlError::ObsRequestFailed("request failed".to_string()),
                PublicErrorCode::ObsRequestFailed,
            ),
            (
                ObsctlError::SceneNotFound("main".to_string()),
                PublicErrorCode::SceneNotFound,
            ),
            (
                ObsctlError::AudioInputNotFound("mic".to_string()),
                PublicErrorCode::AudioInputNotFound,
            ),
            (
                ObsctlError::ProfileNotFound("Streaming".to_string()),
                PublicErrorCode::ProfileNotFound,
            ),
            (
                ObsctlError::SceneCollectionNotFound("Podcast".to_string()),
                PublicErrorCode::SceneCollectionNotFound,
            ),
            (
                ObsctlError::AliasAmbiguous("cam".to_string()),
                PublicErrorCode::AliasAmbiguous,
            ),
            (
                ObsctlError::CommandParseError("bad command".to_string()),
                PublicErrorCode::CommandParseError,
            ),
            (
                ObsctlError::ShutdownDisabled,
                PublicErrorCode::ShutdownDisabled,
            ),
            (
                ObsctlError::Internal("write failed".to_string()),
                PublicErrorCode::ServerError,
            ),
            (
                ObsctlError::ServiceInstallFailed("systemctl failed".to_string()),
                PublicErrorCode::ServerError,
            ),
            (
                ObsctlError::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "disk failed",
                )),
                PublicErrorCode::ServerError,
            ),
        ];

        assert_eq!(cases.len(), OBSCTL_ERROR_VARIANT_COUNT);

        for (error, expected) in cases {
            assert_eq!(public_error_code(&error), expected, "{error}");
        }
    }

    #[test]
    fn normalize_subscribe_topics_removes_duplicates_preserving_order() {
        let topics =
            normalize_subscribe_topics(vec!["events", "state", "events", "logs", "state"]).unwrap();

        assert_eq!(topics, vec![Topic::Events, Topic::State, Topic::Logs]);
    }

    #[test]
    fn topic_round_trips_through_its_wire_string() {
        for topic in Topic::ALL {
            assert_eq!(Topic::parse(topic.as_str()), Some(topic));
            assert_eq!(
                serde_json::to_value(topic).unwrap(),
                json!(topic.as_str()),
                "{topic:?} must serialize as its wire string"
            );
        }

        assert_eq!(
            Topic::ALL.map(Topic::as_str),
            [TOPIC_STATE, TOPIC_EVENTS, TOPIC_LOGS]
        );
        assert_eq!(Topic::parse("bad"), None);
        assert_eq!(Topic::parse(""), None);
        assert_eq!(Topic::parse("events\t"), None);
    }

    #[test]
    fn normalize_subscribe_topics_validates_limit_and_topic_names() {
        assert_eq!(
            normalize_subscribe_topics::<Vec<&str>, &str>(vec![]),
            Err(SubscribeTopicsError::EmptyList)
        );

        let too_many = normalize_subscribe_topics((0..=MAX_SUBSCRIBE_TOPICS).map(|idx| {
            if idx % 2 == 0 {
                TOPIC_STATE
            } else {
                TOPIC_EVENTS
            }
        }));
        assert!(matches!(
            too_many,
            Err(SubscribeTopicsError::TooManyTopics {
                provided,
                limit,
            }) if provided == MAX_SUBSCRIBE_TOPICS + 1 && limit == MAX_SUBSCRIBE_TOPICS
        ));

        assert_eq!(
            normalize_subscribe_topics(["state", "events", "bad"]),
            Err(SubscribeTopicsError::UnknownTopics(vec!["bad".to_string()]))
        );

        assert_eq!(
            normalize_subscribe_topics(["state", "", "events"]),
            Err(SubscribeTopicsError::UnknownTopics(vec!["".to_string()]))
        );

        assert_eq!(
            normalize_subscribe_topics(["state", "events\t"]),
            Err(SubscribeTopicsError::UnknownTopics(vec![
                "events\t".to_string()
            ]))
        );

        assert_eq!(
            normalize_subscribe_topics(["state", "state", TOPIC_EVENTS, TOPIC_LOGS]),
            Ok(vec![Topic::State, Topic::Events, Topic::Logs])
        );
    }

    /// A subscribe list longer than the cap must not be allocated in full.
    /// The frame that carried it is already bounded; the topic list is not
    /// allowed to grow past one past the cap before the check rejects it.
    #[test]
    fn normalize_subscribe_topics_stops_at_one_past_the_cap() {
        struct ExplodesAfterCap {
            yielded: usize,
        }

        impl Iterator for ExplodesAfterCap {
            type Item = &'static str;

            fn next(&mut self) -> Option<Self::Item> {
                assert!(
                    self.yielded <= MAX_SUBSCRIBE_TOPICS,
                    "subscribe normalization read past the cap"
                );
                self.yielded += 1;
                Some(TOPIC_STATE)
            }
        }

        let too_many = normalize_subscribe_topics(ExplodesAfterCap { yielded: 0 });
        assert!(matches!(
            too_many,
            Err(SubscribeTopicsError::TooManyTopics { provided, limit })
                if provided == MAX_SUBSCRIBE_TOPICS + 1 && limit == MAX_SUBSCRIBE_TOPICS
        ));
    }

    #[test]
    fn subscribe_topics_error_display_matches_the_wire_text() {
        assert_eq!(
            SubscribeTopicsError::EmptyList.to_string(),
            "topics list must not be empty"
        );
        assert_eq!(
            SubscribeTopicsError::TooManyTopics {
                provided: MAX_SUBSCRIBE_TOPICS + 1,
                limit: MAX_SUBSCRIBE_TOPICS,
            }
            .to_string(),
            "too many topics in subscribe request"
        );
        assert_eq!(
            SubscribeTopicsError::UnknownTopics(vec!["bad-topic".to_string()]).to_string(),
            "unknown topics: bad-topic"
        );
        assert_eq!(
            SubscribeTopicsError::UnknownTopics(vec!["a".to_string(), "b".to_string()]).to_string(),
            "unknown topics: a, b"
        );
    }

    #[test]
    fn validate_ipc_request_id_rejects_bad_values() {
        use crate::support::validation::ValidationError;

        assert!(validate_ipc_request_id("ok-id").is_ok());

        let empty = validate_ipc_request_id("").unwrap_err();
        assert_eq!(empty, TokenError::Empty { what: "request id" });
        assert_eq!(empty.to_string(), "request id must not be empty");

        let spaced = validate_ipc_request_id("id with space").unwrap_err();
        assert_eq!(
            spaced,
            TokenError::Invalid {
                what: "request id",
                source: ValidationError::ContainsWhitespace,
            }
        );
        assert_eq!(spaced.to_string(), "request id must not contain whitespace");

        let control = validate_ipc_request_id("bad\nid").unwrap_err();
        assert_eq!(
            control,
            TokenError::Invalid {
                what: "request id",
                source: ValidationError::ControlCharacters,
            }
        );
        assert_eq!(
            control.to_string(),
            "request id must not contain control characters"
        );

        let too_long =
            validate_ipc_request_id(&"x".repeat(MAX_IPC_REQUEST_ID_BYTES + 1)).unwrap_err();
        assert_eq!(too_long, TokenError::TooLong { what: "request id" });
        assert_eq!(too_long.to_string(), "request id is too long");
    }

    #[test]
    fn validate_command_name_rejects_bad_values() {
        use crate::support::validation::ValidationError;

        assert!(validate_command_name("set_scene").is_ok());

        let empty = validate_command_name("").unwrap_err();
        assert_eq!(
            empty,
            TokenError::Empty {
                what: "command name"
            }
        );
        assert_eq!(empty.to_string(), "command name must not be empty");

        let spaced = validate_command_name("name with space").unwrap_err();
        assert_eq!(
            spaced,
            TokenError::Invalid {
                what: "command name",
                source: ValidationError::ContainsWhitespace,
            }
        );
        assert_eq!(
            spaced.to_string(),
            "command name must not contain whitespace"
        );

        let too_long = validate_command_name(&"x".repeat(MAX_COMMAND_NAME_BYTES + 1)).unwrap_err();
        assert_eq!(
            too_long,
            TokenError::TooLong {
                what: "command name"
            }
        );
        assert_eq!(too_long.to_string(), "command name is too long");
    }

    /// A timeout has to reach a script as a distinct, non-zero exit code, or
    /// the caller cannot tell "the daemon is wedged" from "the command failed".
    #[test]
    fn the_timeout_error_maps_to_the_ipc_exit_code() {
        use crate::error::ObsctlError;

        let error = ObsctlError::IpcTimeout { seconds: 30 };
        assert_eq!(error.exit_code(), 6);

        let code = public_error_code(&error);
        assert_eq!(code, PublicErrorCode::IpcTimeout);
        assert_eq!(code.as_str(), "IPC_TIMEOUT");
        assert_eq!(code.exit_code(), 6);
    }
}
