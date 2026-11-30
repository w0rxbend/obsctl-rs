//! The two message envelopes: what a client sends and what the daemon sends back.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::command::CommandPayload;
use super::error_code::ErrorPayload;
use super::events::{LogEvent, ObsEventPayload};
use super::topic::Topic;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Command { id: String, command: CommandPayload },
    Subscribe { id: String, topics: Vec<String> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Response {
        id: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<ErrorPayload>,
    },
    Event {
        topic: Topic,
        data: Value,
    },
}

impl ServerMessage {
    /// A successful reply to request `id`.
    pub fn success(id: String, result: Value) -> Self {
        Self::Response {
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    /// A failed reply to request `id`.
    pub fn failure(id: String, error: ErrorPayload) -> Self {
        Self::Response {
            id,
            ok: false,
            result: None,
            error: Some(error),
        }
    }

    /// A `state` topic event carrying `snapshot`, already serialized.
    pub fn state_event(snapshot: Value) -> Self {
        Self::Event {
            topic: Topic::State,
            data: snapshot,
        }
    }

    /// `None` when `event` cannot be serialized. Callers drop that frame.
    pub fn obs_event(event: ObsEventPayload) -> Option<Self> {
        Self::try_event(Topic::Events, &event)
    }

    /// `None` when `event` cannot be serialized. Callers drop that frame.
    pub fn log_event(event: LogEvent) -> Option<Self> {
        Self::try_event(Topic::Logs, &event)
    }

    pub(crate) fn try_event<T: Serialize>(topic: Topic, payload: &T) -> Option<Self> {
        let data = match serde_json::to_value(payload) {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!(
                    topic = topic.as_str(),
                    error = %error,
                    "dropping an IPC frame that could not be serialized"
                );
                return None;
            }
        };
        Some(Self::Event { topic, data })
    }
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::ser::Serializer;

    use super::{ServerMessage, Topic};

    struct RefuseSerialize;

    impl Serialize for RefuseSerialize {
        fn serialize<S: Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("refuse"))
        }
    }

    #[test]
    fn serialization_failure_returns_no_message() {
        assert!(ServerMessage::try_event(Topic::Events, &RefuseSerialize).is_none());
        assert!(ServerMessage::try_event(Topic::Logs, &RefuseSerialize).is_none());
        assert!(ServerMessage::try_event(Topic::State, &RefuseSerialize).is_none());
    }
}
