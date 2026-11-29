//! Size limits the wire protocol publishes.

/// Maximum size of one framed IPC JSON line, including the trailing newline.
pub const MAX_IPC_LINE_BYTES: usize = 64 * 1024;

pub const MAX_IPC_REQUEST_ID_BYTES: usize = 64;

pub const MAX_COMMAND_NAME_BYTES: usize = 64;

pub use crate::domain::scene_profiles::MAX_HIDDEN_SCENES_PER_PROFILE;

/// Maximum number of topics accepted in a single subscribe command.
pub const MAX_SUBSCRIBE_TOPICS: usize = 16;
