//! The daemon's one OBS connection as the command executor and the
//! supervisor share it: the client slot and the "reconnecting" flag.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use tokio::sync::Mutex;

use crate::domain::{errors::ObsctlError, result::Result};
use crate::obs::client::ObsClient;

/// Where the supervisor is in its connect loop.
///
/// Named transitions in place of a `reconnecting` bool written at five
/// places. `server-status` still reports only `reconnecting`, which is true
/// while an attempt is in flight and through the backoff that follows a failed
/// one, exactly as the bool was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum SupervisorPhase {
    /// Not started yet.
    #[default]
    Idle = 0,
    /// An attempt is in flight, or the last one failed and the next is due.
    Connecting = 1,
    /// A connection is up.
    Connected = 2,
    /// Supervision is over: shutdown, or the reconnect policy gave up.
    Stopped = 3,
}

impl SupervisorPhase {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Connecting,
            2 => Self::Connected,
            3 => Self::Stopped,
            _ => Self::Idle,
        }
    }
}

/// The OBS client the supervisor installs while connected, and the phase of
/// its connect loop.
///
/// The supervisor is the only writer; the executor reads. The phase is
/// `Relaxed`: it is a status for `server-status` to report, not a lock, and
/// nothing is ordered against it. Clones share the same slot and phase.
#[derive(Clone, Default)]
pub struct ObsLink {
    client: Arc<Mutex<Option<ObsClient>>>,
    phase: Arc<AtomicU8>,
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

    pub fn set_phase(&self, phase: SupervisorPhase) {
        self.phase.store(phase as u8, Ordering::Relaxed);
    }

    pub fn phase(&self) -> SupervisorPhase {
        SupervisorPhase::from_u8(self.phase.load(Ordering::Relaxed))
    }

    /// What `server-status` reports as `reconnecting`.
    pub fn is_reconnecting(&self) -> bool {
        self.phase() == SupervisorPhase::Connecting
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
    fn only_an_attempt_in_flight_reads_as_reconnecting() {
        let link = ObsLink::default();
        let other = link.clone();
        for (phase, reconnecting) in [
            (SupervisorPhase::Idle, false),
            (SupervisorPhase::Connecting, true),
            (SupervisorPhase::Connected, false),
            (SupervisorPhase::Stopped, false),
        ] {
            link.set_phase(phase);
            assert_eq!(other.phase(), phase, "clones share the phase");
            assert_eq!(other.is_reconnecting(), reconnecting, "{phase:?}");
        }
    }
}
