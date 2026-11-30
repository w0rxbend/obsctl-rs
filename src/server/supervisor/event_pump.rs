//! The per-connection task that turns OBS events into snapshot changes and
//! client broadcasts.

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::ipc::broadcast::BroadcastHub;
use crate::ipc::protocol::ObsEventPayload;
use crate::obs::events::ObsEvent;
use crate::server::log_relay::{ServerLog, targets};
use crate::server::state::StateStore;
use crate::server::supervisor::connection_scope::ConnectionScope;
use crate::server::supervisor::event_adapter::{
    log_obs_event, meter_payload, needs_full_refresh, normalize_obs_event,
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
            if let Some(payload) = folded_payload(&state, event).await {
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

/// Client payload for `event`.
///
/// Meter samples do not change the snapshot: the reducer ignores them.
/// Moving the level vector into the payload skips the write lock and a
/// second copy of every name. Every other event is moved into the snapshot
/// after the payload has copied the fields it keeps.
async fn folded_payload(state: &StateStore, event: ObsEvent) -> Option<ObsEventPayload> {
    match event {
        ObsEvent::InputVolumeMeters { inputs } => Some(meter_payload(inputs)),
        event => {
            let payload = normalize_obs_event(&event);
            state.apply_event(event).await;
            payload
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::ipc::broadcast::BroadcastHub;
    use crate::ipc::protocol::ObsEventPayload;
    use crate::obs::events::ObsEvent;
    use crate::server::state::StateStore;

    use super::folded_payload;

    #[tokio::test]
    async fn meter_fold_moves_the_level_names_and_leaves_the_snapshot() {
        let state = StateStore::new(Arc::new(BroadcastHub::new()));
        let name = "microphone".to_string();
        let name_ptr = name.as_ptr();
        let payload = folded_payload(
            &state,
            ObsEvent::InputVolumeMeters {
                inputs: vec![(name, 0.4)],
            },
        )
        .await;

        let Some(ObsEventPayload::InputVolumeMeters { inputs }) = payload else {
            panic!("meters must still be published");
        };
        assert_eq!(inputs[0].name.as_ptr(), name_ptr);
        assert_eq!(inputs[0].level, 0.4);
        assert_eq!(state.generation(), 0);
        assert!(state.snapshot().await.audio_inputs.is_empty());
    }

    #[tokio::test]
    async fn scene_fold_still_updates_the_snapshot_before_the_payload_is_returned() {
        let state = StateStore::new(Arc::new(BroadcastHub::new()));
        let payload = folded_payload(
            &state,
            ObsEvent::CurrentProgramSceneChanged {
                scene_name: "Live".to_string(),
            },
        )
        .await;

        assert_eq!(
            state.snapshot().await.current_scene.as_deref(),
            Some("Live")
        );
        assert_eq!(
            payload,
            Some(ObsEventPayload::CurrentProgramSceneChanged {
                scene_name: "Live".to_string(),
            })
        );
    }
}
