//! Color themes for the TUI, selectable via `ui.theme` in config or the
//! in-app settings view (styled after btop's theme switcher).

use ratatui::style::{Color, Modifier, Style};
use rust_i18n::t;

use crate::config::model::CustomThemeConfig;
use crate::tui::color;

/// How much of the highlight color is mixed into the panel background for the
/// selected row. Low enough that the row still reads as part of the list, high
/// enough to locate the cursor at a glance on every built-in palette.
const SELECTION_TINT_FOCUSED: f32 = 0.32;

/// The same tint for a list whose panel does not hold focus — present so the
/// cursor position is not lost when you tab away, but faint enough that only
/// the focused panel draws the eye.
const SELECTION_TINT_UNFOCUSED: f32 = 0.12;

/// How much of the foreground is mixed into the background to produce the
/// panel surface — enough that a panel reads as a card sitting on the
/// backdrop, little enough that text contrast inside it is unchanged.
const SURFACE_MIX: f32 = 0.045;

/// The stronger lift for overlays (dialogs, popovers), which must read as
/// floating *above* the panels they cover.
const SURFACE_HI_MIX: f32 = 0.10;

/// How much of the foreground is mixed into the background for the empty end
/// of a meter — visible as a track the fill is measured against, never
/// mistakable for fill itself.
const TRACK_MIX: f32 = 0.16;

/// Badge text flips between a near-black and a near-white neutral at this
/// luminance (0-255 scale), so a pill stays readable whatever hue a theme
/// picks for it.
const ON_COLOR_LUMA_THRESHOLD: f32 = 145.0;

/// WCAG AA contrast for body text, the floor for [`Theme::muted_text`].
const MUTED_TEXT_MIN_CONTRAST: f64 = 4.5;

mod palette;

pub use palette::Theme;

/// One line per built-in RGB theme: id, label, then the palette colors as
/// packed `0xRRGGBB` literals in [`Theme`] field order (bg, accent,
/// accent_alt, fg, muted, border, border_focus, success, warning, danger,
/// info, highlight_bg, highlight_fg). Themes built from named terminal colors
/// instead of RGB (like `MONO`) stay plain struct literals.
macro_rules! theme {
    ($id:literal, $label:literal;
     $bg:literal, $accent:literal, $accent_alt:literal, $fg:literal, $muted:literal,
     $border:literal, $border_focus:literal, $success:literal, $warning:literal,
     $danger:literal, $info:literal, $highlight_bg:literal, $highlight_fg:literal $(,)?) => {
        Theme {
            id: $id,
            label: $label,
            bg: rgb!($bg),
            accent: rgb!($accent),
            accent_alt: rgb!($accent_alt),
            fg: rgb!($fg),
            muted: rgb!($muted),
            border: rgb!($border),
            border_focus: rgb!($border_focus),
            success: rgb!($success),
            warning: rgb!($warning),
            danger: rgb!($danger),
            info: rgb!($info),
            highlight_bg: rgb!($highlight_bg),
            highlight_fg: rgb!($highlight_fg),
        }
    };
}

/// A packed `0xRRGGBB` literal as a truecolor `Color`, split into channels at
/// compile time.
macro_rules! rgb {
    ($hex:literal) => {
        Color::Rgb(
            (($hex >> 16) & 0xFF) as u8,
            (($hex >> 8) & 0xFF) as u8,
            ($hex & 0xFF) as u8,
        )
    };
}

mod catalog;

use catalog::CLAUDE;
pub use catalog::{ALL, CUSTOM_ID, MONO_ID, at};

/// Parse a `"#RRGGBB"` or `"RRGGBB"` hex string into a truecolor `Color`.
/// Returns `None` for anything else (wrong length, non-hex digits, etc.)
/// rather than erroring, since a bad custom color should degrade to the
/// default rather than crash the TUI.
pub fn parse_hex(s: &str) -> Option<Color> {
    let s = s.strip_prefix('#').unwrap_or(s);
    // Checked before slicing: byte offsets 2 and 4 are only char boundaries
    // when every byte is ASCII.
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color::Rgb(r, g, b))
}

impl Theme {
    pub fn default_theme() -> Theme {
        CLAUDE
    }

