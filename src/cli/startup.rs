//! What every mode starts from: the resolved config path and the loaded config.

use std::path::PathBuf;

use crate::config::{loader, model};
use crate::domain::errors::ObsctlError;
use crate::platform::paths;

/// Resolve the config file this launch will use.
///
/// Precedence, highest first:
///
/// 1. `--config` on the command line (already checked by clap's
///    `non_blank_path`: absolute, no traversal, no control characters);
/// 2. the `OBSCTL_CONFIG` environment variable (checked inside
///    [`paths::config_path`], which quietly falls back to the platform default
///    when the value is relative, a symlink, over-long, or not valid UTF-8);
/// 3. the platform default location, e.g. `~/.config/obsctl/config.yml`.
///
/// Because `paths::config_path()` already ends in `default_config_path()` on
/// every one of its rejection paths, the answer is `None` only when the
/// platform offers no config directory at all. That is why nothing downstream
/// re-applies any part of this chain: four callees used to end in their own
/// `.or_else(paths::config_path).or_else(paths::default_config_path)` that
/// could never change the value. Please do not put them back.
pub(super) fn resolve_config_path(explicit: Option<PathBuf>) -> Option<PathBuf> {
    explicit.or_else(paths::config_path)
}

/// Everything resolved once when the process starts, then handed to whichever
/// command runs.
///
/// Launching the TUI used to parse the config file three separate times — once
/// to find `ui.locale`, once to find the socket path, and once to find the
/// theme — each with its own idea of what to do when the file was bad (ignore
/// it, fail the command, silently use defaults). Reading it once and passing
/// the result around means one precedence rule, one read, and one decision
/// about failure.
pub(super) struct Startup {
    /// The config file in effect, or `None` when there is no config directory.
    pub(super) config_path: Option<PathBuf>,
    /// Outcome of the single attempt to read that file.
    ///
    /// Kept as a `Result` rather than being resolved here because the commands
    /// genuinely disagree about whether an unusable config is fatal: `init`
    /// exists to *write* a config file and has to run without one, while the
    /// TUI and the proxy commands need the socket path it names.
    ///
    /// The failure is kept as an [`ObsctlError`] rather than being flattened
    /// to a message here, so the classification survives as far as the command
    /// that reports it. Note that the commands do not agree on what to do with
    /// it: `run_tui` and `run_proxy` print it and exit 1, while
    /// `validate-config` (which re-reads the file itself) exits with
    /// `ObsctlError::exit_code()`, usually 2. That divergence predates this and
    /// is deliberately left alone — exit codes are a frozen contract (see the
    /// README's "Exit Codes" table).
    pub(super) runtime: Result<loader::LoadedRuntime, ObsctlError>,
}

impl Startup {
    pub(super) fn resolve(config_path: Option<PathBuf>) -> Self {
        let runtime = match config_path.as_deref() {
            Some(path) => loader::load_runtime(path),
            // No config file could be resolved at all, so the built-in
            // defaults plus the default socket location are the whole
            // configuration.
            None => {
                crate::config::socket::resolve_configured_socket_path(None).map(|socket_path| {
                    loader::LoadedRuntime {
                        config: model::Config::default(),
                        socket_path,
                    }
                })
            }
        };

        Self {
            config_path,
            runtime,
        }
    }

    /// The configured UI language, when the config could be read.
    ///
    /// A config that failed to load simply means "no override": which language
    /// the messages are in must never be the reason a command cannot run, and
    /// the command that actually needs the config reports the failure itself.
    pub(super) fn config_locale(&self) -> Option<&str> {
        self.runtime.as_ref().ok()?.config.ui.locale.as_deref()
    }

    /// The loaded config, or the error explaining why there is none.
    pub(super) fn runtime(&self) -> Result<&loader::LoadedRuntime, &ObsctlError> {
        self.runtime.as_ref()
    }
}
