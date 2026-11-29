//! Background tasks the event loop starts: the volume debouncer.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use tokio::sync::mpsc;

use crate::tui::gateway::send_set_volume;

/// Trailing-edge debounce for volume changes. Receives the latest desired
/// percentage per input, coalesces a burst of keypresses, and issues a single
/// `set_volume` command per input once the user pauses for `DEBOUNCE`. Running
/// on its own task keeps the TUI event loop free of the blocking IPC round-trip,
/// and coalescing avoids flooding OBS with intermediate volume steps.
pub(super) fn spawn_volume_debouncer(
    socket_path: PathBuf,
    mut rx: mpsc::UnboundedReceiver<(String, u8)>,
    status_tx: mpsc::Sender<String>,
) {
    const DEBOUNCE: Duration = Duration::from_millis(120);
    tokio::spawn(async move {
        let mut pending: HashMap<String, u8> = HashMap::new();
        loop {
            tokio::select! {
                msg = rx.recv() => {
                    match msg {
                        // Keep only the latest target per input; earlier steps
                        // in the burst never need to reach OBS.
                        Some((name, percent)) => { pending.insert(name, percent); }
                        None => break, // TUI shut down; stop the debouncer.
                    }
                }
                // Re-created each iteration, so every new keypress restarts the
                // timer (trailing edge). Disabled while there is nothing pending.
                _ = tokio::time::sleep(DEBOUNCE), if !pending.is_empty() => {
                    for (name, percent) in pending.drain() {
                        let result = send_set_volume(&socket_path, &name, percent).await;
                        // Cosmetic status only; drop it rather than block if the
                        // UI is slow to drain.
                        let _ = status_tx.try_send(result);
                    }
                }
            }
        }
    });
}