    /// The built-in theme `id` names (case-insensitive; `default` is the
    /// legacy name of the default theme), or `None` for an unknown id.
    pub fn by_id(id: &str) -> Option<Theme> {
        if id.eq_ignore_ascii_case("default") {
            return Some(Theme::default_theme());
        }
        ALL.iter().find(|t| t.id.eq_ignore_ascii_case(id)).copied()
    }

    /// Resolve the configured theme, honoring the reserved [`CUSTOM_ID`]
    /// which builds a one-off theme from `custom` instead of looking it up
    /// in [`ALL`].
    pub fn resolve(id: &str, custom: Option<&CustomThemeConfig>) -> Theme {
        if id.eq_ignore_ascii_case(CUSTOM_ID) {
            let fallback = CustomThemeConfig::default();
            Theme::from_custom_spec(custom.unwrap_or(&fallback))
        } else {
            // Drawing with the default beats refusing to start; the TUI says
            // so in its log pane (`TuiOptions::unknown_theme`).
            Theme::by_id(id).unwrap_or_else(Theme::default_theme)
        }
    }

    /// Build a one-off theme from the on-disk `ui.custom_theme` palette. Every
    /// field is an optional `"#RRGGBB"` (or `"RRGGBB"`) hex string; unset or
    /// unparseable fields fall back to the corresponding
    /// [`Theme::default_theme`] color, so a partial override (e.g. just
    /// `accent`) still produces a usable theme.
    pub fn from_custom_spec(spec: &CustomThemeConfig) -> Theme {
        let base = Theme::default_theme();
        let pick = |value: &Option<String>, fallback: Color| {
            value.as_deref().and_then(parse_hex).unwrap_or(fallback)
        };
        Theme {
            id: CUSTOM_ID,
            label: "Custom",
            bg: pick(&spec.bg, base.bg),
            accent: pick(&spec.accent, base.accent),
            accent_alt: pick(&spec.accent_alt, base.accent_alt),
            fg: pick(&spec.fg, base.fg),
            muted: pick(&spec.muted, base.muted),
            border: pick(&spec.border, base.border),
            border_focus: pick(&spec.border_focus, base.border_focus),
            success: pick(&spec.success, base.success),
            warning: pick(&spec.warning, base.warning),
            danger: pick(&spec.danger, base.danger),
            info: pick(&spec.info, base.info),
            highlight_bg: pick(&spec.highlight_bg, base.highlight_bg),
            highlight_fg: pick(&spec.highlight_fg, base.highlight_fg),
        }
    }

