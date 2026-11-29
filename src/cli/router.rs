//! Mode dispatch: one entry point that picks the command to run.

use crate::cli::args::{Cli, Commands};
use crate::cli::commands::init::run_init;
use crate::cli::commands::server::run_server;
use crate::cli::commands::service::run_service;
use crate::cli::commands::tui::run_tui;
use crate::cli::commands::validate::run_validate_config;
use crate::cli::logging::{effective_log_level, init_logging};
use crate::cli::proxy::run_proxy;
use crate::cli::startup::{Startup, resolve_config_path};

pub fn run(cli: Cli) -> i32 {
    // Logging is installed before anything else, and in particular before
    // localization. `localization::init` warns through `tracing` when the
    // requested locale is unknown ("unsupported locale, falling back to en").
    // A `tracing` event emitted while no subscriber is installed is discarded,
    // so with the old order that warning could never reach the user: someone
    // setting `OBSCTL_LOCALE=fr` was silently given English with no
    // explanation. Installing the subscriber first is what makes the
    // diagnostic reachable.
    let level = effective_log_level(&cli);
    init_logging(cli.command.as_ref(), level);

    let startup = Startup::resolve(resolve_config_path(cli.config.clone()));
    crate::localization::init(startup.config_path.as_deref(), startup.config_locale());

    match cli.command {
        None | Some(Commands::Tui) => run_tui(&startup),
        Some(Commands::Init) => run_init(startup.config_path.as_deref(), cli.force),
        Some(Commands::ValidateConfig) => run_validate_config(startup.config_path.as_deref()),
        Some(Commands::Server { headless }) => run_server(startup.config_path, headless),
        Some(Commands::Service { action }) => run_service(action),
        Some(cmd) => run_proxy(&startup, cmd, cli.json),
    }
}

#[cfg(test)]
mod tests {

    use crate::cli::args::{Cli, Commands};
    use crate::cli::proxy::request::{ProxyRequest, proxy_payload};
    use crate::cli::proxy::transport::ProxyCtx;
    use crate::config::model;
    use crate::runtime::logger::LogFilterLevel;

    use super::*;
    use crate::support::fs;

    use crate::test_support::env as test_env;

    fn with_rust_log_env<R>(value: Option<&str>, f: impl FnOnce() -> R) -> R {
        test_env::with_env_var("RUST_LOG", value, f)
    }

    fn with_obsctl_config_env<R>(value: Option<&std::path::Path>, f: impl FnOnce() -> R) -> R {
        test_env::with_env_var_os("OBSCTL_CONFIG", value.map(|p| p.as_os_str().to_owned()), f)
    }

    #[cfg(unix)]
    fn with_rust_log_env_os<R>(value: Option<std::ffi::OsString>, f: impl FnOnce() -> R) -> R {
        test_env::with_env_var_os("RUST_LOG", value, f)
    }

