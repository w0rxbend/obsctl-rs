//! The daemon's composition root: the one place its object graph is built.
//!
//! `daemon::run` and the integration-test harness both build the daemon here,
//! so the daemon a test talks to is wired exactly like the one users run.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use tokio::sync::{Mutex, mpsc, watch};

use crate::config::model::Config;
use crate::ipc::broadcast::BroadcastHub;
use crate::ipc::client_registry::ClientRegistry;
use crate::obs::{client::ObsClient, state::ObsSnapshot};
use crate::runtime::shutdown;
use crate::server::{
    command_executor::{CommandExecutor, CommandExecutorConfig},
    command_lanes::ExecutorLanes,
    obs_supervisor::{ObsSupervisor, ObsSupervisorConfig},
    state_store::{ConfigProjection, StateStore},
};

/// What the daemon is built from.
pub struct DaemonInputs {
    pub config: Config,
    /// The file the config-rewriting commands work on.
    pub config_path: Option<PathBuf>,
    pub socket_path: PathBuf,
    /// A snapshot that replaces the config-seeded one, as if a refresh had
    /// already run. The daemon passes `None`; integration tests use it to
    /// start from a known OBS state.
    pub seed: Option<ObsSnapshot>,
}

/// The daemon's long-lived services, built but not yet running.
///
/// Nothing is spawned or bound here: the caller binds the IPC socket with
/// `hub` and `registry`, runs it with `lanes` and `shutdown_rx`, and spawns
/// `supervisor`.
pub struct DaemonServices {
    pub hub: Arc<BroadcastHub>,
    pub state: StateStore,
    pub registry: ClientRegistry,
    /// The OBS client the supervisor installs once it connects.
    pub obs_handle: Arc<Mutex<Option<ObsClient>>>,
    pub shutdown_tx: watch::Sender<bool>,
    pub shutdown_rx: watch::Receiver<bool>,
    pub lanes: Arc<ExecutorLanes>,
    pub supervisor: ObsSupervisor,
}

impl DaemonServices {
    pub async fn build(inputs: DaemonInputs) -> Self {
        let DaemonInputs {
            config,
            config_path,
            socket_path,
            seed,
        } = inputs;

        let hub = Arc::new(BroadcastHub::new());
        let state = StateStore::new(Arc::clone(&hub));
        // Seed the snapshot from the config before anything can subscribe to it.
        // The scene profiles and the active one live only in the config file, so
        // nothing about them needs OBS — but until this ran, the only writers of
        // those snapshot fields were a config command and the refresh that follows
        // a successful OBS connect. A daemon started with OBS closed therefore
        // published an empty profile list, and the TUI's editor showed no profiles
        // to activate even though `obsctl scene-profiles`, which answers from the
        // config, listed them.
        state
            .merge_config(&ConfigProjection::from_config(&config))
            .await;
        if let Some(seed) = seed {
            state.seed(seed).await;
        }
        let obs_handle: Arc<Mutex<Option<ObsClient>>> = Arc::new(Mutex::new(None));
        let reconnecting = Arc::new(AtomicBool::new(false));
        let config_shared = Arc::new(Mutex::new(config));
        let registry = ClientRegistry::new();

        let (shutdown_tx, shutdown_rx) = shutdown::channel();
        let (reconnect_tx, reconnect_rx) = mpsc::channel::<()>(4);

        let executor = CommandExecutor::new(CommandExecutorConfig {
            state: state.clone(),
            obs: Arc::clone(&obs_handle),
            config: Arc::clone(&config_shared),
            config_path,
            socket_path,
            registry: registry.clone(),
            reconnecting: Arc::clone(&reconnecting),
            reconnect_tx,
            shutdown_tx: shutdown_tx.clone(),
            hub: Arc::clone(&hub),
        });

        let supervisor = ObsSupervisor::new(ObsSupervisorConfig {
            config: config_shared,
            state: state.clone(),
            obs_handle: Arc::clone(&obs_handle),
            reconnecting,
            reconnect_rx,
            shutdown: shutdown_rx.clone(),
            hub: Arc::clone(&hub),
        });

        // One executor, reached through one lane per connection: commands from a
        // single client keep the order that client sent them in, and a slow command
        // from one client no longer holds up every other client's.
        let lanes = Arc::new(ExecutorLanes::new(executor));

        Self {
            hub,
            state,
            registry,
            obs_handle,
            shutdown_tx,
            shutdown_rx,
            lanes,
            supervisor,
        }
    }
}
