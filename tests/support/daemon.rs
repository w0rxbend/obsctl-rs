//! A daemon for integration tests, built by the production composition root
//! (`server::wiring`) so tests talk to the same object graph users run.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tempfile::TempDir;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use obsctl_rs::{
    config::{loader, model::Config},
    ipc::{session::BroadcastHub, unix_client::IpcClient, unix_server::IpcServer},
    obs::{client::ObsClient, state::ObsSnapshot},
    server::{
        command_lanes::ExecutorLanes,
        state_store::StateStore,
        wiring::{DaemonInputs, DaemonServices},
    },
};

/// Builder for a daemon bound to a socket inside a test's temp dir.
///
/// Defaults: `Config::default()` without a password variable, no config file,
/// no OBS client, no supervisor.
pub struct TestDaemon {
    socket_path: PathBuf,
    config: Config,
    config_path: Option<PathBuf>,
    obs: Option<(ObsClient, ObsSnapshot)>,
    supervisor: bool,
}

impl TestDaemon {
    pub fn new(dir: &TempDir) -> Self {
        let mut config = Config::default();
        config.connection.password_env = String::new();
        Self {
            socket_path: dir.path().join("daemon.sock"),
            config,
            config_path: None,
            obs: None,
            supervisor: false,
        }
    }

    pub fn config(mut self, config: Config) -> Self {
        self.config = config;
        self
    }

    /// The file the config-rewriting commands work on.
    pub fn config_path(mut self, path: &Path) -> Self {
        self.config_path = Some(path.to_path_buf());
        self
    }

    /// Start from the config in `path`, as `daemon::run` does, and rewrite
    /// that same file.
    pub fn config_file(self, path: &Path) -> Self {
        let config = loader::load(path).expect("the test config file loads");
        self.config(config).config_path(path)
    }

    /// Start already connected: install `client` and replace the snapshot
    /// with `snapshot`, as if a refresh had just reported it.
    pub fn obs_client(mut self, client: ObsClient, snapshot: ObsSnapshot) -> Self {
        self.obs = Some((client, snapshot));
        self
    }

    /// Run the real OBS supervisor, so the snapshot comes from an actual
    /// connect-and-refresh against the configured (fake) OBS.
    pub fn with_supervisor(mut self) -> Self {
        self.supervisor = true;
        self
    }

    /// Build, bind and spawn the daemon. It accepts connections on return:
    /// the listener is bound before this resolves, so no readiness wait is
    /// needed.
    pub async fn start(self) -> TestDaemonHandle {
        let services = DaemonServices::build(DaemonInputs {
            config: self.config,
            config_path: self.config_path,
            socket_path: self.socket_path.clone(),
        })
        .await;
        if let Some((client, snapshot)) = self.obs {
            services.state.seed_for_tests(snapshot).await;
            *services.obs_handle.lock().await = Some(client);
        }

        let server = IpcServer::bind_with_registry(
            &self.socket_path,
            Arc::clone(&services.hub),
            services.registry.clone(),
        )
        .expect("the test daemon binds its socket");
        tokio::spawn(server.run(Arc::clone(&services.lanes), services.shutdown_rx.clone()));

        // Without a supervisor the reconnect channel's receiver is dropped here,
        // as in a daemon whose supervisor has gone.
        let supervisor = self
            .supervisor
            .then(|| tokio::spawn(services.supervisor.run()));

        TestDaemonHandle {
            socket_path: self.socket_path,
            state: services.state,
            hub: services.hub,
            shutdown: services.shutdown_tx,
            supervisor,
            _lanes: services.lanes,
        }
    }
}

/// A running test daemon. Dropping it does not stop the daemon; send `true`
/// on `shutdown` for that.
pub struct TestDaemonHandle {
    pub socket_path: PathBuf,
    pub state: StateStore,
    pub hub: Arc<BroadcastHub>,
    pub shutdown: watch::Sender<bool>,
    /// The supervisor task, when started `with_supervisor`.
    pub supervisor: Option<JoinHandle<()>>,
    /// Keeps the executor, and with it the reconnect sender, alive for as long
    /// as the test holds the handle: the supervisor must stop because of the
    /// shutdown signal, not because its reconnect channel closed.
    _lanes: Arc<ExecutorLanes>,
}

impl TestDaemonHandle {
    pub async fn client(&self) -> IpcClient {
        IpcClient::connect(&self.socket_path)
            .await
            .expect("the test daemon accepts connections")
    }
}
