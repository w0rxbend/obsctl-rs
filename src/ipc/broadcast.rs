//! Per-topic broadcast channels shared by every IPC session.

use serde_json::Value;
use tokio::sync::broadcast;

use crate::ipc::protocol::{LogEvent, ObsEventPayload, ServerMessage, Topic};

pub const BROADCAST_CAPACITY: usize = 64;

/// Per-topic broadcast channels shared across all IPC client sessions.
#[derive(Debug, Clone)]
pub struct BroadcastHub {
    state_tx: broadcast::Sender<ServerMessage>,
    events_tx: broadcast::Sender<ServerMessage>,
    logs_tx: broadcast::Sender<ServerMessage>,
}

impl Default for BroadcastHub {
    fn default() -> Self {
        Self::new()
    }
}

impl BroadcastHub {
    pub fn new() -> Self {
        let (state_tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        let (events_tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        let (logs_tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            state_tx,
            events_tx,
            logs_tx,
        }
    }

    /// Send `msg` on `topic`'s channel. Private: each public publisher builds
    /// the message for its own topic, so the topic is stated once.
    fn publish(&self, topic: Topic, msg: ServerMessage) {
        let _ = match topic {
            Topic::State => self.state_tx.send(msg),
            Topic::Events => self.events_tx.send(msg),
            Topic::Logs => self.logs_tx.send(msg),
        };
    }

    /// Publish a serialized snapshot on the `state` topic.
    pub fn publish_state(&self, snapshot: Value) {
        self.publish(Topic::State, ServerMessage::state_event(snapshot));
    }

    pub fn publish_log(&self, event: LogEvent) {
        self.publish(Topic::Logs, ServerMessage::log_event(event));
    }

    pub fn publish_obs_event(&self, event: ObsEventPayload) {
        self.publish(Topic::Events, ServerMessage::obs_event(event));
    }

    /// Start receiving everything published on one topic from now on.
    ///
    /// The mirror image of `publish`: both pick the channel from the same
    /// `Topic` value, so a new topic cannot be published to without also
    /// being subscribable.
    pub fn subscribe(&self, topic: Topic) -> broadcast::Receiver<ServerMessage> {
        match topic {
            Topic::State => self.state_tx.subscribe(),
            Topic::Events => self.events_tx.subscribe(),
            Topic::Logs => self.logs_tx.subscribe(),
        }
    }

    pub fn subscribe_state(&self) -> broadcast::Receiver<ServerMessage> {
        self.subscribe(Topic::State)
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<ServerMessage> {
        self.subscribe(Topic::Events)
    }

    pub fn subscribe_logs(&self) -> broadcast::Receiver<ServerMessage> {
        self.subscribe(Topic::Logs)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::ipc::protocol::{LogEvent, LogLevel, ObsEventPayload, Topic};

    use super::*;

    #[tokio::test]
    async fn publish_log_sends_typed_log_event_on_logs_topic() {
        let hub = BroadcastHub::new();
        let mut logs_rx = hub.subscribe_logs();

        hub.publish_log(LogEvent::new(LogLevel::Warn, "OBS unavailable"));

        let msg = logs_rx.recv().await.unwrap();
        match msg {
            ServerMessage::Event { topic, data } => {
                assert_eq!(topic, Topic::Logs);
                let event: LogEvent = serde_json::from_value(data).unwrap();
                assert_eq!(event.level, LogLevel::Warn);
                assert_eq!(event.message, "OBS unavailable");
            }
            other => panic!("expected log event, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn publish_log_does_not_reach_non_log_subscribers() {
        let hub = BroadcastHub::new();
        let mut state_rx = hub.subscribe_state();
        let mut events_rx = hub.subscribe_events();

        hub.publish_log(LogEvent::new(LogLevel::Info, "daemon listening"));

        assert!(state_rx.try_recv().is_err());
        assert!(events_rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn publish_obs_event_sends_typed_event_on_events_topic() {
        let hub = BroadcastHub::new();
        let mut events_rx = hub.subscribe_events();

        hub.publish_obs_event(ObsEventPayload::InputMuteStateChanged {
            input_name: "Mic".to_string(),
            muted: true,
        });

        let msg = events_rx.recv().await.unwrap();
        match msg {
            ServerMessage::Event { topic, data } => {
                assert_eq!(topic, Topic::Events);
                let event: ObsEventPayload = serde_json::from_value(data.clone()).unwrap();
                assert_eq!(
                    event,
                    ObsEventPayload::InputMuteStateChanged {
                        input_name: "Mic".to_string(),
                        muted: true,
                    }
                );
                assert_eq!(
                    data,
                    json!({
                        "type": "InputMuteStateChanged",
                        "input_name": "Mic",
                        "muted": true
                    })
                );
            }
            other => panic!("expected OBS event, got {other:?}"),
        }
    }
}
