//! Asking the supervisor to drop its OBS connection and dial again.

use tokio::sync::mpsc;

use crate::domain::{errors::ObsctlError, result::Result};

/// The sending side of reconnect requests.
///
/// Requests coalesce: the channel holds at most one, and a request made while
/// one is already waiting joins it. A queue of several used to replay every
/// queued request, one full reconnect each, long after the burst that caused
/// them — and once full it made the next `reconnect` command wait.
#[derive(Clone)]
pub struct ReconnectHandle {
    tx: mpsc::Sender<()>,
}

/// A connected pair: the handle for the executor, the receiver for the
/// supervisor.
pub fn reconnect_channel() -> (ReconnectHandle, mpsc::Receiver<()>) {
    let (tx, rx) = mpsc::channel(1);
    (ReconnectHandle { tx }, rx)
}

impl ReconnectHandle {
    /// Ask for a reconnect.
    ///
    /// `ObsUnavailable` when nothing is left to act on it: the supervisor has
    /// stopped (for example after its first failed connect with
    /// `reconnect.enabled: false`), and reporting success would have every
    /// later `obsctl reconnect` confirm a reconnect that never happens.
    pub fn request(&self) -> Result<()> {
        match self.tx.try_send(()) {
            Ok(()) | Err(mpsc::error::TrySendError::Full(())) => Ok(()),
            Err(mpsc::error::TrySendError::Closed(())) => Err(ObsctlError::ObsUnavailable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_of_requests_waits_as_one() {
        let (handle, mut rx) = reconnect_channel();
        for _ in 0..10 {
            handle.request().unwrap();
        }
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err(), "the burst must not replay");
    }

    #[test]
    fn a_request_with_no_supervisor_is_refused() {
        let (handle, rx) = reconnect_channel();
        drop(rx);
        assert!(matches!(handle.request(), Err(ObsctlError::ObsUnavailable)));
    }
}
