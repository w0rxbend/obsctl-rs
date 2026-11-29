use std::path::Path;

use tokio::sync::mpsc;

use crate::{
    domain::result::Result,
    ipc::{
        protocol::{CommandPayload, ServerMessage, TOPIC_EVENTS, TOPIC_LOGS, TOPIC_STATE},
        unix_client::{IpcClient, send_command_within_timeout},
    },
};

/// Long-lived subscription session — receives pushed events only.
pub struct TuiEventSession {
    client: IpcClient,
}

impl TuiEventSession {
    pub async fn connect(path: &Path) -> Result<Self> {
        let mut client = IpcClient::connect(path).await?;
        client
            .subscribe(&[TOPIC_STATE, TOPIC_EVENTS, TOPIC_LOGS])
            .await?;
        Ok(Self { client })
    }

    pub async fn next_event(&mut self) -> Result<ServerMessage> {
        self.client.next_event().await
    }
}

/// Short-lived connection for sending a single command and reading a response.
pub async fn send_command(path: &Path, payload: CommandPayload) -> Result<ServerMessage> {
    let mut client = IpcClient::connect(path).await?;
    send_command_within_timeout(&mut client, payload).await
}

/// The task that forwards this TUI's event session into the event loop.
///
/// At most one runs at a time: a new session replaces the previous forwarder
/// and aborts it. `R` reconnects even while connected, and the old forwarder
/// used to keep running beside the new one, so every log line and event
/// arrived once per press and a socket leaked each time.
pub(in crate::tui) struct SessionForwarder {
    tx: mpsc::Sender<std::result::Result<ServerMessage, String>>,
    current: std::sync::Mutex<Option<tokio::task::AbortHandle>>,
}

impl SessionForwarder {
    pub(in crate::tui) fn new(
        tx: mpsc::Sender<std::result::Result<ServerMessage, String>>,
    ) -> Self {
        Self {
            tx,
            current: std::sync::Mutex::new(None),
        }
    }

    /// Forward `session` from now on, stopping whatever was forwarded before.
    pub(in crate::tui) fn forward(&self, mut session: TuiEventSession) {
        let tx = self.tx.clone();
        let task = tokio::spawn(async move {
            loop {
                match session.next_event().await {
                    Ok(msg) => {
                        if tx.send(Ok(msg)).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e.to_string())).await;
                        break;
                    }
                }
            }
        });
        let previous = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(task.abort_handle());
        if let Some(previous) = previous {
            previous.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pressing `R` while connected used to start a second forwarder without
    /// stopping the first, so every log line and event arrived once per press.
    #[tokio::test]
    async fn a_new_session_stops_the_previous_forwarder() {
        use crate::ipc::{
            broadcast::BroadcastHub, dispatch::CommandDispatch, unix_server::IpcServer,
        };

        let dir = tempfile::tempdir().unwrap();
        let socket_path = dir.path().join("obsctl.sock");
        let hub = std::sync::Arc::new(BroadcastHub::new());
        let server = IpcServer::bind(&socket_path, hub).unwrap();
        let (command_tx, _commands) = mpsc::channel::<CommandDispatch>(8);
        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        tokio::spawn(server.run(command_tx, shutdown_rx));

        let (ipc_tx, _ipc_rx) = mpsc::channel(64);
        let forwarder = SessionForwarder::new(ipc_tx);
        forwarder.forward(TuiEventSession::connect(&socket_path).await.unwrap());
        let first = forwarder.current.lock().unwrap().clone().unwrap();

        forwarder.forward(TuiEventSession::connect(&socket_path).await.unwrap());
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }

        assert!(
            first.is_finished(),
            "the replaced forwarder is still running"
        );
        let second = forwarder.current.lock().unwrap().clone().unwrap();
        assert!(!second.is_finished(), "the new forwarder runs");
    }
}
