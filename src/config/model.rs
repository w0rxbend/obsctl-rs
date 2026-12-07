use serde::{Deserialize, Serialize};

use crate::domain::scene_profiles::{ActiveSceneProfile, SceneVisibility, same_profile_name};

/// The config file format version obsctl reads and writes. Shared with the
/// Crystal obsctl, which writes the same `version:` key.
pub const CONFIG_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "ConfigDocument")]
pub struct Config {
    pub version: u32,
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub connection: ConnectionConfig,
    #[serde(default)]
    pub reconnect: ReconnectConfig,
    #[serde(default)]
    pub ui: UiConfig,
    #[serde(default)]
    pub scenes: Vec<SceneConfig>,
    /// Named sets of scene-visibility choices. Declared next to `scenes`
    /// because that is the list they describe; declaration order is also the
    /// order the config file is written back in.
    #[serde(default)]
    pub scene_profiles: Vec<SceneProfileConfig>,
    /// Which of `scene_profiles` is switched on, if any. Matched
    /// case-insensitively; a name nothing answers to is a validation warning,
    /// not an error, and leaves the per-scene `hidden` flags in charge.
    #[serde(default)]
    pub active_scene_profile: Option<String>,
    #[serde(default)]
    pub audio: AudioConfig,
    #[serde(default)]
    pub keymap: KeymapConfig,
}

// Keep presence information while parsing: the canonical reconnect section
// wins even when it explicitly contains the defaults (or an empty mapping).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigDocument {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    server: ServerConfig,
    #[serde(default)]
    connection: ConnectionConfig,
    #[serde(default)]
    reconnect: Option<ReconnectConfig>,
    #[serde(default)]
    ui: UiConfig,
    #[serde(default)]
    scenes: Vec<SceneConfig>,
    #[serde(default)]
    scene_profiles: Vec<SceneProfileConfig>,
    #[serde(default)]
    active_scene_profile: Option<String>,
    #[serde(default)]
    audio: AudioConfig,
    #[serde(default)]
    keymap: KeymapConfig,
}

impl From<ConfigDocument> for Config {
    fn from(mut document: ConfigDocument) -> Self {
        let legacy_reconnect = document.connection.reconnect.take();
        Self {
            version: document.version,
            server: document.server,
            connection: document.connection,
            reconnect: document.reconnect.or(legacy_reconnect).unwrap_or_default(),
            ui: document.ui,
            scenes: document.scenes,
            scene_profiles: document.scene_profiles,
            active_scene_profile: document.active_scene_profile,
            audio: document.audio,
            keymap: document.keymap,
        }
    }
}

fn default_version() -> u32 {
    1
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            server: ServerConfig::default(),
            connection: ConnectionConfig::default(),
            reconnect: ReconnectConfig::default(),
            ui: UiConfig::default(),
            scenes: Vec::new(),
            scene_profiles: Vec::new(),
            active_scene_profile: None,
            audio: AudioConfig::default(),
            keymap: KeymapConfig::default(),
        }
    }
}

impl Config {
    /// The profile the `active_scene_profile` field names, matched
    /// case-insensitively.
    ///
    /// `None` covers both "no profile selected" and "the selected one is not
    /// defined". Those are the same situation for every caller: fall back to
    /// the per-scene `hidden` flags. Validation is what tells the user about
    /// the second case, so nothing here needs to distinguish them.
    pub fn active_scene_profile(&self) -> Option<&SceneProfileConfig> {
        let wanted = self.active_scene_profile.as_deref()?;
        self.scene_profiles
            .iter()
            .find(|profile| same_profile_name(&profile.name, wanted))
    }

