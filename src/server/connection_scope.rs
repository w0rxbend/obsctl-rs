//! The tasks that belong to one OBS connection, owned together.

use std::future::Future;

use tokio::task::JoinSet;

/// The background tasks of one OBS connection: event pump, refresh worker,
/// stats poller.
///
/// Dropping the scope aborts every task in it — that is what `JoinSet` does on
/// drop, so there is no `Drop` impl here. Aborting drops the tasks'
/// `ObsClient` clones and channel ends, which lets the client task see its
/// request channel close and shut the WebSocket. Without it the tasks kept
/// each other alive through those clones, and every reconnect left the old
/// connection open with a second set of tasks behind it.
#[derive(Default)]
pub(crate) struct ConnectionScope {
    tasks: JoinSet<()>,
}

impl ConnectionScope {
    pub(crate) fn spawn(&mut self, task: impl Future<Output = ()> + Send + 'static) {
        self.tasks.spawn(task);
    }
}
