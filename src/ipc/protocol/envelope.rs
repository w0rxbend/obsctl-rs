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

    pub fn obs_event(event: ObsEventPayload) -> Self {
        Self::Event {
            topic: Topic::Events,
            data: serialize_payload(event, "ObsEventPayload"),
        }
    }

    pub fn log_event(event: LogEvent) -> Self {
        Self::Event {
            topic: Topic::Logs,
            data: serialize_payload(event, "LogEvent"),
        }
    }
}

fn serialize_payload<T: Serialize>(payload: T, label: &'static str) -> Value {
    serde_json::to_value(payload).unwrap_or_else(|error| {
        tracing::warn!(error = %error, label = %label, "failed to serialize IPC payload");
        serde_json::json!({
            "_serialization_error": true,
            "_payload": label,
            "_message": error.to_string(),
        })
    })
}