    /// Which scenes this config hides right now.
    ///
    /// The one call every consumer makes — the daemon when it builds a
    /// snapshot, and anything else that has to know. Re-deriving the rule from
    /// `scenes[].hidden` and `scene_profiles` at a call site is how a caller
    /// ends up disagreeing with the rest of obsctl about what is on screen.
    pub fn scene_visibility(&self) -> SceneVisibility {
        let active = match self.active_scene_profile() {
            Some(profile) => ActiveSceneProfile::Named(&profile.hidden),
            None => ActiveSceneProfile::None,
        };
        SceneVisibility::resolve(
            self.scenes
                .iter()
                .map(|scene| (scene.name.as_str(), scene.hidden)),
            active,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub socket_path: Option<String>,
    /// Preserved for Crystal obsctl compatibility; unused by the Rust daemon.
    pub pid_file: Option<String>,
    #[serde(default)]
    pub allow_remote_shutdown: bool,
    /// Preserved for Crystal obsctl compatibility; Rust startup is CLI-driven.
    pub start_embedded_if_missing: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            socket_path: None,
            pid_file: None,
            allow_remote_shutdown: false,
            start_embedded_if_missing: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionConfig {
    pub host: String,
    pub port: u16,
    /// Dial `wss://` instead of `ws://`. obs-websocket itself only serves
    /// plain `ws://`, so this is for an OBS behind a TLS-terminating proxy.
    pub tls: bool,
    /// PKCS#12 presented on `wss://`. Ignored when `tls` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_certificate_file: Option<String>,
    /// Environment variable that holds the PKCS#12 password. Empty means the
    /// archive has no password. This is the variable name, never the password.
    /// Ignored when `tls` is false.
    #[serde(
        default,
        deserialize_with = "deserialize_password_env",
        skip_serializing_if = "String::is_empty"
    )]
    pub client_certificate_password_env: String,
    /// Relay leaf fingerprints, each `sha256:` plus 64 hex digits. Empty keeps
    /// the system trust store. Ignored when `tls` is false.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relay_fingerprints: Vec<String>,
    #[serde(deserialize_with = "deserialize_password_env")]
    pub password_env: String,
    pub connect_timeout_ms: u64,
    pub request_timeout_ms: u64,
    pub password: Option<String>,
    /// Legacy field: `connection.reconnect` — migrated to top-level `reconnect` on load.
    #[serde(default, skip_serializing)]
    pub reconnect: Option<ReconnectConfig>,
}

fn deserialize_password_env<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    // Missing uses ConnectionConfig::default. Explicit null means the variable
    // name is empty: no OBS password env, or a PKCS#12 archive with no password.
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

impl std::fmt::Debug for ConnectionConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("client_certificate_file", &self.client_certificate_file)
            .field(
                "client_certificate_password_env",
                &self.client_certificate_password_env,
            )
            .field("relay_fingerprints", &self.relay_fingerprints)
            .field("password_env", &self.password_env)
            .field("connect_timeout_ms", &self.connect_timeout_ms)
            .field("request_timeout_ms", &self.request_timeout_ms)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl Default for ConnectionConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 4455,
            tls: false,
            client_certificate_file: None,
            client_certificate_password_env: String::new(),
            relay_fingerprints: Vec::new(),
            password_env: "OBS_WEBSOCKET_PASSWORD".to_string(),
            connect_timeout_ms: 3000,
            request_timeout_ms: 2500,
            password: None,
            reconnect: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReconnectConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub endless: bool,
    pub initial_delay_ms: u64,
    pub max_delay_ms: u64,
    pub multiplier: f64,
    pub jitter_ms: u64,
}

impl Default for ReconnectConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            endless: true,
            initial_delay_ms: 500,
            max_delay_ms: 10000,
            multiplier: 1.8,
            jitter_ms: 250,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub refresh_interval_ms: u64,
    /// Character the TUI command line opens with. `":"` (vim's command
    /// prompt) or `"/"`; both keys always work regardless of this setting,
    /// which only decides what `<leader>` mappings and mouse clicks insert.
    pub command_palette_prefix: String,
    /// Whether the TUI puts the terminal into mouse-reporting mode. Turning
    /// this off gives back the terminal's own click-to-select and
    /// copy-on-drag, at the cost of click/scroll navigation.
    #[serde(default = "default_true")]
    pub mouse: bool,
    /// Enables gradients, Unicode meters, rich borders, and animated terminal
    /// art. Disable for legacy terminals that only render basic ASCII safely.
    #[serde(default = "default_true")]
    pub advanced_ui: bool,
    #[serde(default = "default_true")]
    pub show_icons: bool,
    /// Built-in theme id (see `obsctl tui` settings view), or `"custom"` to
    /// use the palette defined in `custom_theme`.
    pub theme: String,
    #[serde(default)]
    pub custom_theme: Option<CustomThemeConfig>,
    /// UI language: `"en"` or `"uk"`. Unset (or unsupported) falls back to
    /// English. Overridable via the `OBSCTL_LOCALE` env var. See README.md
    /// "Localization" for how to add or override translations.
    #[serde(default)]
    pub locale: Option<String>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            refresh_interval_ms: 250,
            command_palette_prefix: crate::config::ui::DEFAULT_PALETTE_PREFIX.to_string(),
            mouse: true,
            advanced_ui: true,
            show_icons: true,
            theme: "default".to_string(),
            custom_theme: None,
            locale: None,
        }
    }
}

/// User-supplied palette for `ui.theme: custom`. Every color is an optional
/// `"#RRGGBB"` hex string; unset fields fall back to the default theme's
/// colors. See README.md "Custom Themes" for the full field reference.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomThemeConfig {
    pub bg: Option<String>,
    pub accent: Option<String>,
    pub accent_alt: Option<String>,
    pub fg: Option<String>,
    pub muted: Option<String>,
    pub border: Option<String>,
    pub border_focus: Option<String>,
    pub success: Option<String>,
    pub warning: Option<String>,
    pub danger: Option<String>,
    pub info: Option<String>,
    pub highlight_bg: Option<String>,
    pub highlight_fg: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SceneConfig {
    pub name: String,
    pub alias: Option<String>,
    pub shortcut: Option<String>,
    pub group: Option<String>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub hidden: bool,
}

