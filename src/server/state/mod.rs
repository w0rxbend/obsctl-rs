//! The daemon's cached snapshot: the store that owns it, broadcasts every
//! change and fences refreshes against events and against each other. The pure
//! rules it applies live in `projection`, `reducer`, `refresh_model` and
//! `metrics`.

mod metrics;
mod projection;
mod reducer;
mod refresh_model;

pub use metrics::*;
pub use projection::*;
pub use refresh_model::*;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use time::OffsetDateTime;
use tokio::sync::{RwLock, RwLockWriteGuard};
use tracing::debug;

use self::reducer::{apply_to_snapshot, set_if_changed};
use crate::domain::aliases::AliasEntry;
use crate::ipc::broadcast::BroadcastHub;
use crate::obs::events::ObsEvent;
use crate::snapshot::ObsSnapshot;

/// One full fetch, identified at the moment it starts.
///
/// Built only by [`StateStore::begin_refresh`]. The generation is the event
/// fence; the sequence orders this fetch against other fetches.
pub struct RefreshTicket {
    generation: u64,
    seq: u64,
}

#[derive(Clone)]
pub struct StateStore {
    inner: Arc<RwLock<ObsSnapshot>>,
    hub: Arc<BroadcastHub>,
    /// Counts events that changed the snapshot. See [`StateStore::generation`].
    generation: Arc<AtomicU64>,
    /// Tickets handed out by [`StateStore::begin_refresh`]. Starts at zero;
    /// the first ticket is one.
    next_refresh_ticket: Arc<AtomicU64>,
    /// Highest refresh ticket that has been published. A ticket below this
    /// started earlier and must not replace the snapshot.
    latest_applied_refresh: Arc<AtomicU64>,
    /// Taken before the write guard drops. Encoding then runs without blocking
    /// readers, and subscribers still see publishes in write order.
    publish_order: Arc<Mutex<()>>,
}

impl StateStore {
    pub fn new(hub: Arc<BroadcastHub>) -> Self {
        Self {
            inner: Arc::new(RwLock::new(ObsSnapshot::default())),
            hub,
            generation: Arc::new(AtomicU64::new(0)),
            next_refresh_ticket: Arc::new(AtomicU64::new(0)),
            latest_applied_refresh: Arc::new(AtomicU64::new(0)),
            publish_order: Arc::new(Mutex::new(())),
        }
    }

    /// Mark the start of one full fetch.
    ///
    /// Two refreshes can be in flight on one connection: the connect-path
    /// fetch and the worker's. [`generation`](Self::generation) does not move
    /// when a refresh publishes, and a list-changed event does not move it
    /// either, so that counter cannot tell which of the two fetches is older.
    /// The sequence on this ticket can. Take it before the first round-trip.
    pub fn begin_refresh(&self) -> RefreshTicket {
        RefreshTicket {
            generation: self.generation(),
            seq: self.next_refresh_ticket.fetch_add(1, Ordering::AcqRel) + 1,
        }
    }

    /// How many times the snapshot has been changed by something other than a
    /// full refresh.
    ///
    /// A full refresh takes a dozen obs-websocket round-trips and builds its
    /// result from replies gathered over all of them, so by the time it is
    /// ready to publish, the state it describes may already be out of date.
    /// Reading this before the fetch and again after tells the refresher
    /// whether anything it is about to overwrite arrived in the meantime.
    ///
    /// Not part of `ObsSnapshot`, so it is not a wire-protocol change.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Record that a write happened: count it, then publish the result.
    ///
    /// Every mutation a slow full refresh can silently undo goes through here,
    /// so that the refresh has one number to compare against rather than a
    /// per-method guess about which writes matter. If only
    /// [`apply_event`](Self::apply_event) counted, a refresh finishing just
    /// after the connection dropped would overwrite
    /// [`mark_disconnected`](Self::mark_disconnected)'s work — republishing
    /// `connected: true` with no error for a dead connection — and then report
    /// that nothing had overtaken it, so nobody would fetch again.
    ///
    /// [`update_stats`](Self::update_stats) deliberately does not call this:
    /// the fields it writes are carried across a refresh by [`PolledMetrics`],
    /// so a refresh cannot clobber them and there is nothing to re-fetch.
    ///
    /// The counter is bumped while the write guard is still held, so a refresh
    /// comparing generations either sees this write in the snapshot it is
    /// replacing or sees the bump. It cannot miss both.
    fn commit(&self, guard: RwLockWriteGuard<'_, ObsSnapshot>) {
        self.generation.fetch_add(1, Ordering::Release);
        self.publish_snapshot(guard);
    }

    /// Clone under the write guard, drop it, then encode.
    ///
    /// The order lock is held across that drop so the next writer cannot
    /// publish ahead of this one while serde runs.
    fn publish_snapshot(&self, guard: RwLockWriteGuard<'_, ObsSnapshot>) {
        let snapshot = (*guard).clone();
        let _order = self
            .publish_order
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        drop(guard);
        Self::broadcast(&self.hub, &snapshot);
    }

    pub async fn snapshot(&self) -> ObsSnapshot {
        self.inner.read().await.clone()
    }

    /// Run `project` against the cached snapshot and return only what it built.
    ///
    /// [`snapshot`](Self::snapshot) clones every scene, input and profile.
    /// A caller that needs one field uses this instead. `project` runs while
    /// the read guard is held, so it cannot `.await`. It is `Send` because
    /// the closure is held across the lock acquisition.
    pub async fn read<R>(&self, project: impl FnOnce(&ObsSnapshot) -> R + Send) -> R {
        let guard = self.inner.read().await;
        project(&guard)
    }

    /// Alias/shortcut lookup table for scenes, built under the read guard.
    ///
    /// Callers only ever want the projection, not the whole snapshot, so the
    /// projection happens here: the guard is taken, the `Vec` is built, and the
    /// guard is dropped at the end of the expression — never held across an
    /// `.await`.
    pub async fn scene_aliases(&self) -> Vec<AliasEntry> {
        alias_entries(
            self.inner
                .read()
                .await
                .scenes
                .iter()
                .map(|s| (&s.name, &s.alias, &s.shortcut, s.hidden)),
        )
    }

