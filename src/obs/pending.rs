//! Requests waiting for their response.

use std::collections::HashMap;

use serde_json::Value;
use tokio::sync::oneshot;

use crate::domain::errors::ObsctlError;
use crate::domain::result::Result;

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
