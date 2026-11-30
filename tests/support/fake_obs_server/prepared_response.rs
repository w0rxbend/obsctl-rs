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
    /// When set, the response waits here until the test releases it — see
    /// [`PreparedResponse::gated`]. The connection stops reading until then.
    pub(super) gate: Option<Arc<Semaphore>>,
    /// Like [`gate`](Self::gate), but the connection keeps reading. See
    /// [`PreparedResponse::parked`].
    pub(super) park: Option<Arc<Semaphore>>,
    /// When set, the reply is sent later and the connection keeps reading.
    /// See [`PreparedResponse::delayed`].
    pub(super) delay: Option<Duration>,
    /// OBS event payloads (`eventType` + `eventData`) written immediately
    /// before the reply, so the reply sits behind them on the socket.
    pub(super) events_before_reply: Vec<Value>,
}

impl PreparedResponse {
    pub fn success(data: Value) -> Self {
        Self {
            ok: true,
            data,
            comment: None,
            no_reply: false,
            gate: None,
            park: None,
            delay: None,
            events_before_reply: Vec::new(),
        }
    }

    pub fn error(comment: &str) -> Self {
        Self {
            ok: false,
            data: Value::Null,
            comment: Some(comment.to_string()),
            no_reply: false,
            gate: None,
            park: None,
            delay: None,
            events_before_reply: Vec::new(),
        }
    }

    /// The server receives the request but never sends a response, simulating a stalled OBS.
    pub fn no_reply() -> Self {
        Self {
            ok: false,
            data: Value::Null,
            comment: None,
            no_reply: true,
            gate: None,
            park: None,
            delay: None,
            events_before_reply: Vec::new(),
        }
    }

    /// Write these OBS events, then the reply, on the same connection.
    ///
    /// The reply bytes are already behind the events, so a client that stops
    /// reading while it delivers an event cannot see the reply. A delay on
    /// the same response is ignored: the events have to stay in front of the
    /// reply, and the delay path sends the reply later from another arm.
    pub fn events_before_reply(mut self, events: Vec<Value>) -> Self {
        self.events_before_reply = events;
        self
    }

    /// Answer after `delay` while still reading other requests.
    ///
    /// Unlike [`gated`](Self::gated), this does not hold the connection: the
    /// fake accepts the next request during the wait, so independent requests
    /// overlap. A zero delay is sent immediately. A gate on the same response
    /// wins and this delay is ignored: the gate's job is to hold the
    /// connection.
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

    /// Hold this reply until [`ResponseGate::release`], without stalling the
    /// socket.
    ///
    /// [`gated`](Self::gated) waits inside the read loop, so nothing else on
    /// that connection — the other refresh, an event — can move until the
    /// gate opens. Two refreshes share one OBS socket. Parking the reply is
    /// what lets the later refresh finish and publish while the earlier one
    /// is still held.
    ///
    /// A delay or `events_before_reply` on the same response is ignored: the
    /// reply is the thing being held, and it is sent as it stood when the
    /// request arrived.
    pub fn parked(mut self) -> (Self, ResponseGate) {
        let gate = Arc::new(Semaphore::new(0));
        self.park = Some(Arc::clone(&gate));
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
