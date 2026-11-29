//! The per-connection task that turns OBS events into snapshot changes and
//! client broadcasts.

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::ipc::broadcast::BroadcastHub;
use crate::obs::events::ObsEvent;
use crate::server::log_relay::{ServerLog, targets};
use crate::server::state::StateStore;
use crate::server::supervisor::connection_scope::ConnectionScope;
use crate::server::supervisor::event_adapter::{
    log_obs_event, needs_full_refresh, normalize_obs_event,
};

/// Fold every OBS event into the cached snapshot and fan it out to clients,
/// asking for a full refresh when an event says a list has changed.
pub(crate) fn spawn_event_pump(
    scope: &mut ConnectionScope,
    mut event_rx: mpsc::Receiver<ObsEvent>,
    state: StateStore,
    hub: Arc<BroadcastHub>,
    refresh_tx: mpsc::Sender<()>,
) {
    let log = ServerLog::new(Arc::clone(&hub), targets::SUPERVISOR);
    scope.spawn(async move {
        while let Some(event) = event_rx.recv().await {
            let needs_full_refresh = needs_full_refresh(&event);

            // Log notable remote OBS changes before applying them.
            log_obs_event(&log, &event);
            state.apply_event(event.clone()).await;
            if let Some(payload) = normalize_obs_event(&event) {
                hub.publish_obs_event(payload);
            }

            // Refreshing inline would block this loop for a dozen-plus
            // obs-websocket round-trips, back-pressuring the bounded event
            // channel and delaying every mute, volume, and scene change
            // queued behind it. A full channel means a refresh is already
            // pending, which is all the signal we need.
            if needs_full_refresh {
                let _ = refresh_tx.try_send(());
            }
        }
    });
}
