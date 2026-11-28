//! Helpers shared by the integration-test targets that declare `mod support;`.
//! Each target compiles the whole tree, so helpers one target does not use
//! must not fail `clippy -D warnings` there.

#[allow(dead_code)]
pub mod daemon;
#[allow(dead_code)]
pub mod fake_obs_server;
#[allow(dead_code)]
pub mod ipc;
