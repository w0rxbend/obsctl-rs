//! Per-topic broadcast channels shared by every IPC session.

use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;
use tokio::sync::broadcast;
use tracing::{debug_span, warn};

use crate::ipc::codec::{FrameEncodeError, encode_framed};
use crate::ipc::protocol::{
    LogEvent, LogLevel, MAX_IPC_LINE_BYTES, ObsEventPayload, ServerMessage, Topic,
};

pub const BROADCAST_CAPACITY: usize = 64;

/// One IPC line, encoded once per publish and shared by every subscriber.
#[derive(Clone, Debug)]
pub struct BroadcastFrame(Arc<str>);

impl BroadcastFrame {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn shared(&self) -> &Arc<str> {
        &self.0
    }

    pub fn decode(&self) -> crate::ipc::error::Result<ServerMessage> {
        crate::ipc::codec::decode(self.as_str())
    }
}

/// Per-topic broadcast channels shared across all IPC client sessions.
#[derive(Debug, Clone)]
pub struct BroadcastHub {
    state_tx: broadcast::Sender<BroadcastFrame>,
    events_tx: broadcast::Sender<BroadcastFrame>,
    logs_tx: broadcast::Sender<BroadcastFrame>,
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

    /// Encode `msg` once and send that frame on `topic`. Private: each public
    /// publisher builds the message for its own topic, so the topic is stated once.
    fn publish(&self, topic: Topic, msg: &ServerMessage) {
        let encoded = match encode_framed(msg) {
            Ok(encoded) => encoded,
            Err(FrameEncodeError::Encode(error)) => {
                warn!("Failed to encode IPC message for client socket: {error}");
                return;
            }
            Err(FrameEncodeError::Oversized { len }) => {
                self.drop_oversized(topic, len);
                return;
            }
        };
        let frame = BroadcastFrame(Arc::from(encoded));
        let bytes = frame.as_str().len() as u64;
        let span = debug_span!("state.broadcast", topic = topic.as_str(), bytes);
        let _entered = span.enter();
        let _ = match topic {
            Topic::State => self.state_tx.send(frame),
            Topic::Events => self.events_tx.send(frame),
            Topic::Logs => self.logs_tx.send(frame),
        };
    }

    /// A frame that will not fit is dropped here, once, instead of once per session.
    ///
    /// A state frame has subscribers waiting on the snapshot. The logs topic
    /// carries the same warning the session writer used to emit per client.
    fn drop_oversized(&self, topic: Topic, len: usize) {
        warn!("Dropping oversized IPC message ({len} > {MAX_IPC_LINE_BYTES} bytes)");
        if topic != Topic::State {
            return;
        }
        self.publish_log(LogEvent::new(
            LogLevel::Warn,
            rust_i18n::t!(
                "ipc.state.exceeds_frame",
                len = len.to_string(),
                max = MAX_IPC_LINE_BYTES.to_string()
            ),
        ));
    }

    /// Publish a serialized snapshot on the `state` topic.
    pub fn publish_state(&self, snapshot: Value) {
        self.publish(Topic::State, &ServerMessage::state_event(snapshot));
    }

    pub fn publish_log(&self, event: LogEvent) {
        self.publish_payload(Topic::Logs, &event);
    }

    pub fn publish_obs_event(&self, event: ObsEventPayload) {
        self.publish_payload(Topic::Events, &event);
    }

    /// Publish `payload` on `topic`. `false` means the frame was dropped.
    ///
    /// Every topic uses this. A serde failure publishes one warning on `logs`
    /// and does not invent a payload.
    pub(crate) fn publish_payload<T: Serialize>(&self, topic: Topic, payload: &T) -> bool {
        match ServerMessage::try_event(topic, payload) {
            Some(message) => {
                self.publish(topic, &message);
                true
            }
            None => {
                self.publish_drop_warning(topic);
                false
            }
        }
    }

    fn publish_drop_warning(&self, topic: Topic) {
        let event = LogEvent::new(
            LogLevel::Warn,
            rust_i18n::t!("ipc.broadcast.unserializable", topic = topic.as_str()),
        );
        // Not `publish_log`: that calls this again when the warning itself cannot be serialized.
        let Some(message) = ServerMessage::log_event(event) else {
            return;
        };
        self.publish(Topic::Logs, &message);
    }

