//! Daemon integration tests through the real composition root
//! (`server::wiring`), a fake OBS and real IPC sockets. One module per feature.

#[path = "../support/mod.rs"]
mod support;

mod command_lanes;
mod commands_characterization;
mod commands_obs;
mod commands_offline;
mod concurrent_obs_requests;
mod config_reload;
mod event_routing;
mod golden_daemon_responses;
mod instance_lock;
mod obs_names;
mod refresh_overlap;
mod scene_profiles;
mod snapshot_frame;
mod supervisor_lifecycle;
mod tui_session_e2e;
mod ui_theme;