    /// Alias/shortcut lookup table for audio inputs. See
    /// [`scene_aliases`](Self::scene_aliases) for why the projection lives here.
    pub async fn audio_aliases(&self) -> Vec<AliasEntry> {
        alias_entries(
            self.inner
                .read()
                .await
                .audio_inputs
                .iter()
                .map(|a| (&a.name, &a.alias, &a.shortcut, false)),
        )
    }

    /// Overwrite the entire snapshot and broadcast, for a store that has no
    /// other writer yet.
    ///
    /// A running daemon never replaces a snapshot wholesale: every write goes
    /// through [`apply_full_refresh`](Self::apply_full_refresh), which merges.
    /// This is how a test (or `server::wiring` given `DaemonInputs::seed`)
    /// puts a store into a known state before anything reads it. It discards
    /// every field, including the ones the stats poller owns.
    pub(crate) async fn seed(&self, snapshot: ObsSnapshot) {
        let mut guard = self.inner.write().await;
        *guard = snapshot;
        self.commit(guard);
    }

    /// Replace the snapshot with one built from a full OBS fetch.
    ///
    /// `ticket` comes from [`begin_refresh`](Self::begin_refresh) at the start
    /// of the fetch. The return value is `true` when this result must not be
    /// the one left in place, and the caller should fetch again:
    ///
    /// - A newer fetch already published. This one is dropped and does not
    ///   write. List-changed events do not bump [`generation`](Self::generation),
    ///   and neither does a refresh, so the sequence on the ticket is the only
    ///   order the two fetches have.
    /// - An event changed the snapshot while the round-trips were in flight.
    ///   The swap still happens: the fetch's data does not contain that event,
    ///   and reporting it is what makes the caller fetch again.
    ///
    /// Taking the write lock does not make the data current. It makes the swap
    /// atomic, and it is where the ticket is compared so two refreshes cannot
    /// both decide they are the newest.
    ///
    /// One group of fields is carried across rather than replaced: the metrics
    /// the stats poller owns (see [`PolledMetrics`]). A refresh asks OBS about
    /// scenes, inputs and outputs and never about live statistics, so building
    /// the new snapshot leaves those fields at their defaults; copying the
    /// existing values in before the swap is what stops a refresh from blanking
    /// the live bitrate and durations mid-stream.
    #[must_use = "a superseded refresh leaves stale values in the snapshot until another one runs"]
    pub async fn apply_full_refresh(
        &self,
        refreshed: &RefreshedObsState,
        projection: &ConfigProjection,
        ticket: &RefreshTicket,
    ) -> bool {
        let mut snapshot = build_snapshot(refreshed, projection);

        let mut guard = self.inner.write().await;
        // Compared and recorded under the write lock: the other refresh either
        // has already published a higher ticket, or it has not taken the lock yet.
        if ticket.seq < self.latest_applied_refresh.load(Ordering::Acquire) {
            return true;
        }
        self.latest_applied_refresh
            .store(ticket.seq, Ordering::Release);
        // Metrics belong to the stats poller, not to this fetch; carry the
        // ones already in the snapshot across rather than blanking them.
        PolledMetrics::read_from(&guard).write_into(&mut snapshot);
        *guard = snapshot;
        self.publish_snapshot(guard);

        self.generation() != ticket.generation
    }

    /// Record that OBS is reachable, along with the versions the handshake
    /// reported, and broadcast.
    ///
    /// The normal way the snapshot becomes `connected` is
    /// [`apply_full_refresh`](Self::apply_full_refresh), which sets the flag as
    /// part of publishing everything it read. This is for the case where that
    /// read failed but the connection itself is fine: the supervisor still
    /// installs the client, so `CommandExecutor::require_obs` hands it to
    /// `scene`, `mute` and `vol` and they work — and a snapshot left saying
    /// `connected: false` would have `obs-status` and the TUI reporting the
    /// opposite of what those commands do.
    ///
    /// `error` is the reason the snapshot is incomplete, so a client can see
    /// why the scene and input lists are missing or older than the connection.
    /// Those lists are left as they are rather than blanked, matching what
    /// [`mark_disconnected`](Self::mark_disconnected) does: last-known is more
    /// use to a reader than empty.
    ///
    /// A repeat that restates the same versions and error does not broadcast.
    /// `updated_at` alone is not a change. The first call of a connection
    /// still publishes, because `connected` moves from false.
    pub async fn mark_connected(&self, versions: &ObsVersions, error: Option<String>) {
        let mut guard = self.inner.write().await;
        // `|` not `||`: a later field must still be written when an earlier one changed.
        let changed = set_if_changed(&mut guard.connected, true)
            | set_if_changed(&mut guard.obs_studio_version, Some(versions.studio.clone()))
            | set_if_changed(
                &mut guard.obs_websocket_version,
                Some(versions.websocket.clone()),
            )
            | set_if_changed(&mut guard.last_error, error);
        if changed {
            guard.updated_at = OffsetDateTime::now_utc();
            self.commit(guard);
        }
    }

    /// Mark OBS as disconnected and record `error`.
    ///
    /// A retry that restates the same link and the same error does not
    /// broadcast. Reconnect attempts still log; they do not wake every client
    /// just to move `updated_at`.
    pub async fn mark_disconnected(&self, error: Option<String>) {
        let mut guard = self.inner.write().await;
        // `|` not `||`: the error must be stored even when `connected` was already false.
        let changed = set_if_changed(&mut guard.connected, false)
            | set_if_changed(&mut guard.last_error, error);
        if changed {
            guard.updated_at = OffsetDateTime::now_utc();
            self.commit(guard);
        }
    }

    /// Apply a single OBS event to the cached snapshot and broadcast.
    pub async fn apply_event(&self, event: ObsEvent) {
        let mut guard = self.inner.write().await;
        if apply_to_snapshot(&mut guard, event) {
            self.commit(guard);
        }
    }

