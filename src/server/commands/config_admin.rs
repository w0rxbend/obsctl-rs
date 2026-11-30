//! Commands that validate, reload or rebuild the config file.

use rust_i18n::t;
use serde_json::Value;
use tracing::info;

use super::CommandExecutor;
use super::reply::{message_reply, serialize_result};
use crate::config::dump as dump_config_mod;
use crate::config::loader::load_with_warnings;
use crate::config::schema::{ValidationWarning, validate};
use crate::config::writer::write_atomic;
use crate::error::Result;
use crate::ipc::protocol::DumpConfigResult;
use crate::ipc::protocol::{ReloadConfigReply, ValidateConfigReply, reply_action};
use crate::obs::queries;
use crate::server::commands::args::required_string;
use crate::server::shared::config_store::FileLock;

impl CommandExecutor {
    /// Write a config file that lists every scene and input OBS currently has,
    /// merged over whatever the user already configured, then reload it.
    pub(super) async fn cmd_dump_config(&self) -> Result<Value> {
        // Checked first: without a path there is nowhere to write, and the OBS
        // round-trips below would be work thrown away.
        let path = self
            .config
            .require_path("dump-config requires a config file path")?;

        let obs_resources = self.fetch_dumpable_obs_resources().await?;

        // Taken after the OBS round trips and before the first read of the
        // file: everything from here to the reload is one read-modify-write of
        // the config file and must not be interleaved with another one. The OBS
        // requests are left outside it so a dump does not hold the lock while
        // waiting on the network.
        let file = self.config.lock_file().await?;
        let base = self.config.write_base(&file, path).await;
        let merged = dump_config_mod::merge(&base.config, &obs_resources)?;

        let backup = crate::config::backup::write_backup(path)?;
        write_atomic(&merged, path)?;
        match backup {
            Some(backup) => info!(
                "{}",
                t!(
                    "config.dump.wrote",
                    path = path.display(),
                    backup = backup.display()
                )
            ),
            None => info!("{}", t!("config.dump.no_previous", path = path.display())),
        }

        let reload = self.reload_after_dump(&file, path).await;

        let scene_count = merged.scenes.len();
        let input_count = merged.audio.inputs.len();
        let result = DumpConfigResult {
            message: format!("config dumped: {scene_count} scenes, {input_count} inputs"),
            action: reply_action::CONFIG_DUMPED.to_string(),
            target: None,
            merge_base_error: base.error,
            reload_failed: reload.error.is_some(),
            warnings: reload.warnings,
            reload_error: reload.error,
            scenes: scene_count,
            inputs: input_count,
        };
        serialize_result(result, "dump-config result")
    }

    /// The scene and input names a dumped config should list.
    async fn fetch_dumpable_obs_resources(&self) -> Result<dump_config_mod::ObsResources> {
        let client = self.require_obs().await?;

        let scenes = queries::scene_names(&client).await?;
        let inputs = queries::input_names(&client).await?;

        Ok(dump_config_mod::ObsResources { scenes, inputs })
    }

    /// Load the file `cmd_dump_config` just wrote back into memory.
    ///
    /// A failure here is reported, not returned: the dump itself succeeded and
    /// the file is on disk, so the caller gets `reload_error` in its result
    /// rather than an error that would imply nothing was written.
    async fn reload_after_dump(
        &self,
        file: &FileLock<'_>,
        path: &std::path::Path,
    ) -> DumpReloadOutcome {
        match load_with_warnings(path) {
            Ok((new_config, warnings)) => {
                self.log_config_warnings(&warnings, "after dump reload");
                // Installing re-projects: aliases and hidden flags edited in
                // the file since startup must reach the snapshot that `scene`
                // and `mute` resolve against.
                self.config.install(file, new_config, &self.state).await;
                DumpReloadOutcome {
                    warnings: Self::warning_messages(&warnings),
                    error: None,
                }
            }
            Err(e) => {
                self.log
                    .warn(format!("Config reload after dump failed: {e}"));
                DumpReloadOutcome {
                    warnings: Vec::new(),
                    error: Some(e.to_string()),
                }
            }
        }
    }

    /// Write `ui.theme` and leave every other setting in the file alone.
    ///
    /// The TUI used to do this read-modify-write itself. A scene-profile save
    /// in the daemon could land between that read and that write and then
    /// disappear. One writer, this command, closes that window.
    pub(super) async fn cmd_set_ui_theme(&self, args: &Value) -> Result<Value> {
        let theme = required_string(args, "theme")?;
        let saved = theme.clone();
        let missing = t!("server.config.ui_theme_needs_path");
        let edited = self
            .config
            .edit(&self.state, missing.as_ref(), |config| {
                config.ui.theme = saved;
                Ok(())
            })
            .await?;
        self.log_config_warnings(&edited.warnings, "after ui theme change");
        info!("UI theme set to: {theme}");
        message_reply(
            reply_action::THEME_SET,
            format!("theme set: {theme}"),
            Some(theme),
        )
    }

    pub(super) async fn cmd_validate_config(&self) -> Result<Value> {
        let config = self.config.current().await;
        let warnings = validate(&config)?;
        let warning_msgs: Vec<String> = warnings.iter().map(|w| w.0.clone()).collect();
        serialize_result(
            ValidateConfigReply {
                valid: true,
                warnings: warning_msgs,
            },
            "validate-config result",
        )
    }

    pub(super) async fn cmd_reload_config(&self) -> Result<Value> {
        let result = self.reload_config_from_disk().await;
        match &result {
            Ok(warnings) => {
                // The wire text stays "Config reloaded" — clients match on it.
                self.log.info("Config reloaded");
                let warning_count = warnings.len();
                if warning_count > 0 {
                    self.log
                        .info(format!("Config reloaded with {warning_count} warning(s)"));
                }
            }
            Err(e) => self.log.warn(format!("Config reload failed: {e}")),
        }

        let warnings = result?;
        let warning_msgs = Self::warning_messages(&warnings);
        serialize_result(
            ReloadConfigReply {
                message: "config reloaded".to_string(),
                action: reply_action::CONFIG_RELOADED.to_string(),
                target: None,
                warnings: warning_msgs,
            },
            "reload-config result",
        )
    }

    async fn reload_config_from_disk(&self) -> Result<Vec<ValidationWarning>> {
        // `install` broadcasts the updated metadata itself. That includes
        // which scenes are hidden, so hand-editing `active_scene_profile:` and
        // running `reload-config` re-hides the scene list without a restart.
        let warnings = self.config.reload(&self.state).await?;
        self.log_config_warnings(&warnings, "on reload");
        Ok(warnings)
    }
}

/// What happened when a freshly dumped config was read back in.
struct DumpReloadOutcome {
    warnings: Vec<String>,
    error: Option<String>,
}
