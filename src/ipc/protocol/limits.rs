//! Size limits the wire protocol publishes.

use std::time::Duration;

/// Maximum size of one framed IPC JSON line, including the trailing newline.
pub const MAX_IPC_LINE_BYTES: usize = 64 * 1024;

/// Concurrent IPC sessions one daemon will serve.
///
/// The next connection is answered with `SERVER_UNAVAILABLE` (id
/// [`SESSION_CAP_REQUEST_ID`]) and closed. It does not take a slot.
pub const MAX_IPC_SESSIONS: usize = 64;

/// A socket write that takes longer than this ends the session.
pub const IPC_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a session that has not subscribed may sit without a client frame.
///
/// Longer than the client's 30s command budget, so a command still in flight
/// is not cut off by this. A subscribed session is not idle: the TUI holds one.
pub const IPC_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

/// Request id on the unsolicited refusal written when [`MAX_IPC_SESSIONS`] is
/// already taken. The client has not spoken, so there is no id to echo.
pub const SESSION_CAP_REQUEST_ID: &str = "session-cap";

/// Request id on the frame written when [`IPC_IDLE_TIMEOUT`] fires.
pub const IDLE_SESSION_REQUEST_ID: &str = "idle";

pub const MAX_IPC_REQUEST_ID_BYTES: usize = 64;

pub const MAX_COMMAND_NAME_BYTES: usize = 64;

pub use crate::domain::scene_profiles::{MAX_HIDDEN_SCENES_PER_PROFILE, MAX_SCENE_PROFILES};

/// Maximum number of topics accepted in a single subscribe command.
pub const MAX_SUBSCRIBE_TOPICS: usize = 16;
