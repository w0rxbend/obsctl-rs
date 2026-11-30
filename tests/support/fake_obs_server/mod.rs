//! Fake OBS WebSocket server for integration tests.
//!
//! Binds a random local port, runs the obs-websocket 5.x handshake, and
//! answers requests from prepared responses or the default world. Tests
//! control the server through the returned `FakeObsHandle`.

mod frames;
mod prepared_response;
mod world;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore, broadcast, mpsc, oneshot, watch};
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use frames::{Reply, Request, WsSink};
pub use prepared_response::{PreparedResponse, ResponseGate};

/// Character length of names from [`FakeObsHandle::with_scenes`] and
/// [`FakeObsHandle::with_inputs`]. The lib frame-budget test uses the same
/// length for its realistic scene and input list.
pub const REALISTIC_NAME_CHARS: usize = 40;

fn padded_name(prefix: &str, index: usize, len: usize) -> String {
    let mut name = format!("{prefix}{index:02}");
    if name.len() < len {
        name.push_str(&"x".repeat(len - name.len()));
    }
    name.truncate(len);
    name
}

/// Whether the fake asks clients to authenticate.
#[derive(Clone)]
pub enum FakeObsAuth {
    None,
    /// Send a challenge and accept only the response computed from this password.
    Password(String),
}

impl FakeObsAuth {
    pub fn password(password: &str) -> Self {
        Self::Password(password.to_string())
    }
}

struct ServerState {
    /// Per requestType response overrides.
    responses: HashMap<String, PreparedResponse>,
    /// Events to push once identified.
    pending_events: Vec<Value>,
}

type SharedState = Arc<Mutex<ServerState>>;

/// Handle returned to tests.
pub struct FakeObsHandle {
    pub addr: SocketAddr,
    state: SharedState,
    /// Every request received, as (requestType, requestData). Unbounded, so a
    /// test that never reads it cannot stall the server.
    pub requests: mpsc::UnboundedReceiver<(String, Value)>,
    connections: Arc<ConnectionCounts>,
    shutdown: oneshot::Sender<()>,
    /// Broadcast to disconnect all active connection handlers.
    disconnect_tx: broadcast::Sender<()>,
    /// Broadcast OBS events to all active connection handlers.
    event_tx: broadcast::Sender<Value>,
}

impl FakeObsHandle {
    /// Override the response for a given requestType.
    pub async fn set_response(&self, request_type: &str, response: PreparedResponse) {
        self.state
            .lock()
            .await
            .responses
            .insert(request_type.to_string(), response);
    }

    /// Queue an OBS event to push to the client after identification.
    pub async fn push_event(&self, event_type: &str, event_data: Value) {
        let event = json!({ "eventType": event_type, "eventData": event_data });
        self.state.lock().await.pending_events.push(event);
    }

    /// Emit an OBS event to currently connected clients.
    pub fn emit_event(&self, event_type: &str, event_data: Value) {
        let event = json!({ "eventType": event_type, "eventData": event_data });
        let _ = self.event_tx.send(event);
    }

    /// Wait for the next request of `request_type`, skipping others, and
    /// return its requestData. Panics after `timeout`.
    pub async fn wait_for_request(&mut self, request_type: &str, timeout: Duration) -> Value {
        let found = tokio::time::timeout(timeout, async {
            loop {
                let (received, data) = self
                    .requests
                    .recv()
                    .await
                    .expect("the fake OBS stopped reporting requests");
                if received == request_type {
                    return data;
                }
            }
        })
        .await;
        found.unwrap_or_else(|_| panic!("no {request_type} request within {timeout:?}"))
    }

    /// Drop every request recorded so far, so the next `wait_for_request`
    /// only sees requests sent from now on.
    pub fn forget_requests(&mut self) {
        while self.requests.try_recv().is_ok() {}
    }

