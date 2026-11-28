//! Helpers shared by the integration-test targets that declare `mod support;`.
//! Each target compiles the whole tree, so helpers one target does not use
//! must not fail `clippy -D warnings` there.

#[allow(dead_code, unused_imports)]
pub mod daemon;
#[allow(dead_code, unused_imports)]
pub mod fake_ipc_daemon;
#[allow(dead_code, unused_imports)]
pub mod fake_obs_server;
#[allow(dead_code, unused_imports)]
pub mod fs;
#[allow(dead_code, unused_imports)]
pub mod ipc;
#[allow(dead_code, unused_imports)]
pub mod obs;
#[allow(dead_code, unused_imports)]
pub mod render;
#[allow(dead_code, unused_imports)]
pub mod snapshots;
#[allow(dead_code, unused_imports)]
pub mod tui_models;
