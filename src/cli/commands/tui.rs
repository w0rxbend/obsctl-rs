//! `obsctl tui`: start the terminal UI against a running daemon.

use rust_i18n::t;

use crate::cli::async_runtime::tokio_runtime;
use crate::cli::exit::fail;
use crate::cli::startup::Startup;

pub(in crate::cli) fn run_tui(startup: &Startup) -> i32 {
    let runtime = match startup.runtime() {
        Ok(runtime) => runtime,
        Err(error) => return fail(t!("cli.config.load_failed", error = error)),
    };

    let options =
        crate::tui::app::TuiOptions::from_config(&runtime.config, startup.config_path.clone());

    let rt = match tokio_runtime("TUI") {
        Ok(rt) => rt,
        Err(error) => return error.exit_code(),
    };

    match rt.block_on(crate::tui::app::run(&runtime.socket_path, options)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{}", t!("cli.tui.error", error = e));
            // The error's own class, not a fixed 1. A config the TUI cannot
            // load before startup still exits 1 via `fail` above.
            e.exit_code()
        }
    }
}