    /// Replace `GetSceneList` and `GetCurrentProgramScene` with `n` scenes.
    ///
    /// Names are 40 characters. `n == 0` leaves the current scene empty, which
    /// a refresh treats as a scene that is not in the list. The frame-budget
    /// test uses 32.
    pub async fn with_scenes(&self, n: usize) {
        let names: Vec<String> = (0..n)
            .map(|index| padded_name("Scene", index, REALISTIC_NAME_CHARS))
            .collect();
        let current = names.first().cloned().unwrap_or_default();
        let scenes = names
            .iter()
            .enumerate()
            .map(|(index, name)| json!({ "sceneName": name, "sceneIndex": index }))
            .collect::<Vec<_>>();
        self.set_response(
            "GetSceneList",
            PreparedResponse::success(json!({
                "currentProgramSceneName": current,
                "scenes": scenes,
            })),
        )
        .await;
        self.set_response(
            "GetCurrentProgramScene",
            PreparedResponse::success(json!({ "currentProgramSceneName": current })),
        )
        .await;
    }

    /// Replace `GetInputList` with `n` inputs. Mute and volume stay on the
    /// default world, so a refresh can still ask for each one. Names are 40
    /// characters. The frame-budget test uses 16.
    pub async fn with_inputs(&self, n: usize) {
        let inputs = (0..n)
            .map(|index| {
                json!({
                    "inputName": padded_name("Input", index, REALISTIC_NAME_CHARS),
                    "inputKind": "input",
                })
            })
            .collect::<Vec<_>>();
        self.set_response(
            "GetInputList",
            PreparedResponse::success(json!({ "inputs": inputs })),
        )
        .await;
    }

    /// Clients that finished the handshake and are still connected.
    pub fn active_connections(&self) -> usize {
        self.connections.counts.borrow().active
    }

    /// Wait until `n` clients are connected. Panics after 5 s.
    pub async fn wait_for_active_connections(&self, n: usize) {
        self.wait_for_counts(&format!("{n} active connections"), |c| c.active == n)
            .await;
    }

    /// Wait until `n` handshakes have completed since the server started.
    /// Panics after 5 s.
    pub async fn wait_for_handshakes(&self, n: usize) {
        self.wait_for_counts(&format!("{n} handshakes"), |c| c.handshakes >= n)
            .await;
    }

    async fn wait_for_counts(&self, description: &str, done: impl Fn(&Counts) -> bool) {
        let mut counts = self.connections.counts.subscribe();
        let reached =
            tokio::time::timeout(Duration::from_secs(5), counts.wait_for(|c| done(c))).await;
        assert!(
            matches!(reached, Ok(Ok(_))),
            "the fake OBS never saw {description}: {:?}",
            *self.connections.counts.borrow()
        );
    }

    /// Close all active WebSocket connections without stopping the accept loop.
    pub fn disconnect_all(&self) {
        let _ = self.disconnect_tx.send(());
    }

    /// Shut down the fake server (closes the listener and all connections).
    pub fn shutdown(self) {
        let _ = self.disconnect_tx.send(());
        let _ = self.shutdown.send(());
    }
}

/// Handle to a fake OBS that never speaks the protocol — see [`spawn_silent_obs`].
pub struct SilentObsHandle {
    pub addr: SocketAddr,
    /// One item per client that finished the WebSocket upgrade.
    connections: mpsc::Receiver<()>,
    shutdown: oneshot::Sender<()>,
}

impl SilentObsHandle {
    /// Resolve once a client has completed the WebSocket upgrade against this
    /// server, so a test knows the connection attempt it is about to interfere
    /// with is genuinely in flight — without sleeping to guess at it.
    pub async fn wait_for_connection(&mut self) {
        self.connections
            .recv()
            .await
            .expect("silent fake OBS accepted no connection");
    }

    /// Stop accepting, and drop every connection being held open.
    pub fn shutdown(self) {
        let _ = self.shutdown.send(());
    }
}