    /// A `tracing` writer that keeps everything written to it in memory.
    ///
    /// `tracing` events are dropped when no subscriber is installed, so the
    /// only way to show that a warning is actually reachable is to install a
    /// subscriber and read back what it recorded. Cloning shares one buffer:
    /// the subscriber gets one handle and the test keeps another to inspect.
    #[derive(Clone, Default)]
    struct SharedBuffer(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl SharedBuffer {
        fn contents(&self) -> String {
            let bytes = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            String::from_utf8_lossy(&bytes).into_owned()
        }
    }

    impl std::io::Write for SharedBuffer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedBuffer {
        type Writer = SharedBuffer;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    #[test]
    fn unsupported_locale_warning_reaches_an_installed_subscriber() {
        let buffer = SharedBuffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buffer.clone())
            .with_ansi(false)
            .finish();

        // `with_default` installs the subscriber for this thread only, so the
        // test does not fight the process-wide subscriber `run()` installs.
        tracing::subscriber::with_default(subscriber, || {
            assert_eq!(
                crate::localization::resolve_locale(Some("fr".to_string()), None),
                "en"
            );
        });

        assert!(
            buffer.contents().contains("unsupported locale"),
            "resolve_locale must report the fallback through tracing; got: {}",
            buffer.contents()
        );
    }

    #[test]
    fn init_logging_installs_a_subscriber_before_localization_runs() {
        // `run()` calls `init_logging` and only then `init_localization`. Both
        // install process-wide state that can only be set once, so this test
        // checks the property that ordering exists to guarantee: after logging
        // init, a `tracing` warning has somewhere to go. `try_init` inside
        // `logger::init_cli` is a no-op if another test already installed a
        // subscriber, which is why the assertion is about a subscriber being
        // present rather than about this call being the one that set it.
        init_logging(Some(&Commands::Tui), LogFilterLevel::Warn);
        assert!(
            tracing::dispatcher::has_been_set(),
            "a global tracing subscriber must exist before localization warns"
        );
    }

    /// A `ProxyCtx` that can report a failure but could never connect: these
    /// tests assert that bad arguments are refused without a daemon.
    fn offline_proxy_ctx() -> ProxyCtx {
        ProxyCtx {
            socket_path: std::path::PathBuf::from("/tmp/obsctl-test.sock"),
            json_output: false,
        }
    }

    #[test]
    fn proxy_payload_rejects_percent_out_of_range_without_server() {
        for percent in [101u8, 255] {
            let request = proxy_payload(&Commands::Vol {
                target: "Mic".to_string(),
                percent,
            });
            match request {
                ProxyRequest::Invalid(error) => {
                    assert_eq!(offline_proxy_ctx().emit_local_error(&error), 5);
                }
                _ => panic!("percent {percent} must not become a request"),
            }
        }
    }

    #[test]
    fn proxy_payload_rejects_invalid_target_without_server() {
        let bad_targets = [
            Commands::Mute {
                target: "Bad\nTarget".to_string(),
            },
            Commands::Scene {
                target: "   ".to_string(),
            },
        ];

        for command in bad_targets {
            match proxy_payload(&command) {
                ProxyRequest::Invalid(error) => {
                    assert_eq!(offline_proxy_ctx().emit_local_error(&error), 5);
                }
                _ => panic!("{command:?} must not become a request"),
            }
        }
    }

    /// Each of the four forms of `scene-profile` becomes a different daemon
    /// command. The one that matters most is the last: with nothing given, the
    /// subcommand *reports*. It used to clear, so the natural way to ask which
    /// profile was active was also the way to switch it off.
    #[test]
    fn each_form_of_scene_profile_becomes_its_own_daemon_command() {
        let cases = [
            (Some("streaming"), false, None, "set_scene_profile"),
            (None, true, None, "clear_scene_profile"),
            (None, false, Some("night"), "delete_scene_profile"),
            (None, false, None, "list_scene_profiles"),
        ];

        for (target, off, delete, expected) in cases {
            let command = Commands::SceneProfile {
                target: target.map(str::to_string),
                off,
                delete: delete.map(str::to_string),
            };
            match proxy_payload(&command) {
                ProxyRequest::Send(payload, _) => assert_eq!(payload.name, expected),
                _ => panic!("{command:?} must become a request"),
            }
        }
    }

    /// The bare form and `scene-profiles` are the same request, so a user who
    /// guesses either spelling gets the same answer.
    #[test]
    fn bare_scene_profile_sends_the_same_listing_as_scene_profiles() {
        let bare = Commands::SceneProfile {
            target: None,
            off: false,
            delete: None,
        };
        match (
            proxy_payload(&bare),
            proxy_payload(&Commands::SceneProfiles),
        ) {
            (ProxyRequest::Send(one, _), ProxyRequest::Send(other, _)) => {
                assert_eq!(one.name, other.name);
                assert_eq!(one.args, other.args);
            }
            _ => panic!("both spellings must become a request"),
        }
    }

    #[test]
    fn scene_profiles_lists_without_arguments() {
        match proxy_payload(&Commands::SceneProfiles) {
            ProxyRequest::Send(payload, _) => {
                assert_eq!(payload.name, "list_scene_profiles");
                assert_eq!(payload.args, serde_json::Value::Null);
            }
            _ => panic!("scene-profiles must become a request"),
        }
    }

    #[test]
    fn proxy_payload_leaves_locally_handled_modes_unproxied() {
        for command in [
            Commands::Init,
            Commands::ValidateConfig,
            Commands::Tui,
            Commands::Server { headless: true },
        ] {
            assert!(
                matches!(proxy_payload(&command), ProxyRequest::NotProxied),
                "{command:?} is run by the router, not sent to the daemon"
            );
        }
    }

    #[test]
    fn effective_log_level_prefers_cli_verbose() {
        let cli = Cli {
            config: None,
            log_level: None,
            verbose: true,
            force: false,
            json: false,
            command: None,
        };
        assert_eq!(effective_log_level(&cli), LogFilterLevel::Debug);
    }

    #[test]
    fn effective_log_level_uses_log_level_arg() {
        let cli = Cli {
            config: None,
            log_level: Some(LogFilterLevel::Error),
            verbose: false,
            force: false,
            json: false,
            command: None,
        };
        assert_eq!(effective_log_level(&cli), LogFilterLevel::Error);
    }

    #[test]
    fn effective_log_level_rejects_invalid_rust_log() {
        let cli = Cli {
            config: None,
            log_level: None,
            verbose: false,
            force: false,
            json: false,
            command: Some(Commands::Server { headless: false }),
        };
        with_rust_log_env(Some("verbose"), || {
            assert_eq!(effective_log_level(&cli), LogFilterLevel::Info);
        });
    }

    #[cfg(unix)]
    #[test]
    fn effective_log_level_rejects_non_unicode_rust_log() {
        use std::os::unix::ffi::OsStringExt;

        let cli = Cli {
            config: None,
            log_level: None,
            verbose: false,
            force: false,
            json: false,
            command: Some(Commands::Tui),
        };
        with_rust_log_env_os(Some(std::ffi::OsString::from_vec(vec![0xff])), || {
            assert_eq!(effective_log_level(&cli), LogFilterLevel::Warn);
        });
    }

    /// Build a `Startup` from a config file written for the test.
    fn startup_for(path: &std::path::Path) -> Startup {
        Startup::resolve(Some(path.to_path_buf()))
    }

    #[test]
    fn startup_rejects_zero_refresh_interval() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(&path, "version: 1\nui:\n  refresh_interval_ms: 0\n").unwrap();
        let err = startup_for(&path).runtime.unwrap_err().to_string();
        assert!(err.contains("refresh_interval_ms"));
    }

