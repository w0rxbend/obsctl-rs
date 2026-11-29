#[cfg(not(unix))]
compile_error!("obsctl supports Unix platforms only");

pub(crate) mod cli;
pub mod config;
pub(crate) mod domain;
pub mod error;
pub mod ipc;
pub(crate) mod localization;
pub mod obs;
pub(crate) mod platform;
pub(crate) mod runtime;
pub mod server;
pub(crate) mod service;
pub mod snapshot;
pub mod support;
#[cfg(test)]
pub(crate) mod test_support;
pub mod tui;

// Embeds `locales/en.yml` into the binary at compile time as the ultimate
// fallback, and layers `localization::FileBackend` on top so runtime locale
// override files (see `localization` module docs) take priority when present.
rust_i18n::i18n!(
    "locales",
    fallback = "en",
    backend = localization::FileBackend::new()
);

pub fn run() -> i32 {
    use clap::Parser as _;
    let cli = cli::args::Cli::parse();
    cli::router::run(cli)
}
