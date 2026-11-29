use std::future::Future;

use tokio::sync::watch;

/// Create a shutdown channel. The sender is used to trigger shutdown;
/// the receiver is cloned and passed to tasks that need to observe it.
pub fn channel() -> (watch::Sender<bool>, watch::Receiver<bool>) {
    watch::channel(false)
}

/// Install a SIGTERM/SIGINT handler that fires the given shutdown sender.
pub fn install_signal_handler(tx: watch::Sender<bool>) {
    tokio::spawn(async move {
        let sigterm = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            Ok(mut sigterm) => Some(async move { sigterm.recv().await }),
            Err(error) => {
                // The daemon reports everything else through `tracing`, which
                // reaches both the log file and the `logs` IPC topic. Printing
                // straight to stderr from this spawned task put the one warning
                // about a missing signal handler somewhere nobody watching the
                // daemon would see it.
                tracing::warn!(%error, "failed to listen for SIGTERM");
                None
            }
        };

        wait_for_shutdown_signal(tokio::signal::ctrl_c(), sigterm).await;
        let _ = tx.send(true);
    });
}

/// Resolve when Ctrl-C or SIGTERM arrives.
///
/// A source that cannot be listened to is logged once and then never fires.
/// Counting a failed Ctrl-C handler install as Ctrl-C would make the daemon
/// shut itself down at startup on a system where that install fails.
async fn wait_for_shutdown_signal(
    ctrl_c: impl Future<Output = std::io::Result<()>>,
    sigterm: Option<impl Future<Output = Option<()>>>,
) {
    let ctrl_c = async {
        if let Err(error) = ctrl_c.await {
            tracing::warn!(%error, "failed to listen for Ctrl-C");
            std::future::pending::<()>().await;
        }
    };
    let sigterm = async {
        // `None` from the stream means it can deliver nothing more.
        let delivered = match sigterm {
            Some(sigterm) => sigterm.await.is_some(),
            None => false,
        };
        if !delivered {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        () = ctrl_c => {}
        () = sigterm => {}
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn failed_listen() -> std::io::Result<()> {
        Err(std::io::Error::other("no signal handler"))
    }

    async fn resolves(wait: impl Future<Output = ()>) -> bool {
        tokio::time::timeout(Duration::from_secs(3600), wait)
            .await
            .is_ok()
    }

    #[tokio::test(start_paused = true)]
    async fn a_ctrl_c_that_cannot_be_listened_to_does_not_shut_down() {
        let sigterm = Some(std::future::pending::<Option<()>>());
        assert!(!resolves(wait_for_shutdown_signal(async { failed_listen() }, sigterm)).await);
    }

    #[tokio::test(start_paused = true)]
    async fn without_any_working_source_the_wait_never_ends() {
        let no_sigterm: Option<std::future::Ready<Option<()>>> = None;
        assert!(
            !resolves(wait_for_shutdown_signal(
                async { failed_listen() },
                no_sigterm
            ))
            .await
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ctrl_c_shuts_down() {
        let sigterm = Some(std::future::pending::<Option<()>>());
        assert!(resolves(wait_for_shutdown_signal(async { Ok(()) }, sigterm)).await);
    }

    #[tokio::test(start_paused = true)]
    async fn sigterm_shuts_down_even_when_ctrl_c_failed() {
        let sigterm = Some(async { Some(()) });
        assert!(resolves(wait_for_shutdown_signal(async { failed_listen() }, sigterm)).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_closed_sigterm_stream_does_not_shut_down() {
        let sigterm = Some(async { None });
        let ctrl_c = std::future::pending::<std::io::Result<()>>();
        assert!(!resolves(wait_for_shutdown_signal(ctrl_c, sigterm)).await);
    }
}
