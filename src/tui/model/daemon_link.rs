//! Whether the TUI's event session with the daemon is up.

/// The TUI's connection to the daemon. Written only through
/// [`mark_connected`](Self::mark_connected) and
/// [`mark_disconnected`](Self::mark_disconnected).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DaemonLink {
    connected: bool,
}

impl DaemonLink {
    pub fn is_connected(self) -> bool {
        self.connected
    }

    pub fn mark_connected(&mut self) {
        self.connected = true;
    }

    pub fn mark_disconnected(&mut self) {
        self.connected = false;
    }
}
