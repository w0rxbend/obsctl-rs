//! A fake obsctl daemon: a real `IpcServer` that answers every command with
//! one canned reply. For client tests (CLI, IPC) that need a socket to talk to
//! but not the daemon behind it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use serde_json::Value;
use tokio::sync::{mpsc, watch};

use obsctl_rs::ipc::{
    broadcast::BroadcastHub,
    dispatch::CommandDispatch,
    protocol::{CommandPayload, ErrorPayload, ServerMessage},
    unix_server::IpcServer,
};

/// How the fake daemon answers.
#[derive(Clone)]
pub enum FakeIpcReply {
    Success(Value),
    Error {
        code: String,
        message: String,
    },
    /// Reply with a description of the command that was received.
    ///
    /// This is how a test can tell *which* daemon command a subcommand turned
    /// into: the payload comes off the real wire, built by the real CLI, so no
    /// hand-written fixture can drift away from what is actually sent.
    Echo,
}

impl FakeIpcReply {
    pub fn success(response: Value) -> Self {
        Self::Success(response)
    }

    pub fn error(code: &str, message: &str) -> Self {
        Self::Error {
            code: code.to_string(),
            message: message.to_string(),
        }
    }

    fn into_response(self, id: String, payload: &CommandPayload) -> ServerMessage {
        match self {
            Self::Success(result) => ServerMessage::Response {
                id,
                ok: true,
                result: Some(result),
                error: None,
            },
            Self::Echo => ServerMessage::Response {
                id,
                ok: true,
                result: Some(serde_json::json!({
                    // `message` is what the CLI prints without `--json`, so the
                    // command name is readable from plain stdout too.
                    "message": payload.name,
                    "command": payload.name,
                    "args": payload.args,
                })),
                error: None,
            },
            Self::Error { code, message } => ServerMessage::Response {
                id,
                ok: false,
                result: None,
                error: Some(ErrorPayload::from_code(code, message)),
            },
        }
    }
}

/// The names of the daemon commands a fake daemon has been sent, in order.
#[derive(Clone, Default)]
pub struct RecordedCommands(Arc<Mutex<Vec<String>>>);

impl RecordedCommands {
    fn record(&self, name: &str) {
        self.0.lock().unwrap().push(name.to_string());
    }

    pub fn recorded(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

/// A fake daemon running in the current tokio runtime.
pub struct FakeIpcDaemon {
    /// Publish here to reach the daemon's subscribers.
    pub hub: Arc<BroadcastHub>,
    shutdown: watch::Sender<bool>,
}

impl Drop for FakeIpcDaemon {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
    }
}

/// Bind `socket_path` and answer every command with `reply`, recording each
/// command name in `log` first. Accepts connections on return.
pub fn serve(
    socket_path: &Path,
    reply: FakeIpcReply,
    log: Option<RecordedCommands>,
) -> FakeIpcDaemon {
    let hub = Arc::new(BroadcastHub::new());
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<CommandDispatch>(64);
    let (shutdown, shutdown_rx) = watch::channel(false);
    let server = IpcServer::bind(socket_path, Arc::clone(&hub)).expect("the fake daemon binds");
    tokio::spawn(server.run(cmd_tx, shutdown_rx.clone()));

    let mut stop = shutdown_rx;
    tokio::spawn(async move {
        loop {
            tokio::select! {
                dispatch = cmd_rx.recv() => {
                    let Some(dispatch) = dispatch else { break };
                    // Recorded before the reply goes out, so a test that reads
                    // the log after the client has exited sees a complete list.
                    if let Some(log) = &log {
                        log.record(&dispatch.payload.name);
                    }
                    let msg = reply.clone().into_response(dispatch.id.clone(), &dispatch.payload);
                    let _ = dispatch.reply.send(msg);
                }
                _ = stop.changed() => break,
            }
        }
    });
    FakeIpcDaemon { hub, shutdown }
}

/// A fake daemon on its own thread and runtime, for synchronous tests that
/// run the CLI as a child process. Dropping it stops the daemon and joins the
/// thread.
pub struct FakeIpcDaemonThread {
    shutdown: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for FakeIpcDaemonThread {
    fn drop(&mut self) {
        drop(self.shutdown.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn spawn_on_thread(
    socket_path: PathBuf,
    reply: FakeIpcReply,
    log: Option<RecordedCommands>,
) -> FakeIpcDaemonThread {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let _daemon = serve(&socket_path, reply, log);
            let _ = ready_tx.send(());
            // The sender is dropped when the guard is; wait for that off the
            // runtime's thread so the daemon keeps serving meanwhile.
            let _ = tokio::task::spawn_blocking(move || stop_rx.recv()).await;
        });
    });
    ready_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("the fake daemon binds");
    FakeIpcDaemonThread {
        shutdown: Some(stop_tx),
        thread: Some(thread),
    }
}