/// Spawn a fake OBS that accepts the TCP connection and the WebSocket upgrade
/// and then deliberately says nothing at all — no Hello, ever.
///
/// This is the "hung OBS" shape: from the client's point of view the socket is
/// open and healthy, so the connect step succeeds and the obs-websocket
/// handshake is left waiting for a message that never comes. The connection is
/// held open (rather than dropped) so the client waits rather than seeing a
/// close frame.
pub async fn spawn_silent_obs() -> SilentObsHandle {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let (connection_tx, connection_rx) = mpsc::channel::<()>(8);
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        // Every upgraded connection is parked here, keeping the WebSocket
        // alive; they are all dropped together when this task ends.
        let mut held = Vec::new();
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                result = listener.accept() => {
                    let Ok((stream, _)) = result else { break };
                    let Ok(ws_stream) = accept_async(stream).await else { continue };
                    held.push(ws_stream);
                    if connection_tx.send(()).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    SilentObsHandle {
        addr,
        connections: connection_rx,
        shutdown: shutdown_tx,
    }
}

/// What every connection handler shares with the server.
#[derive(Clone)]
struct ConnectionCtx {
    state: SharedState,
    requests: mpsc::UnboundedSender<(String, Value)>,
    auth: FakeObsAuth,
    /// Extra bytes in Hello `d.padding`, so a test can exceed the client frame cap.
    hello_padding_bytes: usize,
    connections: Arc<ConnectionCounts>,
    disconnect_tx: broadcast::Sender<()>,
    event_tx: broadcast::Sender<Value>,
}

/// Spawn a fake OBS server on a random local port.
pub async fn spawn_fake_obs(auth: FakeObsAuth) -> FakeObsHandle {
    spawn_fake_obs_with_hello_padding(auth, 0).await
}

/// Like [`spawn_fake_obs`], with `hello_padding_bytes` of ignored Hello payload.
///
/// The client drops unknown Hello fields, so a normal-sized pad still
/// identifies. A pad past the client frame cap must fail the socket instead.
pub async fn spawn_fake_obs_with_hello_padding(
    auth: FakeObsAuth,
    hello_padding_bytes: usize,
) -> FakeObsHandle {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let (requests_tx, requests_rx) = mpsc::unbounded_channel();
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
    let ctx = ConnectionCtx {
        state: Arc::new(Mutex::new(ServerState {
            responses: HashMap::new(),
            pending_events: Vec::new(),
        })),
        requests: requests_tx,
        auth,
        hello_padding_bytes,
        connections: Arc::new(ConnectionCounts::default()),
        disconnect_tx: broadcast::channel(8).0,
        event_tx: broadcast::channel(16).0,
    };

    let handle = FakeObsHandle {
        addr,
        state: Arc::clone(&ctx.state),
        requests: requests_rx,
        connections: Arc::clone(&ctx.connections),
        shutdown: shutdown_tx,
        disconnect_tx: ctx.disconnect_tx.clone(),
        event_tx: ctx.event_tx.clone(),
    };

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                result = listener.accept() => {
                    let Ok((stream, _)) = result else { break };
                    tokio::spawn(handle_connection(stream, ctx.clone()));
                }
            }
        }
    });

    handle
}

/// How many clients are identified now, and how many ever were.
#[derive(Debug, Clone, Copy, Default)]
struct Counts {
    active: usize,
    handshakes: usize,
}

#[derive(Default)]
struct ConnectionCounts {
    counts: watch::Sender<Counts>,
}

/// Counts a connection as active for as long as it lives.
struct ActiveConnection(Arc<ConnectionCounts>);

impl ActiveConnection {
    fn open(counts: &Arc<ConnectionCounts>) -> Self {
        counts.counts.send_modify(|c| {
            c.active += 1;
            c.handshakes += 1;
        });
        Self(Arc::clone(counts))
    }
}

