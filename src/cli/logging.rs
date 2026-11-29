//! Which log level a command runs at, and starting the logger for it.

use crate::cli::args::{Cli, Commands};
use crate::runtime::logger;
use crate::runtime::logger::LogFilterLevel;
use crate::support::validation::read_env_token;

/// Install the process-wide `tracing` subscriber for the mode being launched.
///
/// The daemon logs to a file as well as stderr, because its output has to
/// outlive the terminal it was started from and is also replayed to connected
/// clients over the `logs` IPC topic. Every other mode is a short-lived
/// foreground command, so stderr alone is enough.
pub(super) fn init_logging(command: Option<&Commands>, level: LogFilterLevel) {
    match command {
        Some(Commands::Server { .. }) => logger::init_server(level, logger::default_log_path()),
        _ => logger::init_cli(level),
    }
}

/// Derive the effective log level from CLI flags.
///
/// Priority: `--verbose` > `--log-level` > `RUST_LOG` env var > mode default.
pub(super) fn effective_log_level(cli: &Cli) -> LogFilterLevel {
    if cli.verbose {
        return LogFilterLevel::Debug;
    }
    if let Some(level) = cli.log_level {
        return level;
    }
    if let Some(rust_log) = read_env_token("RUST_LOG")
        && let Ok(level) = crate::cli::args::parse_log_level(&rust_log)
    {
        return level;
    }
    match &cli.command {
        Some(Commands::Server { .. }) => LogFilterLevel::Info,
        _ => LogFilterLevel::Warn,
    }
}
