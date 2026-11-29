//! Subscription topics and the validation of a subscribe request.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::envelope::ServerMessage;
use super::error_code::{ErrorPayload, PublicErrorCode};
use super::limits::MAX_SUBSCRIBE_TOPICS;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubscribeTopicsError {
    EmptyList,
    TooManyTopics { provided: usize, limit: usize },
    UnknownTopics(Vec<String>),
}

impl SubscribeTopicsError {
    pub fn as_protocol_error_message(&self) -> String {
        match self {
            Self::EmptyList => "topics list must not be empty".to_string(),
            Self::TooManyTopics { .. } => "too many topics in subscribe request".to_string(),
            Self::UnknownTopics(invalid) => {
                format!("unknown topics: {}", invalid.join(", "))
            }
        }
    }

    pub fn to_protocol_response(&self, id: String) -> ServerMessage {
        ServerMessage::failure(
            id,
            ErrorPayload::new(
                PublicErrorCode::IpcProtocolError,
                self.as_protocol_error_message(),
            ),
        )
    }
}

/// Turn the strings a client sent in a subscribe request into the topics the
/// session should be signed up for.
///
/// The request stays string-typed on the wire because that is what the
/// protocol promised; this is where those strings stop being strings. Topics
/// repeated in one request collapse to a single subscription, and the order
/// the client asked for is kept so the acknowledgement echoes something
/// recognisable back.
pub fn normalize_subscribe_topics<I, S>(topics: I) -> Result<Vec<Topic>, SubscribeTopicsError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    // One past the cap is enough to reject. The rest of a hostile list is
    // never allocated; the wire error does not include the count.
    let topics = topics
        .into_iter()
        .take(MAX_SUBSCRIBE_TOPICS + 1)
        .map(|topic| topic.as_ref().to_string())
        .collect::<Vec<_>>();

    if topics.is_empty() {
        return Err(SubscribeTopicsError::EmptyList);
    }

    if topics.len() > MAX_SUBSCRIBE_TOPICS {
        return Err(SubscribeTopicsError::TooManyTopics {
            provided: topics.len(),
            limit: MAX_SUBSCRIBE_TOPICS,
        });
    }

    let mut seen = HashSet::new();
    let mut normalized = Vec::new();
    let mut unknown: Vec<String> = Vec::new();

    for topic in topics {
        match Topic::parse(&topic) {
            Some(parsed) => {
                if seen.insert(parsed) {
                    normalized.push(parsed);
                }
            }
            // Report each unrecognised spelling once. A linear scan is
            // enough: the list was already capped at MAX_SUBSCRIBE_TOPICS.
            None => {
                if !unknown.contains(&topic) {
                    unknown.push(topic);
                }
            }
        }
    }

    if !unknown.is_empty() {
        return Err(SubscribeTopicsError::UnknownTopics(unknown));
    }

    Ok(normalized)
}

/// The wire spellings of the three topics. `Topic` is the type to reason
/// with; these constants exist so callers that hand a topic to a
/// string-typed API (the subscribe wire field, test fixtures) name the same
/// literal `Topic::as_str` returns instead of retyping it.
pub const TOPIC_STATE: &str = "state";

pub const TOPIC_EVENTS: &str = "events";

pub const TOPIC_LOGS: &str = "logs";

/// Typed topic discriminant for `ServerMessage::Event`. Serializes as the
/// lowercase wire string ("state", "events", "logs") to preserve wire compat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Topic {
    State,
    Events,
    Logs,
}

impl Topic {
    /// Every topic, in the order a client normally cares about them. Walking
    /// this is how callers avoid a fourth place that lists the three topics.
    pub const ALL: [Self; 3] = [Self::State, Self::Events, Self::Logs];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::State => TOPIC_STATE,
            Self::Events => TOPIC_EVENTS,
            Self::Logs => TOPIC_LOGS,
        }
    }

    /// Turn a wire string back into a topic. `None` means the string is not
    /// one of the three topics — including when it is empty or carries
    /// control characters, because the comparison is exact.
    pub fn parse(topic: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|known| known.as_str() == topic)
    }
}
