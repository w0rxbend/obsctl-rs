//! The daemon's one OBS connection as the command executor and the
//! supervisor share it: the client slot and the "reconnecting" flag.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::Mutex;

use crate::domain::{errors::ObsctlError, result::Result};
use crate::obs::client::ObsClient;

/// The OBS client the supervisor installs while connected, and whether it is
/// currently trying to (re)connect.
///
/// The supervisor is the only writer; the executor reads. The flag is
/// `Relaxed`: it is a status for `server-status` to report, not a lock, and
/// nothing is ordered against it. Clones share the same slot and flag.
#[derive(Clone, Default)]
pub struct ObsLink {
    client: Arc<Mutex<Option<ObsClient>>>,
    reconnecting: Arc<AtomicBool>,
}

impl ObsLink {
    /// The connected client, or `ObsUnavailable` while there is none.
    pub async fn require(&self) -> Result<ObsClient> {
        self.client
            .lock()
            .await
            .clone()
            .ok_or(ObsctlError::ObsUnavailable)
    }

    /// Hand a freshly connected client to everyone who sends OBS requests.
    pub async fn install(&self, client: ObsClient) {
        *self.client.lock().await = Some(client);
    }

    /// Take the client away once its connection has ended.
    pub async fn clear(&self) {
        *self.client.lock().await = None;
    }

    pub fn set_reconnecting(&self, reconnecting: bool) {
        self.reconnecting.store(reconnecting, Ordering::Relaxed);
    }

    pub fn is_reconnecting(&self) -> bool {
        self.reconnecting.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn without_a_client_requests_report_obs_unavailable() {
        let link = ObsLink::default();
        assert!(matches!(
            link.require().await,
            Err(ObsctlError::ObsUnavailable)
        ));
    }

    #[test]
    fn clones_share_the_reconnecting_flag() {
        let link = ObsLink::default();
        let other = link.clone();
        link.set_reconnecting(true);
        assert!(other.is_reconnecting());
        link.set_reconnecting(false);
        assert!(!other.is_reconnecting());
    }
}
