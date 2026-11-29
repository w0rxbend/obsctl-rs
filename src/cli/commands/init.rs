//! `obsctl init`: write a starter config.

use rust_i18n::t;

use crate::cli::exit::{GENERIC_LOCAL_FAILURE_EXIT_CODE, fail};
use crate::config::writer;

pub(in crate::cli) fn run_init(config_path: Option<&std::path::Path>, force: bool) -> i32 {
    let Some(path) = config_path else {
        return fail(t!("cli.init.no_config_dir"));
    };

    if path.exists() && !force {
        eprintln!("{}", t!("cli.init.already_exists", path = path.display()));
        // No `ObsctlError` variant names "the file is already there", and
        // adding one would change the public error table, so this reports the
        // unclassified local failure code by name rather than as a literal.
        return GENERIC_LOCAL_FAILURE_EXIT_CODE;
    }

    match writer::write_default(path) {
        Ok(()) => {
            println!("{}", t!("cli.init.success", path = path.display()));
            0
        }
        Err(e) => fail(e),
    }
}
