use std::sync::Arc;

use tokio::sync::{Mutex, mpsc};
use tracing::{debug, warn};

use crate::config::model::Config;
use crate::error::Result;
use crate::ipc::broadcast::BroadcastHub;
use crate::obs::client::ObsClient;
use crate::obs::queries::{self, ListingKind, Output};
use crate::server::log_relay::{ServerLog, targets};
use crate::server::state::{
    ConfigProjection, Listing, ObsVersions, OutputFlags, RawInputState, RefreshedObsState,
    StateStore,
};
use crate::server::supervisor::connection_scope::ConnectionScope;

/// How many times the connect-path snapshot fetch will retry when events keep
/// landing mid-fetch before settling for the result it has.
const MAX_REFRESH_RETRIES: usize = 3;

/// One connection's ability to fetch OBS's whole state and publish it.
///
/// The connect path and the event-driven refresh worker do exactly the same
/// thing, so they hold one of these rather than each passing the same four
/// values around as four parameters.
pub(crate) struct SnapshotRefresher {
    config: Arc<Mutex<Config>>,
    state: StateStore,
    client: ObsClient,
    versions: ObsVersions,
}

impl SnapshotRefresher {
    /// Bundle one connection's fetch-and-publish dependencies.
    pub(crate) fn new(
        config: Arc<Mutex<Config>>,
        state: StateStore,
        client: ObsClient,
        versions: ObsVersions,
    ) -> Self {
        Self {
            config,
            state,
            client,
            versions,
        }
    }

    /// Fetch a full snapshot and publish it, reporting whether events landed
    /// while it was in flight — which means what was just published is already
    /// known to be behind and the caller should go round again.
    #[tracing::instrument(name = "obs.refresh", skip_all, level = "debug")]
    async fn refresh_once(&self) -> Result<bool> {
        // Read before the first round-trip: everything below describes OBS as it
        // was at some point after this, and any event that lands in between is
        // information this fetch does not have.
        let generation_before = self.state.generation();

        // These reads do not depend on each other. Scenes and inputs still
        // fail the refresh, and a scene-list error wins when both fail: that
        // is the order the awaits used to run in.
        let (scenes, inputs, profiles, collections, streaming, recording) = tokio::join!(
            fetch_scene_listing(&self.client),
            fetch_input_states(&self.client),
            fetch_listing(&self.client, ListingKind::Profiles),
            fetch_listing(&self.client, ListingKind::SceneCollections),
            queries::output_active_or_false(&self.client, Output::Stream),
            queries::output_active_or_false(&self.client, Output::Record),
        );
        let scenes = scenes?;
        let inputs = inputs?;

        let refreshed = RefreshedObsState {
            versions: self.versions.clone(),
            scenes,
            inputs,
            profiles,
            collections,
            outputs: OutputFlags {
                streaming,
                recording,
            },
        };

        let projection = {
            let cfg = self.config.lock().await;
            ConfigProjection::from_config(&cfg)
        };

        // The write lock keeps the swap atomic and preserves the metrics the stats
        // poller owns. It cannot keep this fetch current: an event applied while
        // the round-trips above were running is not in `refreshed` and has just
        // been overwritten. `apply_full_refresh` reports that so the caller can
        // fetch again rather than leave the wrong value in place.
        Ok(self
            .state
            .apply_full_refresh(&refreshed, &projection, generation_before)
            .await)
    }

    /// Fetch and publish a full snapshot, retrying while events keep landing
    /// mid-fetch.
    ///
    /// Bounded rather than a `while` loop: this runs on the connect path, and
    /// a busy OBS must not be able to keep it fetching instead of getting on
    /// with serving clients. Giving up leaves the same staleness the old code
    /// always had, so the bound costs nothing that was not already the case.
    pub(crate) async fn refresh_until_current(&self, log: &ServerLog) -> Result<()> {
        for _ in 0..MAX_REFRESH_RETRIES {
            if !self.refresh_once().await? {
                return Ok(());
            }
            debug!("OBS events landed during the snapshot fetch; refreshing again");
        }

        // Falling out of the loop is "we published a snapshot we already know
        // is behind, and stopped trying". That is a real, if rare, degraded
        // state — an operator looking at a stale scene list has no other way to
        // find out it is stale — so it is said out loud rather than returned as
        // an indistinguishable `Ok(())`.
        log.warn(format!(
            "OBS snapshot fetch gave up after {MAX_REFRESH_RETRIES} attempts; \
             published snapshot may be out of date"
        ));
        Ok(())
    }
}

