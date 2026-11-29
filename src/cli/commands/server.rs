//! `obsctl server`: run the daemon, offering first-run setup when there is no config.

use std::path::PathBuf;

use rust_i18n::t;

use crate::cli::async_runtime::tokio_runtime;
use crate::cli::setup_wizard;
use crate::error::ObsctlError;
use crate::server::daemon;
use crate::server::options::ServerOptions;

pub(in crate::cli) fn run_server(config_path: Option<PathBuf>, headless: bool) -> i32 {
    // The path the daemon will use was already settled by `resolve_config_path`,
    // so first-time setup writes to the same file the daemon then reads.
    if let Some(ref path) = config_path
        && !path.exists()
        && !headless
        && let Err(error) = setup_wizard::run(
            path,
            &mut std::io::stdin().lock(),
            &mut std::io::stderr(),
            setup_wizard::password_echo_for_stdin(),
        )
    {
        eprintln!("{}", t!("cli.setup.failed", error = error.to_string()));
        return ObsctlError::Io(error).exit_code();
    }

    let rt = match tokio_runtime("server") {
        Ok(rt) => rt,
        Err(error) => return error.exit_code(),
    };

    let options = ServerOptions { config_path };

    rt.block_on(daemon::run(options))
}