/// One named set of scene-visibility choices — an "obsctl scene profile",
/// unrelated to an OBS profile. `hidden` names the scenes this profile hides,
/// spelled as OBS spells them; every other scene is visible while it is active.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SceneProfileConfig {
    pub name: String,
    #[serde(default)]
    pub hidden: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AudioConfig {
    #[serde(default)]
    pub inputs: Vec<AudioInputConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioInputConfig {
    pub name: String,
    pub alias: Option<String>,
    pub shortcut: Option<String>,
    #[serde(default = "default_audio_kind")]
    pub kind: String,
    #[serde(default)]
    pub stale: bool,
}

fn default_audio_kind() -> String {
    "input".to_string()
}

impl Default for AudioInputConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            alias: None,
            shortcut: None,
            kind: default_audio_kind(),
            stale: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct KeymapConfig {
    pub quit: Vec<String>,
    pub command_palette: Vec<String>,
    pub reload_config: Vec<String>,
    pub dump_config: Vec<String>,
}

impl Default for KeymapConfig {
    fn default() -> Self {
        Self {
            quit: vec!["q".to_string(), "ctrl+c".to_string()],
            command_palette: vec!["/".to_string(), ":".to_string()],
            reload_config: vec!["r".to_string()],
            dump_config: vec!["D".to_string()],
        }
    }
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advanced_ui_is_enabled_by_default() {
        assert!(Config::default().ui.advanced_ui);
        let config: Config = serde_yaml::from_str("version: 1\nui: {}\n").unwrap();
        assert!(config.ui.advanced_ui);
    }

    #[test]
    fn advanced_ui_can_be_disabled_from_yaml() {
        let config: Config =
            serde_yaml::from_str("version: 1\nui:\n  advanced_ui: false\n").unwrap();
        assert!(!config.ui.advanced_ui);
        assert!(config.ui.show_icons);
    }

    /// Scene profiles were added without bumping `version`, so a config
    /// written before they existed has to keep loading untouched.
    #[test]
    fn a_config_without_scene_profiles_still_loads() {
        let config: Config = serde_yaml::from_str("version: 1\n").unwrap();
        assert!(config.scene_profiles.is_empty());
        assert!(config.active_scene_profile.is_none());
    }

    #[test]
    fn scene_profiles_round_trip_through_yaml() {
        let yaml = "version: 1\nscene_profiles:\n  - name: streaming\n    hidden:\n      - Utility BG\nactive_scene_profile: streaming\n";
        let config: Config = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(config.scene_profiles.len(), 1);
        assert_eq!(config.scene_profiles[0].name, "streaming");
        assert_eq!(config.scene_profiles[0].hidden, vec!["Utility BG"]);

        let written = serde_yaml::to_string(&config).unwrap();
        let reloaded: Config = serde_yaml::from_str(&written).unwrap();
        assert_eq!(reloaded.scene_profiles, config.scene_profiles);
        assert_eq!(reloaded.active_scene_profile, config.active_scene_profile);
    }

    fn config_with_profiles(active: Option<&str>) -> Config {
        Config {
            scenes: vec![
                SceneConfig {
                    name: "Main".to_string(),
                    ..Default::default()
                },
                SceneConfig {
                    name: "Utility BG".to_string(),
                    hidden: true,
                    ..Default::default()
                },
            ],
            scene_profiles: vec![SceneProfileConfig {
                name: "Streaming".to_string(),
                hidden: vec!["Main".to_string()],
            }],
            active_scene_profile: active.map(str::to_string),
            ..Config::default()
        }
    }

    #[test]
    fn the_active_scene_profile_is_found_case_insensitively() {
        let config = config_with_profiles(Some(" STREAMING "));
        assert_eq!(
            config.active_scene_profile().map(|p| p.name.as_str()),
            Some("Streaming")
        );
    }

    #[test]
    fn scene_visibility_uses_the_active_profile_instead_of_the_flags() {
        let visibility = config_with_profiles(Some("streaming")).scene_visibility();
        assert!(visibility.is_hidden("Main"));
        assert!(!visibility.is_hidden("Utility BG"));
    }

    #[test]
    fn scene_visibility_falls_back_to_the_flags_without_a_profile() {
        for active in [None, Some("no such profile")] {
            let visibility = config_with_profiles(active).scene_visibility();
            assert!(visibility.is_hidden("Utility BG"), "active: {active:?}");
            assert!(!visibility.is_hidden("Main"), "active: {active:?}");
        }
    }

    #[test]
    fn connection_config_debug_redacts_password() {
        let cfg = ConnectionConfig {
            password: Some("supersecret".to_string()),
            ..ConnectionConfig::default()
        };
        let debug = format!("{cfg:?}");
        assert!(
            !debug.contains("supersecret"),
            "debug must not leak password: {debug}"
        );
        assert!(debug.contains("<redacted>"), "debug should show <redacted>");
    }

    #[test]
    fn connection_config_debug_shows_none_when_no_password() {
        let cfg = ConnectionConfig::default();
        let debug = format!("{cfg:?}");
        assert!(debug.contains("None"), "no password should show None");
    }
}
