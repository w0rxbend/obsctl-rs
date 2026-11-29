//! `obsctl validate-config`: check a config file and report what is wrong.

use rust_i18n::t;

use crate::domain::errors::ObsctlError;

pub(in crate::cli) fn run_validate_config(config_path: Option<&std::path::Path>) -> i32 {
    let Some(path) = config_path else {
        // The wording is this command's own localized line; only the exit
        // code comes from the error value. `ObsctlError::exit_code()` is
        // the documented local classification (README "Exit Codes"), so
        // "no usable config means 2" is decided in exactly one place
        // instead of being re-typed as a literal here.
        eprintln!(
            "{}",
            t!("common.error", message = t!("cli.validate.no_config_path"))
        );
        return ObsctlError::ConfigNotFound(t!("cli.validate.no_config_path").to_string())
            .exit_code();
    };

    let (_config, warnings) = match crate::config::loader::load_with_warnings(path) {
        Ok(result) => result,
        Err(error) => {
            // Previously this returned a hard-coded 2 for every load failure,
            // including the ones the loader reports as `ObsctlError::Io`
            // (an unreadable file, a permissions problem) which the local table
            // classifies as a generic failure, 1. Asking the error for its own
            // code makes the two agree.
            eprintln!("{}", t!("common.error", message = error));
            return error.exit_code();
        }
    };

    for w in &warnings {
        eprintln!("{}", t!("common.warning", message = &w.0));
    }
    if warnings.is_empty() {
        println!("{}", t!("cli.validate.valid"));
    } else {
        println!(
            "{}",
            t!("cli.validate.valid_with_warnings", count = warnings.len())
        );
    }
    0
}
