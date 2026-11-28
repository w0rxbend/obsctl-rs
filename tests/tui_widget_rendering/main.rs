//! Widget rendering tests: each widget drawn into Ratatui's `TestBackend`
//! and read back as text, across connected, disconnected, empty, error and
//! ASCII states. One module per widget.

#[path = "../support/mod.rs"]
mod support;

mod audio;
mod background;
mod command_palette;
mod connection;
mod header;
mod hit_testing;
mod live_bar;
mod logs;
mod name_lists;
mod scene_profile;
mod scene_profile_stale;
mod scenes;
mod settings;
mod splash;
mod state_matrix;
mod stats;
mod status;
mod which_key;
