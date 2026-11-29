//! What the daemon says about itself: version, uptime, OBS link.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerStatus {
    pub pid: u32,
    pub uptime_seconds: u64,
    pub socket_path: std::path::PathBuf,
    pub client_count: usize,
    pub obs_connected: bool,
    pub reconnecting: bool,
    pub last_error: Option<String>,
}
