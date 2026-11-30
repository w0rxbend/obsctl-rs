//! Per-topic broadcast channels shared by every IPC session.

use serde_json::Value;
use tokio::sync::broadcast;
use tracing::debug_span;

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
        let bytes = encoded_frame_bytes(&msg);
        let span = debug_span!("state.broadcast", topic = topic.as_str(), bytes);
        let _entered = span.enter();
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
}

/// Encoded size of `msg`, for the broadcast span. Zero when debug spans are
/// off, so a quiet process does not serialize every frame twice.
fn encoded_frame_bytes(msg: &ServerMessage) -> u64 {
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return 0;
    }
    serde_json::to_vec(msg)
        .map(|encoded| encoded.len() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;
    use tracing::Subscriber;
    use tracing::field::{Field, Visit};
    use tracing_subscriber::Layer;
    use tracing_subscriber::layer::Context;
    use tracing_subscriber::prelude::*;
    use tracing_subscriber::registry;

    use crate::ipc::protocol::{LogEvent, LogLevel, ObsEventPayload, Topic};

    use super::*;

    #[derive(Clone)]
    struct SpanCapture {
        names: Arc<Mutex<Vec<&'static str>>>,
        bytes: Arc<Mutex<Option<u64>>>,
        topic: Arc<Mutex<Option<String>>>,
    }

    impl SpanCapture {
        fn new() -> Self {
            Self {
                names: Arc::new(Mutex::new(Vec::new())),
                bytes: Arc::new(Mutex::new(None)),
                topic: Arc::new(Mutex::new(None)),
            }
        }
    }

    struct FieldCapture<'a> {
        bytes: &'a mut Option<u64>,
        topic: &'a mut Option<String>,
    }

    impl Visit for FieldCapture<'_> {
        fn record_u64(&mut self, field: &Field, value: u64) {
            if field.name() == "bytes" {
                *self.bytes = Some(value);
            }
        }

        fn record_i64(&mut self, field: &Field, value: i64) {
            if field.name() == "bytes" {
                *self.bytes = Some(value as u64);
            }
        }

        fn record_str(&mut self, field: &Field, value: &str) {
            if field.name() == "topic" {
                *self.topic = Some(value.to_string());
            }
        }

        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            if field.name() == "topic" && self.topic.is_none() {
                *self.topic = Some(format!("{value:?}"));
            }
        }
    }

    impl<S> Layer<S> for SpanCapture
    where
        S: Subscriber,
    {
        fn on_new_span(
            &self,
            attrs: &tracing::span::Attributes<'_>,
            _id: &tracing::span::Id,
            _ctx: Context<'_, S>,
        ) {
            self.names
                .lock()
                .expect("span names")
                .push(attrs.metadata().name());
            let mut bytes = self.bytes.lock().expect("span bytes");
            let mut topic = self.topic.lock().expect("span topic");
            attrs.record(&mut FieldCapture {
                bytes: &mut bytes,
                topic: &mut topic,
            });
        }
    }

    #[test]
    fn publish_state_records_topic_and_bytes_on_the_broadcast_span() {
        let capture = SpanCapture::new();
        let subscriber = registry().with(capture.clone());
        tracing::subscriber::with_default(subscriber, || {
            let hub = BroadcastHub::new();
            let _rx = hub.subscribe(Topic::State);
            hub.publish_state(json!({"connected": false}));
        });

        let names = capture.names.lock().expect("span names");
        assert!(
            names.contains(&"state.broadcast"),
            "publish opened {names:?}"
        );
        assert_eq!(
            capture.topic.lock().expect("span topic").as_deref(),
            Some("state")
        );
        assert!(
            capture.bytes.lock().expect("span bytes").unwrap_or(0) > 0,
            "broadcast span should record the encoded size"
        );
    }

    #[tokio::test]
    async fn publish_log_sends_typed_log_event_on_logs_topic() {
        let hub = BroadcastHub::new();
        let mut logs_rx = hub.subscribe(Topic::Logs);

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
        let mut state_rx = hub.subscribe(Topic::State);
        let mut events_rx = hub.subscribe(Topic::Events);

        hub.publish_log(LogEvent::new(LogLevel::Info, "daemon listening"));

        assert!(state_rx.try_recv().is_err());
        assert!(events_rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn publish_obs_event_sends_typed_event_on_events_topic() {
        let hub = BroadcastHub::new();
        let mut events_rx = hub.subscribe(Topic::Events);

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
