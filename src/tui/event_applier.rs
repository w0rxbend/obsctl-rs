use rust_i18n::t;

use crate::{
    ipc::protocol::{LogEvent, ObsEventPayload, ServerMessage, Topic},
    snapshot::ObsSnapshot,
    tui::model::{TuiLogEntry, TuiModel},
};

/// Whether applying a message calls for a frame now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redraw {
    Yes,
    No,
}

/// Apply an incoming server message to the model. `Redraw::No` for messages
/// that change nothing on screen, and for the high-frequency meter events,
/// which the ticker draws at its normal rate.
pub fn apply_server_message(model: &mut TuiModel, msg: ServerMessage) -> Redraw {
    // A reply on the event stream is not for the event applier.
    let ServerMessage::Event { topic, data } = msg else {
        return Redraw::No;
    };
    let span = tracing::debug_span!("tui.apply_message", topic = topic.as_str());
    let _entered = span.enter();

    match topic {
        Topic::State => {
            match serde_json::from_value::<ObsSnapshot>(data) {
                Ok(snapshot) => {
                    model.apply_snapshot(snapshot);
                    // About the IPC link, not the snapshot: hearing from the
                    // daemon at all is what proves it is there.
                    model.daemon_link.mark_connected();
                }
                // Most `ObsSnapshot` fields have no serde default, so a daemon
                // newer than this TUI lands here. Silently ignoring it left
                // every panel frozen on stale data while the header still said
                // "connected" — a state the user cannot tell from a quiet OBS.
                Err(error) => report(model, "tui.events.undecodable_state", &error),
            }
            Redraw::Yes
        }
        Topic::Logs => {
            match serde_json::from_value::<LogEvent>(data) {
                Ok(event) => model.push_log(log_entry(event)),
                Err(error) => report(model, "tui.events.undecodable_log", &error),
            }
            Redraw::Yes
        }
        Topic::Events => match serde_json::from_value::<ObsEventPayload>(data) {
            Ok(ObsEventPayload::InputVolumeMeters { inputs }) => {
                for entry in inputs {
                    model.record_meter_level(entry.name, entry.level);
                }
                // Meters arrive many times a second; let the ticker redraw at
                // its normal rate rather than once per reading.
                Redraw::No
            }
            // A variant this build knows about but does not act on here. Not a
            // problem, and not worth putting in front of the user.
            // The snapshot that follows carries whatever these events change;
            // on their own they change nothing on screen.
            Ok(_) => Redraw::No,
            Err(error) => {
                report(model, "tui.events.undecodable_event", &error);
                Redraw::Yes
            }
        },
    }
}

/// Tell the user, in the log pane, that a message from the daemon was dropped.
///
/// Both destinations matter and carry different things: the `tracing` line
/// names the serde error for whoever reads the process log, and the log-pane
/// entry is what stops a stuck dashboard from merely looking idle.
fn report(model: &mut TuiModel, key: &str, error: &serde_json::Error) {
    tracing::warn!("{key}: {error}");
    model.push_log(TuiLogEntry::warning(t!(key, error = error.to_string())));
}

/// A daemon log event as the log pane keeps it.
fn log_entry(event: LogEvent) -> TuiLogEntry {
    TuiLogEntry {
        level: event.level,
        message: event.message,
        target: event.target,
        timestamp: event.timestamp,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::protocol::LogLevel;
    use crate::tui::model::TuiModel;

    fn state_event(data: serde_json::Value) -> ServerMessage {
        ServerMessage::Event {
            topic: Topic::State,
            data,
        }
    }

    /// A snapshot this build cannot parse — a daemon one version ahead, say —
    /// is reported, not dropped without a word, which would leave every panel
    /// on stale data while the header still claimed the daemon was connected.
    #[test]
    fn an_undecodable_snapshot_is_reported_in_the_log_pane() {
        let mut model = TuiModel::default();
        let redraw = apply_server_message(&mut model, state_event(serde_json::json!({})));

        assert_eq!(redraw, Redraw::Yes, "the frame should still be redrawn");
        assert!(
            model.snapshot().is_none(),
            "a snapshot that failed to parse must not be applied"
        );
        let entry = model.logs.entries().back().expect("expected a log entry");
        assert_eq!(entry.level, LogLevel::Warn);
        assert!(
            entry.message.contains("state update"),
            "unexpected message: {}",
            entry.message
        );
    }

    #[test]
    fn a_decodable_snapshot_still_applies_and_marks_the_daemon_connected() {
        let mut model = TuiModel::default();
        let snapshot = serde_json::to_value(crate::snapshot::ObsSnapshot::default()).unwrap();

        assert_eq!(
            apply_server_message(&mut model, state_event(snapshot)),
            Redraw::Yes
        );
        assert!(model.snapshot().is_some());
        assert!(model.connected_to_daemon());
        assert!(
            model.logs.entries().is_empty(),
            "a good snapshot must not log"
        );
    }

    #[test]
    fn an_undecodable_obs_event_is_reported_rather_than_ignored() {
        let mut model = TuiModel::default();
        let redraw = apply_server_message(
            &mut model,
            ServerMessage::Event {
                topic: Topic::Events,
                data: serde_json::json!({ "type": "NotAnEventThisBuildKnows" }),
            },
        );

        assert_eq!(redraw, Redraw::Yes);
        let entry = model.logs.entries().back().expect("expected a log entry");
        assert_eq!(entry.level, LogLevel::Warn);
    }

    /// An event the TUI does not act on leaves the model as it was, so it
    /// is no reason to draw a frame.
    #[test]
    fn an_ignored_event_does_not_ask_for_a_redraw() {
        let mut model = TuiModel::default();
        let event = ServerMessage::Event {
            topic: Topic::Events,
            data: serde_json::to_value(ObsEventPayload::SceneListChanged).unwrap(),
        };
        assert_eq!(apply_server_message(&mut model, event), Redraw::No);
    }
}