/// Run one refresh per nudge on the returned channel, for as long as the
/// connection lives.
///
/// The channel has capacity 1 and senders use `try_send`: while a refresh is
/// running, a burst of list-changed events coalesces into exactly one follow-up
/// rather than queueing a refresh per event. The worker exits when the event
/// pump drops its sender, so it dies with the connection it belongs to.
///
/// The worker keeps a `Weak` handle on that same sender so a fetch that was
/// overtaken by events can queue a follow-up for itself. `Weak` rather than a
/// clone: an ordinary sender held here would keep the channel open forever and
/// the worker would never see the event pump let go.
pub(crate) fn spawn_refresh_worker(
    scope: &mut ConnectionScope,
    refresher: SnapshotRefresher,
    hub: Arc<BroadcastHub>,
) -> mpsc::Sender<()> {
    let (refresh_tx, mut refresh_rx) = tokio::sync::mpsc::channel::<()>(1);
    let refresh_self_tx = refresh_tx.downgrade();
    let log = ServerLog::new(hub, targets::SUPERVISOR);

    scope.spawn(async move {
        while refresh_rx.recv().await.is_some() {
            match refresher.refresh_once().await {
                // Events arrived while this fetch was in flight, so it
                // published values that are already out of date. Queue one
                // more pass; the capacity-1 channel coalesces repeats.
                Ok(true) => {
                    debug!("OBS events landed during a refresh; queueing another");
                    if let Some(tx) = refresh_self_tx.upgrade() {
                        let _ = tx.try_send(());
                    }
                }
                Ok(false) => {}
                Err(e) => log.warn(format!(
                    "OBS snapshot refresh after list change failed: {e}"
                )),
            }
        }
    });

    refresh_tx
}

/// Every scene OBS knows, plus the one currently on program.
///
/// Unlike the profile and scene-collection listings below, a failure here
/// fails the whole refresh: a snapshot without a scene list is not worth
/// publishing.
async fn fetch_scene_listing(client: &ObsClient) -> Result<Listing> {
    let scenes = queries::scene_names(client).await?;
    let current_scene = queries::current_program_scene(client).await?;

    if !scenes.contains(&current_scene) {
        warn!("Current program scene '{current_scene}' is not present in GetSceneList response");
    }

    Ok(Listing::new(scenes, current_scene))
}

/// The mute and volume of every audio input.
async fn fetch_input_states(client: &ObsClient) -> Result<Vec<RawInputState>> {
    let input_names = queries::input_names(client).await?;

    // Each input needs two more round-trips. Issued serially this is the
    // dominant cost of a refresh — with ten inputs it was twenty sequential
    // waits — and every millisecond of it is time in which the snapshot being
    // assembled goes further out of date. `join_all` overlaps them instead.
    futures_util::future::join_all(
        input_names
            .iter()
            .map(|name| fetch_input_state(client, name)),
    )
    .await
    .into_iter()
    .collect()
}

/// Read one "list plus current selection" from OBS.
///
/// A failed or malformed reply yields an empty listing rather than an error:
/// profiles and scene collections are secondary information, and losing them
/// should not cost the user the scene and audio state in the same snapshot.
async fn fetch_listing(client: &ObsClient, kind: ListingKind) -> Listing {
    match queries::named_listing(client, kind).await {
        Ok((names, current)) => Listing::new(names, current),
        Err(_) => {
            warn!("Missing {} response", kind.request_name());
            Listing::new(Vec::new(), String::new())
        }
    }
}

/// Read one input's mute and volume.
///
/// A malformed or failed reply for a single field leaves that field `None`
/// rather than failing the whole refresh: one unreadable input should not cost
/// the user their scene list. Only a request that cannot be built at all — an
/// input name that fails validation — is an error.
async fn fetch_input_state(client: &ObsClient, name: &str) -> Result<RawInputState> {
    let (muted, volume_mul) = queries::input_state(client, name).await?;
    Ok(RawInputState {
        name: name.to_string(),
        muted,
        volume_mul,
    })
}
