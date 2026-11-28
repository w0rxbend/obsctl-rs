//! Connecting test code to a fake OBS.

use std::net::SocketAddr;

use tokio::sync::{mpsc, oneshot};

use obsctl_rs::{
    config::model::Config,
    obs::{client::ObsClient, connection::connect},
    server::supervisor::connection_params::connection_params,
};

/// A config whose connection points at the fake OBS on `addr`, with no
/// password variable.
pub fn config_for(addr: SocketAddr) -> Config {
    let mut config = Config::default();
    config.connection.host = addr.ip().to_string();
    config.connection.port = addr.port();
    config.connection.password_env = String::new();
    config
}

/// An identified OBS client that nothing reads events from.
pub struct ConnectedObs {
    pub client: ObsClient,
    /// Resolves when the client's WebSocket task exits.
    pub disconnected: oneshot::Receiver<()>,
}

/// Connect and identify with `config.connection`.
///
/// The event receiver is dropped on purpose: the client ignores sends to a
/// closed channel, while a kept but unread receiver fills up and stalls the
/// client's read loop, replies included.
pub async fn connect_to(config: &Config) -> ConnectedObs {
    let params = connection_params(&config.connection).unwrap();
    let (event_tx, _) = mpsc::channel(8);
    let session = connect(&params, event_tx)
        .await
        .expect("the fake OBS accepts the connection");
    ConnectedObs {
        client: session.client,
        disconnected: session.disconnect,
    }
}