    /// Publish `snapshot` on the `state` topic.
    ///
    /// Called after the write guard is dropped, while `publish_order` is still
    /// held: readers are not blocked on serde, and subscriber order matches
    /// the writes.
    fn broadcast(hub: &BroadcastHub, snapshot: &ObsSnapshot) {
        let data = match serde_json::to_value(snapshot) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("Failed to serialize snapshot for broadcast: {e}");
                return;
            }
        };
        hub.publish_state(data);
        debug!("State broadcast: connected={}", snapshot.connected);
    }

    /// Update the polled performance/bitrate/duration metrics and broadcast.
    /// Called periodically by the stats poller; leaves everything else
    /// (scenes, audio, streaming/recording flags) untouched.
    ///
    /// Broadcasts without going through [`commit`](Self::commit) on purpose —
    /// see the note there about why these fields are outside the staleness
    /// fence.
    pub async fn update_stats(&self, metrics: PolledMetrics) {
        let mut guard = self.inner.write().await;
        metrics.write_into(&mut guard);
        guard.updated_at = OffsetDateTime::now_utc();
        self.publish_snapshot(guard);
    }

    /// Merge scene and audio config metadata into the snapshot and broadcast.
    ///
    /// Called after config load/reload to attach aliases/shortcuts/groups and
    /// to settle which scenes are hidden, so subscribers need the new metadata
    /// pushed to them the same way every other mutation is pushed. Switching
    /// the active scene profile reaches clients this way too: it is not an OBS
    /// event, so the `state` snapshot is the only thing that changes.
    pub async fn merge_config(&self, projection: &ConfigProjection) {
        let mut guard = self.inner.write().await;
        for scene in guard.scenes.iter_mut() {
            let cfg = projection.scene_config(&scene.name);
            apply_scene_config(scene, cfg, &projection.visibility);
        }
        for input in guard.audio_inputs.iter_mut() {
            let cfg = projection.audio_config(&input.name);
            apply_audio_config(input, cfg);
        }
        guard.scene_profiles = projection.scene_profiles.clone();
        guard.active_scene_profile = projection.active_scene_profile.clone();
        guard.updated_at = OffsetDateTime::now_utc();
        self.commit(guard);
    }
}

