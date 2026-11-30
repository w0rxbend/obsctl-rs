use std::sync::Arc;

use tracing::{info, warn};

/// The wire log targets the daemon's lines carry in [`LogEvent::target`].
/// Clients filter on these strings, so they are part of the contract: each
/// keeps the module name it was published under before the code moved, and
/// the pin test below fails if one changes.
pub mod targets {
    pub const DAEMON: &str = "obsctl_rs::server::daemon";
    pub const SUPERVISOR: &str = "obsctl_rs::server::obs_supervisor";
    pub const COMMANDS: &str = "obsctl_rs::server::command_executor";
}

use crate::ipc::{
    broadcast::BroadcastHub,
    protocol::{LogEvent, LogLevel},
};
use crate::support::redaction::redact_message;

/// Say something once and have it reach both places a daemon message has to
/// appear: the process log, and the `logs` topic that connected clients watch.
///
/// Writing those two lines by hand, one after the other, with the message text
/// spelled out twice, would leave the operator's terminal and the TUI's log
/// pane one single-sided edit away from disagreeing about what happened.
///
/// `target` is the module name that goes on the wire in
/// [`LogEvent::target`], which clients filter on, so each owner constructs its
/// relay with a fixed `targets::*` constant. The tracing side cannot follow suit —
/// `tracing`'s `target:` has to be a literal — so relayed lines are attributed
/// to this module in the file-log layer. That is a deliberate trade: it shows
/// up only in the file log, and nothing on the IPC contract changes.
pub struct ServerLog {
    hub: Arc<BroadcastHub>,
    target: &'static str,
}

impl ServerLog {
    pub fn new(hub: Arc<BroadcastHub>, target: &'static str) -> Self {
        Self { hub, target }
    }

    /// A milestone: something worked, or is about to.
    pub fn info(&self, message: impl Into<String>) {
        self.emit(LogLevel::Info, message.into());
    }

    /// Something went wrong, so it reaches a watching client's log pane by the
    /// same route a milestone does instead of only existing in a process log
    /// nobody may be reading.
    pub fn warn(&self, message: impl Into<String>) {
        self.emit(LogLevel::Warn, message.into());
    }

    /// One redacted string for both sinks. Redacting only inside `LogEvent`
    /// would leave the process log (stderr, the log file, journald) holding
    /// the secret the TUI never sees.
    fn emit(&self, level: LogLevel, message: String) {
        let message = redact_message(message);
        if level == LogLevel::Info {
            info!("{message}");
        } else {
            warn!("{message}");
        }
        self.publish(level, message);
    }

    /// Route a message by an already-known level: milestones through
    /// [`Self::info`], everything else through [`Self::warn`]. For the callers
    /// that carry a [`LogLevel`] value instead of choosing a method at the
    /// call site.
    pub fn log(&self, level: LogLevel, message: impl Into<String>) {
        match level {
            LogLevel::Info => self.info(message),
            // The relay only speaks in milestones and warnings — see the two
            // methods above — so a level below Info is voiced as a warning
            // too, exactly as the call sites did before this method existed.
            LogLevel::Trace | LogLevel::Debug | LogLevel::Warn | LogLevel::Error => {
                self.warn(message)
            }
        }
    }

    /// A notice for watching clients only. OBS change notices arrive at the
    /// rate a user clicks around OBS, so they go to the `logs` topic but not
    /// to the process log, exactly as before they went through this type.
    pub fn notify(&self, message: impl Into<String>) {
        self.publish(LogLevel::Info, message.into());
    }

    fn publish(&self, level: LogLevel, message: String) {
        self.hub
            .publish_log(LogEvent::new(level, message).with_target(self.target));
    }
}

#[cfg(test)]
mod target_pins {
    use super::targets;

    #[test]
    fn wire_log_targets_are_unchanged() {
        assert_eq!(targets::DAEMON, "obsctl_rs::server::daemon");
        assert_eq!(targets::SUPERVISOR, "obsctl_rs::server::obs_supervisor");
        assert_eq!(targets::COMMANDS, "obsctl_rs::server::command_executor");
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::fmt::writer::MakeWriter;

    use crate::ipc::protocol::{LogEvent, ServerMessage, Topic};

    use super::*;

    /// A tracing sink that records bytes and does not redact them. The test
    /// needs the raw process-log line, so the production redacting layer must
    /// not sit in front of this buffer.
    #[derive(Clone)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

    impl Capture {
        fn new() -> Self {
            Self(Arc::new(Mutex::new(Vec::new())))
        }

        fn text(&self) -> String {
            String::from_utf8(self.0.lock().expect("test log buffer").clone())
                .expect("log bytes are utf-8")
        }
    }

    impl Write for CaptureWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("test log buffer").write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0.lock().expect("test log buffer").flush()
        }
    }

    impl<'a> MakeWriter<'a> for Capture {
        type Writer = CaptureWriter;

        fn make_writer(&'a self) -> Self::Writer {
            CaptureWriter(Arc::clone(&self.0))
        }
    }

    #[test]
    fn info_redacts_a_password_in_the_process_log_and_on_the_logs_topic() {
        let capture = Capture::new();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .with_ansi(false)
            .with_writer(capture.clone())
            .finish();
        let hub = Arc::new(BroadcastHub::new());
        let mut logs = hub.subscribe(Topic::Logs);
        let relay = ServerLog::new(Arc::clone(&hub), targets::DAEMON);

        tracing::subscriber::with_default(subscriber, || {
            relay.info("connect failed password=hunter2");
        });

        let ServerMessage::Event { topic, data } = logs
            .try_recv()
            .expect("logs topic event")
            .decode()
            .expect("log frame")
        else {
            panic!("expected a log event");
        };
        assert_eq!(topic, Topic::Logs);
        let event: LogEvent = serde_json::from_value(data).expect("log event json");
        assert!(!event.message.contains("hunter2"));
        assert!(event.message.contains("[REDACTED]"));

        let process_log = capture.text();
        assert!(
            !process_log.contains("hunter2"),
            "process log leaked the secret: {process_log}"
        );
        assert!(process_log.contains("[REDACTED]"));
    }
}