impl Drop for ActiveConnection {
    fn drop(&mut self) {
        self.0.counts.send_modify(|c| c.active -= 1);
    }
}

async fn handle_connection(stream: TcpStream, ctx: ConnectionCtx) {
    // Subscribed before the handshake, so nothing sent during it is missed.
    let mut disconnect_rx = ctx.disconnect_tx.subscribe();
    let mut event_rx = ctx.event_tx.subscribe();
    let Ok(ws_stream) = accept_async(stream).await else {
        return;
    };
    let (mut sink, mut source) = ws_stream.split();

    if frames::run_handshake(&mut sink, &mut source, &ctx.auth, ctx.hello_padding_bytes)
        .await
        .is_none()
    {
        return;
    }
    let _active = ActiveConnection::open(&ctx.connections);

    drain_pending_events(&mut sink, &ctx.state).await;
    let mut deferred: Vec<DeferredReply> = Vec::new();
    let mut parked: Vec<ParkedReply> = Vec::new();
    loop {
        let next_due = deferred.iter().map(|reply| reply.at).min();
        let parked_gate = parked.first().map(|reply| Arc::clone(&reply.semaphore));
        // Biased, events first: an event emitted while a reply was held is
        // delivered right after that reply, before any later request is
        // answered, as OBS does for events it has already raised.
        tokio::select! {
            biased;
            event = event_rx.recv() => {
                if !forward_event(&mut sink, event).await {
                    break;
                }
            }
            _ = disconnect_rx.recv() => {
                let _ = sink.send(Message::Close(None)).await;
                break;
            }
            _ = async {
                match next_due {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            }, if next_due.is_some() => {
                if !send_due_replies(&mut sink, &mut deferred).await {
                    break;
                }
            }
            _ = async {
                match &parked_gate {
                    Some(gate) => {
                        // One permit, one reply. `forget` so the permit is not
                        // returned when this future ends.
                        gate.acquire().await.expect("park semaphore").forget();
                    }
                    None => std::future::pending().await,
                }
            }, if parked_gate.is_some() => {
                let reply = parked.remove(0);
                if sink.send(reply.frame).await.is_err() {
                    break;
                }
            }
            msg = source.next() => {
                match handle_incoming(&mut sink, msg, &ctx).await {
                    Incoming::Stop => break,
                    Incoming::Continue(Some(reply)) => deferred.push(reply),
                    Incoming::Continue(None) => {}
                    Incoming::Parked(reply) => parked.push(reply),
                }
            }
        }
    }
}

/// A reply whose delay has not elapsed. The connection keeps reading until
/// `at`, so other requests overlap the wait.
struct DeferredReply {
    at: tokio::time::Instant,
    frame: Message,
}

/// What one incoming frame did to the connection.
enum Incoming {
    Stop,
    /// Stay open. `Some` is a reply to send once its delay elapses.
    Continue(Option<DeferredReply>),
    /// Stay open, and send `reply` once its gate is released. The connection
    /// keeps reading until then.
    Parked(ParkedReply),
}

/// A reply held by [`PreparedResponse::parked`].
struct ParkedReply {
    semaphore: Arc<Semaphore>,
    frame: Message,
}

/// Send every deferred reply whose delay has elapsed, in the order the
/// requests arrived. `false` ends the connection.
async fn send_due_replies(sink: &mut WsSink, deferred: &mut Vec<DeferredReply>) -> bool {
    let now = tokio::time::Instant::now();
    let mut waiting = Vec::new();
    for reply in deferred.drain(..) {
        if reply.at <= now {
            if sink.send(reply.frame).await.is_err() {
                return false;
            }
        } else {
            waiting.push(reply);
        }
    }
    *deferred = waiting;
    true
}

/// Push any events queued before this connection identified.
async fn drain_pending_events(sink: &mut WsSink, state: &SharedState) {
    let mut st = state.lock().await;
    for event in st.pending_events.drain(..) {
        let _ = sink.send(frames::event_frame(&event)).await;
    }
}

/// Forward a broadcast event to this connection; `false` ends the connection.
async fn forward_event(
    sink: &mut WsSink,
    event: Result<Value, broadcast::error::RecvError>,
) -> bool {
    match event {
        Ok(event) => sink.send(frames::event_frame(&event)).await.is_ok(),
        Err(broadcast::error::RecvError::Lagged(_)) => true,
        Err(broadcast::error::RecvError::Closed) => false,
    }
}

/// Handle one message from the client.
async fn handle_incoming(
    sink: &mut WsSink,
    msg: Option<Result<Message, WsError>>,
    ctx: &ConnectionCtx,
) -> Incoming {
    let text = match msg {
        Some(Ok(Message::Text(t))) => t,
        Some(Ok(Message::Binary(b))) => String::from_utf8(b).unwrap_or_default(),
        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return Incoming::Stop,
        Some(Ok(_)) => return Incoming::Continue(None),
    };
    let Some(request) = frames::parse_request(&text) else {
        return Incoming::Continue(None);
    };

    let _ = ctx
        .requests
        .send((request.request_type.clone(), request.data.clone()));

    let prepared = ctx
        .state
        .lock()
        .await
        .responses
        .get(&request.request_type)
        .cloned();
    let (reply, delay, events_before_reply) = match prepared {
        Some(prepared) if prepared.no_reply => return Incoming::Continue(None),
        Some(prepared) if prepared.park.is_some() => {
            let semaphore = Arc::clone(
                prepared
                    .park
                    .as_ref()
                    .expect("park is checked by the match guard"),
            );
            let frame = frames::response_frame(&request, prepared_reply(prepared));
            return Incoming::Parked(ParkedReply { semaphore, frame });
        }
        Some(prepared) => {
            // A gate holds the connection, so a delay on the same response
            // would not overlap anything. Ignore it. Events queued in front
            // of the reply also ignore a delay: they have to precede those
            // bytes, and the delay path sends the reply from another arm.
            let events_before_reply = prepared.events_before_reply.clone();
            let delay = if prepared.gate.is_some() || !events_before_reply.is_empty() {
                None
            } else {
                prepared.delay.filter(|wait| !wait.is_zero())
            };
            match wait_for_release(&prepared).await {
                Some(()) => (prepared_reply(prepared), delay, events_before_reply),
                None => return Incoming::Stop,
            }
        }
        None => (default_reply(&request), None, Vec::new()),
    };
    let frame = frames::response_frame(&request, reply);
    if let Some(delay) = delay {
        return Incoming::Continue(Some(DeferredReply {
            at: tokio::time::Instant::now() + delay,
            frame,
        }));
    }
    if !send_events(sink, &events_before_reply).await || sink.send(frame).await.is_err() {
        Incoming::Stop
    } else {
        Incoming::Continue(None)
    }
}

/// Write OBS event frames. `false` ends the connection.
async fn send_events(sink: &mut WsSink, events: &[Value]) -> bool {
    for event in events {
        if sink.send(frames::event_frame(event)).await.is_err() {
            return false;
        }
    }
    true
}

/// Wait out the prepared gate; `None` means the gate was dropped, which ends
/// the connection.
async fn wait_for_release(prepared: &PreparedResponse) -> Option<()> {
    if let Some(gate) = &prepared.gate {
        // One permit per held request: the request stays here until the test
        // calls `ResponseGate::release`.
        gate.acquire().await.ok()?.forget();
    }
    Some(())
}

fn prepared_reply(prepared: PreparedResponse) -> Reply {
    if prepared.ok {
        Reply::Success(prepared.data)
    } else {
        Reply::Failure(prepared.comment)
    }
}

fn default_reply(request: &Request) -> Reply {
    world::default_obs_world(&request.request_type)
        .map_or(Reply::UnknownRequestType, Reply::Success)
}