/// `resolve` works off `AliasEntry`, so both snapshot lists are projected into
/// it the same way.
fn alias_entries<'a>(
    items: impl IntoIterator<Item = (&'a String, &'a Option<String>, &'a Option<String>, bool)>,
) -> Vec<AliasEntry> {
    items
        .into_iter()
        .map(|(name, alias, shortcut, hidden)| AliasEntry {
            name: name.clone(),
            alias: alias.clone(),
            shortcut: shortcut.clone(),
            hidden,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::config::model::{AudioInputConfig, Config, SceneConfig};
    use crate::ipc::broadcast::BroadcastFrame;
    use crate::ipc::protocol::{ServerMessage, Topic};
    use crate::obs::events::ObsEvent;
    use crate::snapshot::{AudioState, ObsSnapshot, ObsStats, SceneState};
    use tokio::sync::broadcast::{Receiver, error::TryRecvError};

    use super::*;
    use crate::config::model::{AudioConfig, SceneProfileConfig};
    use crate::ipc::broadcast::BroadcastHub;

    fn make_store() -> StateStore {
        let hub = Arc::new(BroadcastHub::new());
        StateStore::new(hub)
    }

    /// A projection built the way the daemon builds one — from a whole
    /// `Config` — so these tests go through the same resolution the supervisor
    /// and the executor do rather than a shortcut only tests take.
    fn projection(
        scenes: Vec<SceneConfig>,
        audio_inputs: Vec<AudioInputConfig>,
    ) -> ConfigProjection {
        ConfigProjection::from_config(&Config {
            scenes,
            audio: AudioConfig {
                inputs: audio_inputs,
            },
            ..Config::default()
        })
    }

    /// What a config that mentions nothing projects to: no metadata, and
    /// nothing hidden.
    fn no_config() -> ConfigProjection {
        ConfigProjection::default()
    }

    #[tokio::test]
    async fn seed_broadcasts_state() {
        let store = make_store();
        let mut rx = store.hub.subscribe(Topic::State);

        let snap = ObsSnapshot {
            connected: true,
            current_scene: Some("Main".to_string()),
            ..ObsSnapshot::default()
        };
        store.seed(snap).await;

        let msg = tokio::time::timeout(std::time::Duration::from_millis(200), rx.recv())
            .await
            .expect("timeout")
            .expect("recv error")
            .decode()
            .expect("state frame");

        match msg {
            ServerMessage::Event { topic, data } => {
                assert_eq!(topic, Topic::State);
                assert_eq!(data["connected"], true);
                assert_eq!(data["current_scene"], "Main");
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    /// The frame on the hub is the wire encoding, shared by every subscriber.
    #[tokio::test]
    async fn seed_shares_one_frame_equal_to_the_socket_encoding() {
        let store = make_store();
        let mut first = store.hub.subscribe(Topic::State);
        let mut second = store.hub.subscribe(Topic::State);
        let snap = ObsSnapshot {
            connected: true,
            current_scene: Some("Main".to_string()),
            ..ObsSnapshot::default()
        };
        store.seed(snap.clone()).await;

        let left = first.recv().await.expect("first frame");
        let right = second.recv().await.expect("second frame");
        assert!(
            Arc::ptr_eq(left.shared(), right.shared()),
            "state subscribers must share the encoded frame"
        );
        let Ok(expected) = crate::ipc::codec::encode_framed(&ServerMessage::state_event(
            serde_json::to_value(&snap).expect("snapshot value"),
        )) else {
            panic!("frame fits");
        };
        assert_eq!(left.as_str(), expected);
    }

    #[tokio::test]
    async fn mark_disconnected_clears_connected() {
        let store = make_store();
        let snap = ObsSnapshot {
            connected: true,
            ..ObsSnapshot::default()
        };
        store.seed(snap).await;

        store.mark_disconnected(Some("timeout".to_string())).await;

        let current = store.snapshot().await;
        assert!(!current.connected);
        assert_eq!(current.last_error.as_deref(), Some("timeout"));
    }

    /// The supervisor installs the OBS client even when the connect-path
    /// snapshot fetch fails, so the daemon can serve `scene`/`mute`/`vol`
    /// against a connection whose scene list it never managed to read. The
    /// snapshot has to say so, or `obs-status` reports "disconnected" while
    /// those same commands succeed.
    #[tokio::test]
    async fn mark_connected_records_the_connection_and_why_the_snapshot_is_thin() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                scenes: vec![SceneState {
                    name: "Main".to_string(),
                    ..Default::default()
                }],
                ..ObsSnapshot::default()
            })
            .await;

        store
            .mark_connected(
                &ObsVersions {
                    studio: "30.1.0".to_string(),
                    websocket: "5.3.0".to_string(),
                },
                Some("initial snapshot fetch failed: timeout".to_string()),
            )
            .await;

        let current = store.snapshot().await;
        assert!(current.connected);
        assert_eq!(current.obs_studio_version.as_deref(), Some("30.1.0"));
        assert_eq!(current.obs_websocket_version.as_deref(), Some("5.3.0"));
        assert_eq!(
            current.last_error.as_deref(),
            Some("initial snapshot fetch failed: timeout")
        );
        // Last-known lists survive; blanking them would replace "possibly
        // stale" with "definitely nothing".
        assert_eq!(current.scenes.len(), 1);
    }

    #[tokio::test]
    async fn read_projects_one_field_and_leaves_the_cached_snapshot() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                connected: true,
                last_error: Some("timeout".to_string()),
                scenes: vec![SceneState {
                    name: "Main".to_string(),
                    ..SceneState::default()
                }],
                ..ObsSnapshot::default()
            })
            .await;
        let generation = store.generation();

        let (connected, scene_count, error) = store
            .read(|snapshot| {
                (
                    snapshot.connected,
                    snapshot.scenes.len(),
                    snapshot.last_error.clone(),
                )
            })
            .await;

        assert!(connected);
        assert_eq!(scene_count, 1);
        assert_eq!(error.as_deref(), Some("timeout"));
        assert_eq!(store.generation(), generation);
        assert_eq!(store.snapshot().await.scenes.len(), 1);
    }

    #[tokio::test]
    async fn apply_event_scene_change() {
        let store = make_store();
        let snap = ObsSnapshot {
            scenes: vec![
                SceneState {
                    name: "A".to_string(),
                    active: true,
                    ..Default::default()
                },
                SceneState {
                    name: "B".to_string(),
                    active: false,
                    ..Default::default()
                },
            ],
            current_scene: Some("A".to_string()),
            ..ObsSnapshot::default()
        };
        store.seed(snap).await;

        store
            .apply_event(ObsEvent::CurrentProgramSceneChanged {
                scene_name: "B".to_string(),
            })
            .await;

        let current = store.snapshot().await;
        assert_eq!(current.current_scene.as_deref(), Some("B"));
        assert!(current.scenes[1].active);
        assert!(!current.scenes[0].active);
    }

    /// Every event that changes the snapshot must also move `updated_at`, and
    /// every event that changes nothing must leave it alone.
    /// `apply_to_snapshot` stamps the time in one place for all of them, and
    /// this pins that behaviour.
    #[tokio::test]
    async fn changing_events_advance_updated_at_and_no_ops_do_not() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                streaming: false,
                ..ObsSnapshot::default()
            })
            .await;
        let before = store.snapshot().await.updated_at;

        store
            .apply_event(ObsEvent::StreamStateChanged { active: true })
            .await;
        let after_change = store.snapshot().await;
        assert!(after_change.streaming);
        assert!(
            after_change.updated_at > before,
            "a real change must move the timestamp"
        );

        // OBS re-announcing the state we already hold is not a change.
        store
            .apply_event(ObsEvent::StreamStateChanged { active: true })
            .await;
        assert_eq!(
            store.snapshot().await.updated_at,
            after_change.updated_at,
            "a no-op event must leave the timestamp alone"
        );
    }

    #[tokio::test]
    async fn apply_event_mute_change() {
        let store = make_store();
        let snap = ObsSnapshot {
            audio_inputs: vec![AudioState {
                name: "Mic".to_string(),
                muted: Some(false),
                ..Default::default()
            }],
            ..ObsSnapshot::default()
        };
        store.seed(snap).await;

        store
            .apply_event(ObsEvent::InputMuteStateChanged {
                input_name: "Mic".to_string(),
                muted: true,
            })
            .await;

        let current = store.snapshot().await;
        assert_eq!(current.audio_inputs[0].muted, Some(true));
    }

    /// OBS re-sends the level a fader already sits at. That is not a new
    /// snapshot: the first event writes the three level fields, and the same
    /// event again leaves them, `updated_at`, and the state topic alone.
    #[tokio::test]
    async fn a_repeated_identical_volume_event_publishes_no_state_frame() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                audio_inputs: vec![AudioState {
                    name: "Mic".to_string(),
                    volume_mul: Some(1.0),
                    volume_db: Some(0.0),
                    volume_percent: Some(100),
                    ..Default::default()
                }],
                ..ObsSnapshot::default()
            })
            .await;

        let mut rx = store.hub.subscribe(Topic::State);
        let generation_before = store.generation();
        let event = ObsEvent::InputVolumeChanged {
            input_name: "Mic".to_string(),
            volume_mul: 0.5,
            volume_db: -6.0,
        };

        store.apply_event(event.clone()).await;

        let current = store.snapshot().await;
        let mic = &current.audio_inputs[0];
        assert_eq!(mic.volume_mul, Some(0.5));
        assert_eq!(mic.volume_db, Some(-6.0));
        assert_eq!(mic.volume_percent, Some(71));
        assert_eq!(store.generation(), generation_before + 1);
        assert_eq!(
            state_data(&next_state_frame(&mut rx)),
            (0.5, -6.0, 71),
            "the change must be the frame clients see"
        );
        assert_no_state_frame(&mut rx);

        let stamped = current.updated_at;
        store.apply_event(event).await;

        let again = store.snapshot().await;
        let mic = &again.audio_inputs[0];
        assert_eq!(mic.volume_mul, Some(0.5));
        assert_eq!(mic.volume_db, Some(-6.0));
        assert_eq!(mic.volume_percent, Some(71));
        assert_eq!(again.updated_at, stamped);
        assert_eq!(store.generation(), generation_before + 1);
        assert_no_state_frame(&mut rx);

        // OBS rounds dB on its own. The same multiplier with a new dB is a
        // different level and must still publish.
        store
            .apply_event(ObsEvent::InputVolumeChanged {
                input_name: "Mic".to_string(),
                volume_mul: 0.5,
                volume_db: -6.5,
            })
            .await;
        let shifted = store.snapshot().await;
        assert_eq!(shifted.audio_inputs[0].volume_mul, Some(0.5));
        assert_eq!(shifted.audio_inputs[0].volume_db, Some(-6.5));
        assert_eq!(shifted.audio_inputs[0].volume_percent, Some(71));
        assert!(shifted.updated_at > stamped);
        assert_eq!(store.generation(), generation_before + 2);
        assert_eq!(state_data(&next_state_frame(&mut rx)), (0.5, -6.5, 71));
    }

    /// A retry that restates the same disconnect is not a new snapshot.
    /// `updated_at` moving on its own used to wake every client.
    #[tokio::test]
    async fn a_repeated_disconnect_publishes_no_state_frame() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                connected: true,
                ..ObsSnapshot::default()
            })
            .await;

        let mut rx = store.hub.subscribe(Topic::State);
        let generation_before = store.generation();

        store.mark_disconnected(Some("timeout".to_string())).await;

        let current = store.snapshot().await;
        assert!(!current.connected);
        assert_eq!(current.last_error.as_deref(), Some("timeout"));
        assert_eq!(store.generation(), generation_before + 1);
        let data = state_payload(&next_state_frame(&mut rx));
        assert_eq!(data["connected"], false);
        assert_eq!(data["last_error"], "timeout");
        assert_no_state_frame(&mut rx);

        let stamped = current.updated_at;
        store.mark_disconnected(Some("timeout".to_string())).await;

        let again = store.snapshot().await;
        assert!(!again.connected);
        assert_eq!(again.last_error.as_deref(), Some("timeout"));
        assert_eq!(again.updated_at, stamped);
        assert_eq!(store.generation(), generation_before + 1);
        assert_no_state_frame(&mut rx);

        store
            .mark_disconnected(Some("connection refused".to_string()))
            .await;
        let changed = store.snapshot().await;
        assert!(!changed.connected);
        assert_eq!(changed.last_error.as_deref(), Some("connection refused"));
        assert!(changed.updated_at > stamped);
        assert_eq!(store.generation(), generation_before + 2);
        let data = state_payload(&next_state_frame(&mut rx));
        assert_eq!(data["connected"], false);
        assert_eq!(data["last_error"], "connection refused");
    }

    /// The first call of a connection publishes. A second call with the same
    /// versions and the same reason does not.
    #[tokio::test]
    async fn a_repeated_connect_publishes_no_state_frame() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                scenes: vec![SceneState {
                    name: "Main".to_string(),
                    ..Default::default()
                }],
                ..ObsSnapshot::default()
            })
            .await;

        let mut rx = store.hub.subscribe(Topic::State);
        let generation_before = store.generation();
        let versions = ObsVersions {
            studio: "30.1.0".to_string(),
            websocket: "5.3.0".to_string(),
        };
        let reason = Some("initial snapshot fetch failed: timeout".to_string());

        store.mark_connected(&versions, reason.clone()).await;

        let current = store.snapshot().await;
        assert!(current.connected);
        assert_eq!(current.obs_studio_version.as_deref(), Some("30.1.0"));
        assert_eq!(current.obs_websocket_version.as_deref(), Some("5.3.0"));
        assert_eq!(
            current.last_error.as_deref(),
            Some("initial snapshot fetch failed: timeout")
        );
        assert_eq!(current.scenes.len(), 1);
        assert_eq!(store.generation(), generation_before + 1);
        let data = state_payload(&next_state_frame(&mut rx));
        assert_eq!(data["connected"], true);
        assert_eq!(data["obs_studio_version"], "30.1.0");
        assert_eq!(data["obs_websocket_version"], "5.3.0");
        assert_eq!(data["last_error"], "initial snapshot fetch failed: timeout");
        assert_no_state_frame(&mut rx);

        let stamped = current.updated_at;
        store.mark_connected(&versions, reason).await;

        let again = store.snapshot().await;
        assert!(again.connected);
        assert_eq!(again.obs_studio_version.as_deref(), Some("30.1.0"));
        assert_eq!(again.updated_at, stamped);
        assert_eq!(store.generation(), generation_before + 1);
        assert_no_state_frame(&mut rx);

        store
            .mark_connected(
                &ObsVersions {
                    studio: "30.2.0".to_string(),
                    websocket: "5.3.0".to_string(),
                },
                Some("initial snapshot fetch failed: timeout".to_string()),
            )
            .await;
        let upgraded = store.snapshot().await;
        assert_eq!(upgraded.obs_studio_version.as_deref(), Some("30.2.0"));
        assert_eq!(upgraded.obs_websocket_version.as_deref(), Some("5.3.0"));
        assert!(upgraded.updated_at > stamped);
        assert_eq!(store.generation(), generation_before + 2);
        let data = state_payload(&next_state_frame(&mut rx));
        assert_eq!(data["obs_studio_version"], "30.2.0");
    }

    fn next_state_frame(rx: &mut Receiver<BroadcastFrame>) -> BroadcastFrame {
        rx.try_recv().expect("a state frame")
    }

    fn assert_no_state_frame(rx: &mut Receiver<BroadcastFrame>) {
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            Ok(frame) => panic!("unexpected state frame: {}", frame.as_str()),
            Err(other) => panic!("state topic closed or lagged: {other}"),
        }
    }

    fn state_payload(frame: &BroadcastFrame) -> serde_json::Value {
        match frame.decode().expect("state frame") {
            ServerMessage::Event { topic, data } => {
                assert_eq!(topic, Topic::State);
                data
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    fn state_data(frame: &BroadcastFrame) -> (f64, f64, u8) {
        let mic = &state_payload(frame)["audio_inputs"][0];
        (
            mic["volume_mul"].as_f64().expect("volume_mul"),
            mic["volume_db"].as_f64().expect("volume_db"),
            mic["volume_percent"].as_u64().expect("volume_percent") as u8,
        )
    }

    #[tokio::test]
    async fn apply_event_profile_change() {
        let store = make_store();
        let snap = ObsSnapshot {
            current_profile: Some("Default".to_string()),
            ..ObsSnapshot::default()
        };
        store.seed(snap).await;

        store
            .apply_event(ObsEvent::CurrentProfileChanged {
                profile_name: "Streaming".to_string(),
            })
            .await;

        let current = store.snapshot().await;
        assert_eq!(current.current_profile.as_deref(), Some("Streaming"));
    }

    #[test]
    fn build_snapshot_populates_profiles() {
        let snapshot = build_snapshot(
            &RefreshedObsState {
                versions: ObsVersions {
                    studio: "30.1.0".to_string(),
                    websocket: "5.3.0".to_string(),
                },
                profiles: Listing::new(
                    vec!["Default".to_string(), "Streaming".to_string()],
                    "Streaming",
                ),
                collections: Listing::new(
                    vec!["Podcast".to_string(), "Gaming".to_string()],
                    "Gaming",
                ),
                ..RefreshedObsState::default()
            },
            &no_config(),
        );
        assert_eq!(snapshot.profiles, vec!["Default", "Streaming"]);
        assert_eq!(snapshot.current_profile.as_deref(), Some("Streaming"));
        assert_eq!(snapshot.scene_collections, vec!["Podcast", "Gaming"]);
        assert_eq!(snapshot.current_scene_collection.as_deref(), Some("Gaming"));
    }

    /// A full refresh is the authority on scenes and inputs, but the stats
    /// poller owns the live metrics on its own schedule. Before the store did
    /// this merge itself, every caller had to hand-copy those four fields, and
    /// forgetting one flickered the live bar back to "waiting".
    #[tokio::test]
    async fn full_refresh_keeps_poller_owned_metrics() {
        let store = make_store();
        store
            .update_stats(PolledMetrics::new(
                ObsStats::default(),
                Some(4500.0),
                Some(12_000),
                Some(3_000),
            ))
            .await;

        let ticket = store.begin_refresh();
        let superseded = store
            .apply_full_refresh(
                &RefreshedObsState {
                    scenes: Listing::new(vec!["Main".to_string()], "Main"),
                    ..RefreshedObsState::default()
                },
                &no_config(),
                &ticket,
            )
            .await;
        assert!(!superseded, "no events landed during this refresh");

        let current = store.snapshot().await;
        assert_eq!(current.current_scene.as_deref(), Some("Main"));
        assert_eq!(current.stream_bitrate_kbps, Some(4500.0));
        assert_eq!(current.stream_duration_ms, Some(12_000));
        assert_eq!(current.record_duration_ms, Some(3_000));
        assert!(current.stats.is_some());
    }

    /// An event that lands while a refresh is in flight is reported, so the
    /// refresher can fetch again instead of leaving the older value in place.
    ///
    /// The write lock makes the swap atomic; it does not make the fetch
    /// current.
    #[tokio::test]
    async fn a_refresh_overtaken_by_an_event_reports_that_it_is_stale() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                scenes: vec![SceneState {
                    name: "Main".to_string(),
                    active: true,
                    ..Default::default()
                }],
                current_scene: Some("Main".to_string()),
                ..ObsSnapshot::default()
            })
            .await;

        // The fetch starts here, and describes OBS as it was at this moment.
        let ticket = store.begin_refresh();

        // ...and while its round-trips are in flight, the scene changes.
        store
            .apply_event(ObsEvent::CurrentProgramSceneChanged {
                scene_name: "Second".to_string(),
            })
            .await;

        let superseded = store
            .apply_full_refresh(
                &RefreshedObsState {
                    scenes: Listing::new(vec!["Main".to_string(), "Second".to_string()], "Main"),
                    ..RefreshedObsState::default()
                },
                &no_config(),
                &ticket,
            )
            .await;

        // The stale fetch did overwrite the event — that part is unavoidable,
        // its data predates it — but it says so rather than leaving the wrong
        // scene showing until the next event of that kind.
        assert_eq!(
            store.snapshot().await.current_scene.as_deref(),
            Some("Main")
        );
        assert!(
            superseded,
            "a refresh overtaken by an event must ask to be run again"
        );
    }

    /// A refresh can be slower than the connection it is reading from. All its
    /// obs-websocket round-trips can be finished while the socket is closing,
    /// so `mark_disconnected` runs first and the refresh publishes afterwards —
    /// and the snapshot a refresh builds always says `connected: true` and
    /// carries no `last_error`, because it describes an OBS that was answering.
    ///
    /// The overwrite itself is unavoidable; being quiet about it is not. Until
    /// `mark_disconnected` counted as a write, the refresh reported "nothing
    /// overtook me", nobody fetched again, and the daemon sat there telling
    /// every client OBS was connected when it was not.
    #[tokio::test]
    async fn a_refresh_that_lands_after_a_disconnect_reports_that_it_is_stale() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                connected: true,
                ..ObsSnapshot::default()
            })
            .await;

        // The fetch starts here, against a connection that is still up.
        let ticket = store.begin_refresh();

        // ...and the socket closes while its round-trips are in flight.
        store
            .mark_disconnected(Some("OBS disconnected".to_string()))
            .await;

        let superseded = store
            .apply_full_refresh(&RefreshedObsState::default(), &no_config(), &ticket)
            .await;

        assert!(
            superseded,
            "a refresh that overwrote a disconnect must ask to be run again"
        );
        // Showing what it overwrote, so the reason for the re-fetch is on the
        // record: the daemon is now claiming a connection that is gone.
        let current = store.snapshot().await;
        assert!(current.connected);
        assert_eq!(current.last_error, None);
    }

    /// Config reload is the other write a slow refresh can undo: the aliases it
    /// attaches are not in the snapshot the refresh built, so the refresh has
    /// to be told to run again and pick them up.
    #[tokio::test]
    async fn a_refresh_that_lands_after_a_config_merge_reports_that_it_is_stale() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                scenes: vec![SceneState {
                    name: "Main".to_string(),
                    ..Default::default()
                }],
                ..ObsSnapshot::default()
            })
            .await;

        let ticket = store.begin_refresh();
        store
            .merge_config(&projection(
                vec![SceneConfig {
                    name: "Main".to_string(),
                    alias: Some("m".to_string()),
                    ..Default::default()
                }],
                vec![],
            ))
            .await;

        let superseded = store
            .apply_full_refresh(
                &RefreshedObsState {
                    scenes: Listing::new(vec!["Main".to_string()], "Main"),
                    ..RefreshedObsState::default()
                },
                &no_config(),
                &ticket,
            )
            .await;

        assert!(superseded);
    }

    /// Events that change nothing do not force a re-refresh: OBS re-announces
    /// state the daemon already holds, and treating that as a reason to fetch
    /// again would put the refresher in a loop.
    #[tokio::test]
    async fn a_no_op_event_does_not_make_a_refresh_look_stale() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                streaming: true,
                ..ObsSnapshot::default()
            })
            .await;

        let ticket = store.begin_refresh();
        store
            .apply_event(ObsEvent::StreamStateChanged { active: true })
            .await;

        let superseded = store
            .apply_full_refresh(&RefreshedObsState::default(), &no_config(), &ticket)
            .await;
        assert!(!superseded);
    }

    /// The connect-path fetch and the worker's fetch do not share a queue.
    /// The one that started later has the newer list. When the earlier one
    /// lands second it must not replace that list, and it must say so.
    #[tokio::test]
    async fn an_older_refresh_does_not_overwrite_a_newer_one() {
        let store = make_store();
        let older = store.begin_refresh();
        let newer = store.begin_refresh();

        let newer_superseded = store
            .apply_full_refresh(
                &RefreshedObsState {
                    scenes: Listing::new(vec!["Main".to_string(), "Overlap".to_string()], "Main"),
                    ..RefreshedObsState::default()
                },
                &no_config(),
                &newer,
            )
            .await;
        assert!(!newer_superseded, "the later fetch is the current one");

        let older_superseded = store
            .apply_full_refresh(
                &RefreshedObsState {
                    scenes: Listing::new(vec!["Stale".to_string(), "Main".to_string()], "Stale"),
                    ..RefreshedObsState::default()
                },
                &no_config(),
                &older,
            )
            .await;
        assert!(
            older_superseded,
            "the earlier fetch landed second and must be fetched again"
        );
        let names: Vec<_> = store
            .snapshot()
            .await
            .scenes
            .iter()
            .map(|scene| scene.name.clone())
            .collect();
        assert_eq!(names, vec!["Main".to_string(), "Overlap".to_string()]);
    }

    /// Config reload attaches aliases/shortcuts to the cached snapshot, and
    /// subscribed clients have to be told — otherwise the TUI keeps rendering
    /// the old names until something unrelated happens to broadcast.
    #[tokio::test]
    async fn merge_config_broadcasts_updated_metadata() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                scenes: vec![SceneState {
                    name: "Main".to_string(),
                    ..Default::default()
                }],
                ..ObsSnapshot::default()
            })
            .await;

        let mut rx = store.hub.subscribe(Topic::State);
        store
            .merge_config(&projection(
                vec![SceneConfig {
                    name: "Main".to_string(),
                    alias: Some("m".to_string()),
                    ..Default::default()
                }],
                vec![],
            ))
            .await;

        let msg = tokio::time::timeout(std::time::Duration::from_millis(200), rx.recv())
            .await
            .expect("timeout")
            .expect("recv error")
            .decode()
            .expect("state frame");
        match msg {
            ServerMessage::Event { topic, data } => {
                assert_eq!(topic, Topic::State);
                assert_eq!(data["scenes"][0]["alias"], "m");
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    /// A scene or input the reloaded config no longer mentions loses the
    /// metadata that config gave it — the same rule `build_snapshot` applies
    /// on the full-refresh path.
    ///
    /// This is what makes `reload-config` able to *remove* an alias. The alias
    /// tables the executor searches are built from this snapshot, so metadata
    /// left behind here keeps a deleted alias resolving.
    #[tokio::test]
    async fn merge_config_clears_metadata_for_entries_the_config_dropped() {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                scenes: vec![SceneState {
                    name: "Main".to_string(),
                    alias: Some("cam".to_string()),
                    shortcut: Some("m".to_string()),
                    group: Some("live".to_string()),
                    hidden: true,
                    ..Default::default()
                }],
                audio_inputs: vec![AudioState {
                    name: "Mic".to_string(),
                    alias: Some("mic".to_string()),
                    shortcut: Some("M".to_string()),
                    ..Default::default()
                }],
                ..ObsSnapshot::default()
            })
            .await;

        // A reloaded config that no longer mentions either of them.
        store.merge_config(&no_config()).await;

        let snap = store.snapshot().await;
        assert_eq!(snap.scenes[0].alias, None);
        assert_eq!(snap.scenes[0].shortcut, None);
        assert_eq!(snap.scenes[0].group, None);
        assert!(!snap.scenes[0].hidden);
        assert_eq!(snap.audio_inputs[0].alias, None);
        assert_eq!(snap.audio_inputs[0].shortcut, None);
        // The name and OBS-owned state survive; only config metadata is cleared.
        assert_eq!(snap.scenes[0].name, "Main");
        assert_eq!(snap.audio_inputs[0].name, "Mic");
    }

    /// A config with two scenes, one of which `scenes:` marks hidden, and a
    /// scene profile that hides the *other* one. Both directions of the
    /// replacement rule are visible in one fixture.
    fn config_with_a_scene_profile(active: Option<&str>) -> Config {
        Config {
            scenes: vec![
                SceneConfig {
                    name: "Main".to_string(),
                    hidden: false,
                    ..Default::default()
                },
                SceneConfig {
                    name: "Utility BG".to_string(),
                    hidden: true,
                    ..Default::default()
                },
            ],
            scene_profiles: vec![SceneProfileConfig {
                name: "streaming".to_string(),
                hidden: vec!["Main".to_string()],
            }],
            active_scene_profile: active.map(str::to_string),
            ..Config::default()
        }
    }

    async fn store_with_both_scenes() -> StateStore {
        let store = make_store();
        store
            .seed(ObsSnapshot {
                scenes: vec![
                    SceneState {
                        name: "Main".to_string(),
                        ..Default::default()
                    },
                    SceneState {
                        name: "Utility BG".to_string(),
                        ..Default::default()
                    },
                ],
                ..ObsSnapshot::default()
            })
            .await;
        store
    }

    /// An active scene profile replaces the per-scene flags rather than adding
    /// to them, so it can hide and reveal in the same merge. Asserting only the
    /// hiding direction would pass just as well for a union, which is a
    /// different feature: under a union there would be no way to show a scene
    /// that `scenes:` marks hidden, and no way to say "show everything".
    #[tokio::test]
    async fn an_active_scene_profile_hides_exactly_its_own_scenes() {
        let store = store_with_both_scenes().await;

        store
            .merge_config(&ConfigProjection::from_config(
                &config_with_a_scene_profile(Some("streaming")),
            ))
            .await;

        let snap = store.snapshot().await;
        // Listed by the profile, and not marked hidden in `scenes:`.
        assert!(snap.scenes[0].hidden, "Main is hidden by the profile");
        // Marked hidden in `scenes:`, and absent from the profile.
        assert!(
            !snap.scenes[1].hidden,
            "Utility BG is revealed by the profile that omits it"
        );
        assert_eq!(snap.active_scene_profile.as_deref(), Some("streaming"));
        assert_eq!(snap.scene_profiles.len(), 1);
        assert_eq!(snap.scene_profiles[0].hidden, vec!["Main"]);
    }

    /// With no profile active the per-scene flags are back in charge — the
    /// behaviour that existed before scene profiles did.
    #[tokio::test]
    async fn without_an_active_scene_profile_the_per_scene_flags_decide() {
        let store = store_with_both_scenes().await;

        store
            .merge_config(&ConfigProjection::from_config(
                &config_with_a_scene_profile(None),
            ))
            .await;

        let snap = store.snapshot().await;
        assert!(!snap.scenes[0].hidden);
        assert!(snap.scenes[1].hidden);
        assert_eq!(snap.active_scene_profile, None);
        // The profile is still offered to clients; it is simply not switched on.
        assert_eq!(snap.scene_profiles.len(), 1);
    }

    /// A config naming a profile that is not defined — a stale name, or one
    /// deleted since it was selected — publishes no active profile at all.
    /// Advertising the name would have a client render an "active" marker
    /// beside a profile missing from the list it was sent.
    #[tokio::test]
    async fn an_unknown_active_scene_profile_is_not_advertised() {
        let store = store_with_both_scenes().await;

        store
            .merge_config(&ConfigProjection::from_config(
                &config_with_a_scene_profile(Some("deleted")),
            ))
            .await;

        let snap = store.snapshot().await;
        assert_eq!(snap.active_scene_profile, None);
        // ...and the baseline decides, exactly as if nothing were selected.
        assert!(!snap.scenes[0].hidden);
        assert!(snap.scenes[1].hidden);
    }

    /// The name a client is shown is the one the profile is stored under, not
    /// the spelling `active_scene_profile:` happened to use. A client matching
    /// the active name against the list byte-for-byte has to be able to find it.
    #[tokio::test]
    async fn the_active_scene_profile_is_published_in_its_configured_spelling() {
        let store = store_with_both_scenes().await;

        store
            .merge_config(&ConfigProjection::from_config(
                &config_with_a_scene_profile(Some("  STREAMING  ")),
            ))
            .await;

        let snap = store.snapshot().await;
        assert_eq!(snap.active_scene_profile.as_deref(), Some("streaming"));
        assert!(snap.scenes[0].hidden);
    }

    /// The full-refresh path resolves visibility from the same projection the
    /// reload path uses, so a scene profile survives a reconnect instead of
    /// being forgotten until the next `reload-config`.
    #[test]
    fn build_snapshot_applies_the_active_scene_profile() {
        let snapshot = build_snapshot(
            &RefreshedObsState {
                scenes: Listing::new(
                    vec!["Main".to_string(), "Utility BG".to_string()],
                    "Utility BG",
                ),
                ..RefreshedObsState::default()
            },
            &ConfigProjection::from_config(&config_with_a_scene_profile(Some("streaming"))),
        );

        assert!(snapshot.scenes[0].hidden);
        assert!(!snapshot.scenes[1].hidden);
        assert_eq!(snapshot.active_scene_profile.as_deref(), Some("streaming"));
    }

    /// The supervisor answers list-changed events with a full refresh, which
    /// broadcasts on its own. Broadcasting here too would push an unchanged
    /// snapshot — the false positive `CLAUDE.md` warns about.
    #[tokio::test]
    async fn list_changed_events_do_not_broadcast_unchanged_state() {
        let store = make_store();
        let mut rx = store.hub.subscribe(Topic::State);

        for event in [
            ObsEvent::SceneListChanged,
            ObsEvent::ProfileListChanged,
            ObsEvent::SceneCollectionListChanged,
        ] {
            store.apply_event(event).await;
        }

        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(50), rx.recv())
                .await
                .is_err(),
            "list-changed events should not broadcast on their own"
        );
    }

    #[tokio::test]
    async fn apply_event_scene_collection_change() {
        let store = make_store();
        let snap = ObsSnapshot {
            current_scene_collection: Some("Podcast".to_string()),
            ..ObsSnapshot::default()
        };
        store.seed(snap).await;

        store
            .apply_event(ObsEvent::CurrentSceneCollectionChanged {
                scene_collection_name: "Gaming".to_string(),
            })
            .await;

        let current = store.snapshot().await;
        assert_eq!(current.current_scene_collection.as_deref(), Some("Gaming"));
    }

    #[tokio::test]
    async fn update_stats_sets_metrics_and_broadcasts() {
        let store = make_store();
        let mut rx = store.hub.subscribe(Topic::State);

        let stats = ObsStats {
            cpu_usage_percent: 42.0,
            active_fps: 60.0,
            ..ObsStats::default()
        };
        store
            .update_stats(PolledMetrics::new(
                stats,
                Some(4500.0),
                Some(12_000),
                Some(3_000),
            ))
            .await;

        let current = store.snapshot().await;
        assert_eq!(current.stats, Some(stats));
        assert_eq!(current.stream_bitrate_kbps, Some(4500.0));
        assert_eq!(current.stream_duration_ms, Some(12_000));
        assert_eq!(current.record_duration_ms, Some(3_000));

        let msg = tokio::time::timeout(std::time::Duration::from_millis(200), rx.recv())
            .await
            .expect("timeout")
            .expect("recv error")
            .decode()
            .expect("state frame");
        match msg {
            ServerMessage::Event { topic, data } => {
                assert_eq!(topic, Topic::State);
                assert_eq!(data["stream_bitrate_kbps"], 4500.0);
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }
}
