//! Requests waiting for their response.

use std::collections::HashMap;

use serde_json::Value;
use tokio::sync::oneshot;

use crate::error::ObsctlError;
use crate::error::Result;

/// Fails every in-flight request with the same transport error text.
///
/// `reason` is taken as a `&str` because `ObsctlError` is not `Clone`, so a
/// fresh error value has to be built for each waiting sender anyway.
pub(super) fn fail_all_pending(
    pending: &mut HashMap<String, oneshot::Sender<Result<Value>>>,
    reason: &str,
) {
    for (_, s) in pending.drain() {
        let _ = s.send(Err(ObsctlError::ConnectionFailed(reason.to_string())));
    }
}

/// Drop replies whose caller already gave up.
///
/// A timeout drops the caller's oneshot receiver, which closes the sender.
/// That replaces a cancel channel. A late response for a removed id is ignored.
pub(super) fn prune_closed(pending: &mut HashMap<String, oneshot::Sender<Result<Value>>>) {
    pending.retain(|_, reply| !reply.is_closed());
}