    #[test]
    fn startup_rejects_invalid_host() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(
            &path,
            "version: 1\nconnection:\n  host: bad host\n  password: foo\n",
        )
        .unwrap();

        let err = startup_for(&path).runtime.unwrap_err().to_string();
        assert!(err.contains("config invalid"));
        assert!(err.contains("connection.host"));
    }

    #[test]
    fn startup_rejects_invalid_socket_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(&path, "version: 1\nserver:\n  socket_path: relative.sock\n").unwrap();

        let err = startup_for(&path).runtime.unwrap_err().to_string();
        assert!(err.contains("server.socket_path"));
    }

    #[test]
    fn startup_without_any_config_path_uses_defaults() {
        let startup = Startup::resolve(None);
        let runtime = startup.runtime().unwrap();
        assert!(runtime.socket_path.is_absolute());
        assert_eq!(
            runtime
                .socket_path
                .file_name()
                .and_then(|name| name.to_str()),
            Some("obsctl.sock")
        );
        assert_eq!(
            runtime.config.ui.refresh_interval_ms,
            model::Config::default().ui.refresh_interval_ms
        );
    }

    /// `--config` wins over `OBSCTL_CONFIG`, which wins over the platform
    /// default. This is the precedence rule `resolve_config_path` documents;
    /// it is asserted here because it used to be spread over four callees that
    /// each re-applied a piece of it.
    #[test]
    fn config_path_precedence_prefers_the_explicit_flag_then_the_env_var() {
        let dir = tempfile::tempdir().unwrap();
        let from_env = dir.path().join("from-env.yml");
        let from_flag = dir.path().join("from-flag.yml");

        with_obsctl_config_env(Some(from_env.as_path()), || {
            assert_eq!(
                resolve_config_path(Some(from_flag.clone())),
                Some(from_flag.clone())
            );
            assert_eq!(resolve_config_path(None), Some(from_env.clone()));
        });
    }

    /// With no `--config`, the config named by `OBSCTL_CONFIG` is the one read,
    /// and the socket path and refresh interval come from it.
    #[test]
    fn startup_without_explicit_path_reads_the_env_config() {
        let dir = tempfile::tempdir().unwrap();
        let socket_dir = dir.path().join("sockets");
        std::fs::create_dir(&socket_dir).unwrap();
        fs::secure_permissions(&socket_dir, 0o700).unwrap();
        let socket_path = socket_dir.join("obsctl.sock");
        let config_path = dir.path().join("config.yml");
        std::fs::write(
            &config_path,
            format!(
                "version: 1\nserver:\n  socket_path: {}\nui:\n  refresh_interval_ms: 321\n",
                socket_path.display()
            ),
        )
        .unwrap();

        with_obsctl_config_env(Some(config_path.as_path()), || {
            let startup = Startup::resolve(resolve_config_path(None));
            assert_eq!(startup.config_path.as_deref(), Some(config_path.as_path()));
            let runtime = startup.runtime().unwrap();
            assert_eq!(runtime.socket_path, socket_path);
            assert_eq!(runtime.config.ui.refresh_interval_ms, 321);
        });
    }

    /// A config that cannot be read must not decide the language: the command
    /// that needs the config is the one that reports the failure.
    #[test]
    fn startup_locale_is_absent_when_the_config_cannot_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(&path, "version: [\n").unwrap();

        let startup = startup_for(&path);
        assert!(startup.runtime().is_err());
        assert_eq!(startup.config_locale(), None);
    }

    #[test]
    fn startup_exposes_the_configured_locale() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        std::fs::write(&path, "version: 1\nui:\n  locale: uk\n").unwrap();

        assert_eq!(startup_for(&path).config_locale(), Some("uk"));
    }
}