    /// The session writer reports an oversized state push that did not come
    /// through [`Self::publish`]. Same log line, still once.
    pub(crate) fn reject_oversized_state(&self, len: usize) {
        self.drop_oversized(Topic::State, len);
    }

    /// Start receiving everything published on one topic from now on.
    ///
    /// The mirror image of `publish`: both pick the channel from the same
    /// `Topic` value, so a new topic cannot be published to without also
    /// being subscribable.
    pub fn subscribe(&self, topic: Topic) -> broadcast::Receiver<BroadcastFrame> {
        match topic {
            Topic::State => self.state_tx.subscribe(),
            Topic::Events => self.events_tx.subscribe(),
            Topic::Logs => self.logs_tx.subscribe(),
        }
    }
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

    use crate::ipc::codec::encode_framed;
    use crate::ipc::protocol::{LogEvent, LogLevel, MAX_IPC_LINE_BYTES, ObsEventPayload, Topic};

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

        let msg = logs_rx.recv().await.unwrap().decode().unwrap();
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

        let msg = events_rx.recv().await.unwrap().decode().unwrap();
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

    /// Two subscribers must observe one allocation, and those bytes must be
    /// the same frame `encode_framed` would write on the socket.
    #[tokio::test]
    async fn two_subscribers_share_one_encoded_state_frame() {
        let hub = BroadcastHub::new();
        let mut first = hub.subscribe(Topic::State);
        let mut second = hub.subscribe(Topic::State);
        let snapshot = json!({"connected": false});

        hub.publish_state(snapshot.clone());

        let left = first.recv().await.unwrap();
        let right = second.recv().await.unwrap();
        assert!(
            std::sync::Arc::ptr_eq(left.shared(), right.shared()),
            "subscribers cloned the payload instead of sharing one frame"
        );
        let Ok(expected) = encode_framed(&ServerMessage::state_event(snapshot)) else {
            panic!("frame fits");
        };
        assert_eq!(left.as_str(), expected);
    }

    #[tokio::test]
    async fn an_oversized_state_publish_is_dropped_and_warns_once() {
        let hub = BroadcastHub::new();
        let mut state = hub.subscribe(Topic::State);
        let mut logs = hub.subscribe(Topic::Logs);
        let huge = "x".repeat(MAX_IPC_LINE_BYTES);

        hub.publish_state(json!({ "data": huge }));

        assert!(
            state.try_recv().is_err(),
            "an oversized state frame must not be queued"
        );
        let log = logs.try_recv().expect("one warning").decode().unwrap();
        assert!(logs.try_recv().is_err(), "the warning is published once");
        let ServerMessage::Event { topic, data } = log else {
            panic!("expected a log event");
        };
        assert_eq!(topic, Topic::Logs);
        let message = data["message"].as_str().expect("log message");
        assert!(
            message.contains("state snapshot exceeds the frame limit"),
            "{message}"
        );
    }

    struct RefuseSerialize;

    impl serde::Serialize for RefuseSerialize {
        fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("refuse"))
        }
    }

    #[tokio::test]
    async fn unserializable_payload_is_dropped_and_warns_once_on_every_topic() {
        for topic in [Topic::State, Topic::Events, Topic::Logs] {
            let hub = BroadcastHub::new();
            let mut logs = hub.subscribe(Topic::Logs);
            let mut other = (topic != Topic::Logs).then(|| hub.subscribe(topic));

            assert!(
                !hub.publish_payload(topic, &RefuseSerialize),
                "{topic:?} should be dropped"
            );
            if let Some(other) = other.as_mut() {
                assert!(
                    other.try_recv().is_err(),
                    "{topic:?} delivered a frame that could not be serialized"
                );
            }

            let frame = logs.try_recv().expect("one warning").decode().unwrap();
            assert!(logs.try_recv().is_err(), "{topic:?} warned more than once");
            let ServerMessage::Event { topic: got, data } = frame else {
                panic!("expected a log event");
            };
            assert_eq!(got, Topic::Logs);
            assert_eq!(data["level"], "warn");
            assert_eq!(
                data["message"],
                format!(
                    "dropped an IPC frame on the {} topic because it could not be serialized",
                    topic.as_str()
                )
            );
        }
    }
}