    /// The theme's name as shown to the user.
    ///
    /// Most themes are named after the palette they copy (Nord, Dracula,
    /// Gruvbox); those are proper nouns and stay as they are in every locale.
    /// The two that are descriptions rather than names — the TTY-safe mono
    /// theme and the user's own custom palette — are translated.
    pub fn display_label(&self) -> std::borrow::Cow<'static, str> {
        match self.id {
            MONO_ID => std::borrow::Cow::Owned(t!("tui.theme.mono").into_owned()),
            CUSTOM_ID => std::borrow::Cow::Owned(t!("tui.theme.custom").into_owned()),
            _ => std::borrow::Cow::Borrowed(self.label),
        }
    }

    /// Position in [`ALL`], or `None` for a theme that is not built in (the
    /// custom one).
    pub fn index(self) -> Option<usize> {
        ALL.iter().position(|t| t.id == self.id)
    }

    /// Secondary text (hints, placeholders, captions) that stays readable:
    /// `muted`, moved toward black on a light fill or white on a dark one
    /// until it reaches WCAG AA 4.5:1 contrast on the panel fill. Several
    /// palettes' own `muted` (and solarized-light's `fg`) fall short of that.
    pub fn muted_text(self) -> Color {
        let surface = self.surface();
        let toward = match color::luminance(surface) {
            Some(light) if light > 0.5 => Color::Rgb(0, 0, 0),
            _ => Color::Rgb(255, 255, 255),
        };
        color::with_min_contrast(self.muted, toward, surface, MUTED_TEXT_MIN_CONTRAST)
    }

    /// Panel interior fill: the background lifted a few percent toward the
    /// foreground, so panels read as cards on the backdrop. `Color::Reset`
    /// stays `Reset` — the mono theme deliberately never paints a fill.
    pub fn surface(self) -> Color {
        self.lift(SURFACE_MIX)
    }

    /// Raised overlay fill, for dialogs and popovers floating above panels.
    pub fn surface_hi(self) -> Color {
        self.lift(SURFACE_HI_MIX)
    }

    /// The empty end of a meter: visible as a track, never as fill.
    /// Falls back to the border color when there is nothing to blend
    /// (named terminal colors), since `Reset` would render as the terminal's
    /// default foreground instead of a track.
    pub fn track(self) -> Color {
        match self.lift(TRACK_MIX) {
            Color::Reset => self.border,
            color => color,
        }
    }

    /// `color` dimmed `amount` of the way toward the background — the fade
    /// used for idle or secondary readouts of a hue that is also shown lit.
    pub fn fade(self, color: Color, amount: f32) -> Color {
        color::blend(color, self.bg, amount)
    }

    /// A point along the theme's signature gradient, accent → secondary
    /// accent. `t` of 0.0 is the pure accent, 1.0 the pure alt.
    pub fn gradient(self, t: f32) -> Color {
        color::blend(self.accent, self.accent_alt, t)
    }

    /// Readable text on top of a `badge`-colored pill, picked by luminance:
    /// near-black on bright hues, near-white on dark ones. Non-RGB badges
    /// (named terminal colors) fall back to the theme's highlight text.
    pub fn on_color(self, badge: Color) -> Color {
        match badge {
            Color::Rgb(r, g, b) => {
                let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
                if luma > ON_COLOR_LUMA_THRESHOLD {
                    Color::Rgb(0x14, 0x12, 0x18)
                } else {
                    Color::Rgb(0xF6, 0xF3, 0xEE)
                }
            }
            _ => self.highlight_fg,
        }
    }

    /// The background lifted `amount` toward the foreground; `Reset` and
    /// other channel-less colors stay untouched.
    fn lift(self, amount: f32) -> Color {
        match (self.bg, self.fg) {
            (Color::Rgb(..), Color::Rgb(..)) => color::blend(self.bg, self.fg, amount),
            _ => self.bg,
        }
    }

    /// Row style for the selected entry of a dashboard list.
    ///
    /// Terminals have no alpha channel, so "semi-transparent" is approximated
    /// by mixing the theme's highlight color into its own background: the
    /// selected row reads as a tint of the panel rather than a solid bar
    /// stamped over it. Because the style sets only a background, the row's
    /// spans keep their own colors (scene markers, aliases, shortcuts) instead
    /// of being flattened to one foreground — which is what makes it look
    /// translucent rather than painted over.
    ///
    /// Every theme derives its own tint from its own palette, so this stays
    /// correct for the built-ins and for user-defined custom themes alike.
    pub fn selection_style(self, focused: bool) -> Style {
        let modifier = if focused {
            Modifier::BOLD
        } else {
            Modifier::DIM
        };
        let tint = if focused {
            SELECTION_TINT_FOCUSED
        } else {
            SELECTION_TINT_UNFOCUSED
        };

        match (self.bg, self.highlight_bg) {
            (Color::Rgb(..), Color::Rgb(..)) => Style::default()
                .bg(color::blend(self.bg, self.highlight_bg, tint))
                .add_modifier(modifier),
            // Named terminal colors have no channels to mix, and `mono` uses
            // `Color::Reset` for its background precisely so it inherits the
            // user's terminal. There is nothing to blend against, so fall back
            // to dimming: still softer than the old solid bar, and it survives
            // on a 16-color TTY.
            _ if focused => Style::default()
                .bg(self.highlight_bg)
                .fg(self.highlight_fg)
                .add_modifier(Modifier::DIM),
            _ => Style::default().add_modifier(Modifier::DIM),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::catalog::*;
    use super::*;

    /// Brand palettes keep their own name in every locale; the two themes
    /// whose "name" is really a description go through the locale files.
    #[test]
    fn display_label_translates_only_the_descriptive_names() {
        assert_eq!(Theme::by_id("nord").unwrap().display_label(), "Nord");
        assert_eq!(
            Theme::by_id(MONO_ID).unwrap().display_label(),
            "Mono (TTY-safe)"
        );
        assert_eq!(
            Theme::from_custom_spec(&CustomThemeConfig::default()).display_label(),
            "Custom"
        );
    }

    #[test]
    fn by_id_answers_none_for_an_unknown_name() {
        assert_eq!(Theme::by_id("does-not-exist"), None);
    }

    #[test]
    fn by_id_is_case_insensitive() {
        assert_eq!(Theme::by_id("BTOP").unwrap().id, "btop");
        assert_eq!(Theme::by_id("Nord").unwrap().id, "nord");
        assert_eq!(Theme::by_id("Kanagawa-Wave").unwrap().id, "kanagawa-wave");
    }

    #[test]
    fn light_themes_use_dark_text_on_light_backgrounds() {
        assert_eq!(SOLARIZED_LIGHT.highlight_fg, SOLARIZED_LIGHT.bg);
        assert_eq!(CATPPUCCIN_LATTE.highlight_fg, CATPPUCCIN_LATTE.bg);
        assert_eq!(GITHUB_LIGHT.highlight_fg, GITHUB_LIGHT.bg);
        assert_eq!(ROSE_PINE_DAWN.highlight_fg, ROSE_PINE_DAWN.bg);
        assert_ne!(SOLARIZED_LIGHT.fg, SOLARIZED_LIGHT.bg);
        assert_ne!(CATPPUCCIN_LATTE.fg, CATPPUCCIN_LATTE.bg);
        assert_ne!(GITHUB_LIGHT.fg, GITHUB_LIGHT.bg);
        assert_ne!(ROSE_PINE_DAWN.fg, ROSE_PINE_DAWN.bg);
    }

    #[test]
    fn all_themes_have_unique_ids() {
        let mut ids: Vec<&str> = ALL.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ALL.len());
    }

    #[test]
    fn index_matches_position_in_all() {
        for (i, theme) in ALL.iter().enumerate() {
            assert_eq!(theme.index(), Some(i));
        }
    }

    #[test]
    fn by_id_treats_legacy_default_as_claude() {
        assert_eq!(Theme::by_id("default"), Some(CLAUDE));
    }

    #[test]
    fn parse_hex_accepts_with_and_without_hash() {
        assert_eq!(parse_hex("#ff0080"), Some(Color::Rgb(0xff, 0x00, 0x80)));
        assert_eq!(parse_hex("ff0080"), Some(Color::Rgb(0xff, 0x00, 0x80)));
    }

    /// Six bytes that are not six ASCII hex digits must not reach the slicing,
    /// which would panic on a char boundary; `ui.custom_theme` is user input.
    #[test]
    fn parse_hex_rejects_non_ascii_input_without_panicking() {
        for input in ["aébcd", "#ééé", "🎨🎨", "#ab🎨", "ffff\u{a0}"] {
            assert_eq!(parse_hex(input), None, "{input:?}");
        }
    }

    #[test]
    fn parse_hex_rejects_malformed_input() {
        assert_eq!(parse_hex("#fff"), None);
        assert_eq!(parse_hex("not-a-color"), None);
        assert_eq!(parse_hex(""), None);
    }

    #[test]
    fn from_custom_spec_uses_overrides_and_falls_back_for_unset_fields() {
        let spec = CustomThemeConfig {
            accent: Some("#112233".to_string()),
            ..Default::default()
        };
        let theme = Theme::from_custom_spec(&spec);
        assert_eq!(theme.id, CUSTOM_ID);
        assert_eq!(theme.accent, Color::Rgb(0x11, 0x22, 0x33));
        assert_eq!(theme.fg, Theme::default_theme().fg);
    }

    #[test]
    fn resolve_dispatches_custom_id_to_custom_spec() {
        let spec = CustomThemeConfig {
            accent: Some("#abcdef".to_string()),
            ..Default::default()
        };
        let theme = Theme::resolve("custom", Some(&spec));
        assert_eq!(theme.id, CUSTOM_ID);
        assert_eq!(theme.accent, Color::Rgb(0xab, 0xcd, 0xef));

        let named = Theme::resolve("nord", Some(&spec));
        assert_eq!(named.id, "nord");
    }

    #[test]
    fn resolve_custom_without_spec_falls_back_to_default_colors() {
        let theme = Theme::resolve("custom", None);
        assert_eq!(theme.id, CUSTOM_ID);
        assert_eq!(theme.accent, Theme::default_theme().accent);
    }

    #[test]
    fn mono_theme_does_not_override_terminal_background() {
        assert_eq!(MONO.bg, Color::Reset);
    }

    #[test]
    fn from_custom_spec_overrides_background() {
        let spec = CustomThemeConfig {
            bg: Some("#101010".to_string()),
            ..Default::default()
        };
        let theme = Theme::from_custom_spec(&spec);
        assert_eq!(theme.bg, Color::Rgb(0x10, 0x10, 0x10));
    }

    #[test]
    fn from_custom_spec_falls_back_to_default_background() {
        let theme = Theme::from_custom_spec(&CustomThemeConfig::default());
        assert_eq!(theme.bg, Theme::default_theme().bg);
    }

    fn channels(color: Color) -> (i32, i32, i32) {
        match color {
            Color::Rgb(r, g, b) => (r as i32, g as i32, b as i32),
            other => panic!("expected an RGB color, got {other:?}"),
        }
    }

    /// Largest per-channel distance between two colors.
    fn distance(a: Color, b: Color) -> i32 {
        let (ar, ag, ab) = channels(a);
        let (br, bg, bb) = channels(b);
        (ar - br).abs().max((ag - bg).abs()).max((ab - bb).abs())
    }

    #[test]
    fn selection_sets_only_a_background_so_row_colors_survive() {
        // This is what makes the selection read as translucent: leaving `fg`
        // unset means ratatui does not flatten the row's spans (scene marker,
        // alias, shortcut) to a single foreground.
        let style = Theme::default_theme().selection_style(true);
        assert!(style.bg.is_some(), "selection needs a background tint");
        assert_eq!(
            style.fg, None,
            "setting a foreground would repaint every span in the row"
        );
    }

    #[test]
    fn every_rgb_theme_tints_its_selection_between_background_and_highlight() {
        for theme in ALL.iter().filter(|t| !matches!(t.bg, Color::Reset)) {
            let selection = theme
                .selection_style(true)
                .bg
                .unwrap_or_else(|| panic!("{} has no selection tint", theme.id));

            // A real blend: neither the flat background nor the solid
            // highlight bar it replaces.
            assert_ne!(
                selection, theme.bg,
                "{} selection is invisible against its background",
                theme.id
            );
            assert_ne!(
                selection, theme.highlight_bg,
                "{} selection is still the solid highlight",
                theme.id
            );

            // Each channel lands between the two endpoints.
            let (sr, sg, sb) = channels(selection);
            let (br, bg, bb) = channels(theme.bg);
            let (hr, hg, hb) = channels(theme.highlight_bg);
            for (s, b, h) in [(sr, br, hr), (sg, bg, hg), (sb, bb, hb)] {
                assert!(
                    s >= b.min(h) && s <= b.max(h),
                    "{} selection channel {s} is outside [{b}, {h}]",
                    theme.id
                );
            }
        }
    }

    #[test]
    fn every_rgb_theme_keeps_its_selection_visible_but_not_shouting() {
        // Guards both failure modes at once: a tint too faint to locate the
        // cursor, and one so strong it is the old solid bar by another name.
        for theme in ALL.iter().filter(|t| !matches!(t.bg, Color::Reset)) {
            let selection = theme.selection_style(true).bg.unwrap();
            let from_bg = distance(selection, theme.bg);
            let from_highlight = distance(selection, theme.highlight_bg);
            assert!(
                from_bg >= 12,
                "{} selection is only {from_bg} from its background — too faint to see",
                theme.id
            );
            assert!(
                from_highlight > from_bg,
                "{} selection sits closer to the solid highlight than to the panel",
                theme.id
            );
        }
    }

    #[test]
    fn unfocused_selection_is_fainter_than_focused() {
        for theme in ALL.iter().filter(|t| !matches!(t.bg, Color::Reset)) {
            let focused = theme.selection_style(true).bg.unwrap();
            let unfocused = theme.selection_style(false).bg.unwrap();
            assert!(
                distance(unfocused, theme.bg) < distance(focused, theme.bg),
                "{} does not fade its selection when the panel loses focus",
                theme.id
            );
        }
    }

    #[test]
    fn focused_and_unfocused_selections_are_dimmed_or_bold_respectively() {
        let theme = Theme::default_theme();
        assert!(
            theme
                .selection_style(true)
                .add_modifier
                .contains(Modifier::BOLD)
        );
        assert!(
            theme
                .selection_style(false)
                .add_modifier
                .contains(Modifier::DIM)
        );
    }

    #[test]
    fn mono_theme_dims_instead_of_blending() {
        // `Color::Reset` has no channels to mix, so the TTY-safe theme falls
        // back to dimming rather than producing an invisible selection.
        let focused = MONO.selection_style(true);
        assert_eq!(focused.bg, Some(MONO.highlight_bg));
        assert!(focused.add_modifier.contains(Modifier::DIM));

        let unfocused = MONO.selection_style(false);
        assert_eq!(unfocused.bg, None);
        assert!(unfocused.add_modifier.contains(Modifier::DIM));
    }

    #[test]
    fn custom_themes_derive_a_tint_from_their_own_palette() {
        let theme = Theme::from_custom_spec(&CustomThemeConfig {
            bg: Some("#000000".to_string()),
            highlight_bg: Some("#ffffff".to_string()),
            ..Default::default()
        });
        let selection = theme.selection_style(true).bg.unwrap();
        // 32% of the way from black to white.
        assert_eq!(selection, Color::Rgb(82, 82, 82));
    }

    #[test]
    fn rgb_themes_lift_their_surfaces_off_the_background() {
        for theme in ALL.iter().filter(|t| !matches!(t.bg, Color::Reset)) {
            assert_ne!(
                theme.surface(),
                theme.bg,
                "{} surface must read against the backdrop",
                theme.id
            );
            assert_ne!(
                theme.surface_hi(),
                theme.surface(),
                "{} overlay fill must sit above the panel fill",
                theme.id
            );
        }
    }

    #[test]
    fn overlays_float_above_panels() {
        for theme in ALL.iter().filter(|t| !matches!(t.bg, Color::Reset)) {
            let panel = distance(theme.surface(), theme.bg);
            let overlay = distance(theme.surface_hi(), theme.bg);
            assert!(
                overlay > panel,
                "{} overlay fill is not higher than its panel fill",
                theme.id
            );
        }
    }

    #[test]
    fn mono_theme_paints_no_fills() {
        assert_eq!(MONO.surface(), Color::Reset);
        assert_eq!(MONO.surface_hi(), Color::Reset);
        // ...but its meter track must still be visible, so it borrows the
        // border color rather than the (invisible) lifted background.
        assert_eq!(MONO.track(), MONO.border);
    }

    #[test]
    fn on_color_picks_a_readable_neutral_for_both_extremes() {
        let theme = Theme::default_theme();
        let dark_text = theme.on_color(Color::Rgb(0xFF, 0xFF, 0xFF));
        let light_text = theme.on_color(Color::Rgb(0x00, 0x00, 0x10));
        // Dark text on the bright badge, light text on the dark one.
        assert!(channels(dark_text).0 < 80);
        assert!(channels(light_text).0 > 200);
    }

    #[test]
    fn gradient_runs_from_accent_to_accent_alt() {
        let theme = Theme::default_theme();
        assert_eq!(theme.gradient(0.0), theme.accent);
        assert_eq!(theme.gradient(1.0), theme.accent_alt);
    }

    /// Every built-in RGB theme's secondary text is readable on its panels.
    #[test]
    fn muted_text_meets_aa_contrast_on_every_theme() {
        for theme in ALL {
            if let Some(ratio) = color::contrast_ratio(theme.muted_text(), theme.surface()) {
                assert!(ratio >= 4.5, "{}: muted text contrast {ratio:.2}", theme.id);
            }
        }
    }
}
