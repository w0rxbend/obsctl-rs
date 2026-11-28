//! The shell commands obsctl suggests for getting a daemon running. The
//! sentences around them are localized at each call site; the commands are
//! not, and are defined once here so the CLI and the TUI cannot drift apart.

/// Start the daemon in the foreground, without the TUI.
pub const START_DAEMON: &str = "obsctl server --headless";
/// Install the systemd user unit.
pub const INSTALL_SERVICE: &str = "obsctl service install";
/// Enable and start the installed unit.
pub const SYSTEMCTL_ENABLE: &str = "systemctl --user enable --now obsctl.service";
