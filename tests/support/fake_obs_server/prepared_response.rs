//! Canned replies a test installs for one request type.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::Semaphore;

/// A prepared response for a given requestType.
#[derive(Clone)]
pub struct PreparedResponse {
    pub ok: bool,
    pub data: Value,
    pub comment: Option<String>,
    /// When true the server silently discards the request without sending any reply.
    pub no_reply: bool,
    /// Delay before sending the response, used to simulate a late OBS reply.
    pub delay: Option<Duration>,
    /// When set, the response waits here until the test releases it — see
    /// [`PreparedResponse::gated`].
    pub(super) gate: Option<Arc<Semaphore>>,
}

impl PreparedResponse {
    pub fn success(data: Value) -> Self {
        Self {
            ok: true,
            data,
            comment: None,
            no_reply: false,
            delay: None,
            gate: None,
        }
    }

    pub fn error(comment: &str) -> Self {
        Self {
            ok: false,
            data: Value::Null,
            comment: Some(comment.to_string()),
            no_reply: false,
            delay: None,
            gate: None,
        }
    }

    /// The server receives the request but never sends a response, simulating a stalled OBS.
    pub fn no_reply() -> Self {
        Self {
            ok: false,
            data: Value::Null,
            comment: None,
            no_reply: true,
            delay: None,
            gate: None,
        }
    }

    /// The server receives the request and sends this response only after `delay`.
    pub fn delayed(mut self, delay: Duration) -> Self {
        self.delay = Some(delay);
        self
    }

    /// The server receives the request and holds the reply until the test says
    /// so, through the returned [`ResponseGate`].
    ///
    /// This is how a test makes a command take a controllable amount of time
    /// inside the daemon without timing anything: the command is stuck in its
    /// OBS round trip for exactly as long as the test leaves the gate shut, so
    /// there is no delay to guess at and no race to lose.
    ///
    /// The connection handling the gated request waits with it, so any *other*
    /// request on the same connection is held too. A test that needs something
    /// to happen while the gate is shut must therefore choose something that
    /// does not go to OBS at all.
    pub fn gated(mut self) -> (Self, ResponseGate) {
        let gate = Arc::new(Semaphore::new(0));
        self.gate = Some(Arc::clone(&gate));
        (self, ResponseGate(gate))
    }
}

/// Releases responses held by [`PreparedResponse::gated`], one per call.
#[derive(Clone)]
pub struct ResponseGate(Arc<Semaphore>);

impl ResponseGate {
    /// Let one held request answer.
    pub fn release(&self) {
        self.0.add_permits(1);
    }
}
