//! The built-in themes, in picker order.

use ratatui::style::Color;

use super::palette::Theme;

pub(super) const CLAUDE: Theme = theme! { "claude", "Claude"; 0x1B1916, 0xD97757, 0xE8C59E, 0xECE8E1, 0x8A867D, 0x4A4640, 0xD97757, 0x87B37B, 0xE0B44C, 0xE06C5F, 0x7BA9C7, 0xD97757, 0x1B1916 };

pub(super) const CODEX: Theme = theme! { "codex", "Codex"; 0x0A1412, 0x37E0B0, 0x8AB4FF, 0xE3E8E6, 0x6B7674, 0x2A3331, 0x37E0B0, 0x37E0B0, 0xF2C94C, 0xF25F5F, 0x8AB4FF, 0x37E0B0, 0x0A1412 };

pub(super) const BTOP: Theme = theme! { "btop", "Btop"; 0x0A140A, 0x6AE05A, 0xF0E050, 0xD4E6D4, 0x5A6A5A, 0x304030, 0x6AE05A, 0x6AE05A, 0xF0E050, 0xE05050, 0x50C0E0, 0x6AE05A, 0x0A140A };

pub(super) const NORD: Theme = theme! { "nord", "Nord"; 0x2E3440, 0x88C0D0, 0x81A1C1, 0xE5E9F0, 0x616E88, 0x3B4252, 0x88C0D0, 0xA3BE8C, 0xEBCB8B, 0xBF616A, 0x81A1C1, 0x88C0D0, 0x2E3440 };

pub(super) const DRACULA: Theme = theme! { "dracula", "Dracula"; 0x282A36, 0xBD93F9, 0xFF79C6, 0xF8F8F2, 0x6272A4, 0x3A3D52, 0xBD93F9, 0x50FA7B, 0xF1FA8C, 0xFF5555, 0x8BE9FD, 0xBD93F9, 0x1E1F29 };

pub(super) const MONO: Theme = Theme {
    id: "mono",
    label: "Mono (TTY-safe)",
    // Reset (not a fixed color) so this theme never overrides the user's
    // own terminal background — that's the point of a "TTY-safe" theme.
    bg: Color::Reset,
    accent: Color::White,
    accent_alt: Color::Gray,
    fg: Color::White,
    muted: Color::DarkGray,
    border: Color::DarkGray,
    border_focus: Color::White,
    success: Color::Green,
    warning: Color::Yellow,
    danger: Color::Red,
    info: Color::Cyan,
    highlight_bg: Color::White,
    highlight_fg: Color::Black,
};

pub(super) const GRUVBOX: Theme = theme! { "gruvbox", "Gruvbox"; 0x282828, 0xFE8019, 0xD3869B, 0xEBDBB2, 0x928374, 0x3C3836, 0xFE8019, 0xB8BB26, 0xFABD2F, 0xFB4934, 0x83A598, 0xFE8019, 0x282828 };

pub(super) const SOLARIZED_DARK: Theme = theme! { "solarized-dark", "Solarized Dark"; 0x002B36, 0x268BD2, 0x2AA198, 0x93A1A1, 0x586E75, 0x073642, 0x268BD2, 0x859900, 0xB58900, 0xDC322F, 0x2AA198, 0x268BD2, 0x002B36 };

pub(super) const MONOKAI: Theme = theme! { "monokai", "Monokai"; 0x272822, 0xA6E22E, 0xAE81FF, 0xF8F8F2, 0x75715E, 0x3E3D32, 0xA6E22E, 0xA6E22E, 0xE6DB74, 0xF92672, 0x66D9EF, 0xA6E22E, 0x272822 };

pub(super) const ONE_DARK: Theme = theme! { "one-dark", "One Dark"; 0x282C34, 0x61AFEF, 0xC678DD, 0xABB2BF, 0x5C6370, 0x3E4451, 0x61AFEF, 0x98C379, 0xE5C07B, 0xE06C75, 0x56B6C2, 0x61AFEF, 0x282C34 };

pub(super) const TOKYO_NIGHT: Theme = theme! { "tokyo-night", "Tokyo Night"; 0x1A1B26, 0x7AA2F7, 0xBB9AF7, 0xC0CAF5, 0x565F89, 0x24283B, 0x7AA2F7, 0x9ECE6A, 0xE0AF68, 0xF7768E, 0x7DCFFF, 0x7AA2F7, 0x1A1B26 };

pub(super) const CATPPUCCIN_MOCHA: Theme = theme! { "catppuccin-mocha", "Catppuccin Mocha"; 0x1E1E2E, 0xCBA6F7, 0x89B4FA, 0xCDD6F4, 0xA6ADC8, 0x313244, 0xCBA6F7, 0xA6E3A1, 0xF9E2AF, 0xF38BA8, 0x89DCEB, 0xCBA6F7, 0x1E1E2E };

pub(super) const ROSE_PINE: Theme = theme! { "rose-pine", "Rose Pine"; 0x191724, 0xC4A7E7, 0xEBBCBA, 0xE0DEF4, 0x6E6A86, 0x26233A, 0xC4A7E7, 0x9CCFD8, 0xF6C177, 0xEB6F92, 0x9CCFD8, 0xC4A7E7, 0x191724 };

pub(super) const KANAGAWA_WAVE: Theme = theme! { "kanagawa-wave", "Kanagawa Wave"; 0x1F1F28, 0x7E9CD8, 0x957FB8, 0xDCD7BA, 0x727169, 0x2A2A37, 0x7E9CD8, 0x98BB6C, 0xE6C384, 0xE82424, 0x7FB4CA, 0x7E9CD8, 0x1F1F28 };

pub(super) const EVERFOREST_DARK: Theme = theme! { "everforest-dark", "Everforest Dark"; 0x2D353B, 0xA7C080, 0xD699B6, 0xD3C6AA, 0x859289, 0x475258, 0xA7C080, 0xA7C080, 0xDBBC7F, 0xE67E80, 0x7FBBB3, 0xA7C080, 0x2D353B };

pub(super) const AYU_MIRAGE: Theme = theme! { "ayu-mirage", "Ayu Mirage"; 0x1F2430, 0xFFB454, 0xD2A6FF, 0xCBCCC6, 0x707A8C, 0x343D46, 0xFFB454, 0xBAE67E, 0xFFD580, 0xF28779, 0x5CCFE6, 0xFFB454, 0x1F2430 };

pub(super) const GITHUB_DARK: Theme = theme! { "github-dark", "GitHub Dark"; 0x0D1117, 0x58A6FF, 0xBC8CFF, 0xC9D1D9, 0x8B949E, 0x30363D, 0x58A6FF, 0x3FB950, 0xD29922, 0xF85149, 0x58A6FF, 0x58A6FF, 0x0D1117 };

pub(super) const SOLARIZED_LIGHT: Theme = theme! { "solarized-light", "Solarized Light"; 0xFDF6E3, 0x268BD2, 0x2AA198, 0x657B83, 0x93A1A1, 0xEEE8D5, 0x268BD2, 0x859900, 0xB58900, 0xDC322F, 0x2AA198, 0x268BD2, 0xFDF6E3 };

pub(super) const CATPPUCCIN_LATTE: Theme = theme! { "catppuccin-latte", "Catppuccin Latte"; 0xEFF1F5, 0x8839EF, 0x1E66F5, 0x4C4F69, 0x9CA0B0, 0xCCD0DA, 0x8839EF, 0x40A02B, 0xDF8E1D, 0xD20F39, 0x04A5E5, 0x8839EF, 0xEFF1F5 };

pub(super) const GITHUB_LIGHT: Theme = theme! { "github-light", "GitHub Light"; 0xFFFFFF, 0x0969DA, 0x8250DF, 0x1F2328, 0x656D76, 0xD0D7DE, 0x0969DA, 0x1A7F37, 0x9A6700, 0xCF222E, 0x0969DA, 0x0969DA, 0xFFFFFF };

pub(super) const ROSE_PINE_DAWN: Theme = theme! { "rose-pine-dawn", "Rose Pine Dawn"; 0xFAF4ED, 0xD7827E, 0x907AA9, 0x575279, 0x9893A5, 0xF2E9E1, 0xD7827E, 0x56949F, 0xEA9D34, 0xB4637A, 0x286983, 0xD7827E, 0xFAF4ED };

pub(super) const NIGHT_OWL: Theme = theme! { "night-owl", "Night Owl"; 0x011627, 0x82AAFF, 0xC792EA, 0xD6DEEB, 0x637777, 0x1D3B53, 0x82AAFF, 0x22DA6E, 0xECC48D, 0xEF5350, 0x21C7A8, 0x82AAFF, 0x011627 };

pub(super) const MATERIAL_OCEAN: Theme = theme! { "material-ocean", "Material Ocean"; 0x0F111A, 0x84FFFF, 0xC792EA, 0x8F93A2, 0x464B5D, 0x1A1C25, 0x84FFFF, 0xC3E88D, 0xFFCB6B, 0xF07178, 0x89DDFF, 0x84FFFF, 0x0F111A };

pub(super) const HORIZON: Theme = theme! { "horizon", "Horizon"; 0x1C1E26, 0xE95678, 0xB877DB, 0xD5D8DA, 0x6C6F93, 0x2E303E, 0xE95678, 0x29D398, 0xFAB795, 0xEC6A88, 0x26BBD9, 0xE95678, 0x1C1E26 };

pub(super) const ICEBERG: Theme = theme! { "iceberg", "Iceberg"; 0x161821, 0x84A0C6, 0xA093C7, 0xC6C8D1, 0x6B7089, 0x2E313F, 0x84A0C6, 0xB4BE82, 0xE2A478, 0xE27878, 0x89B8C2, 0x84A0C6, 0x161821 };

pub(super) const MOONFLY: Theme = theme! { "moonfly", "Moonfly"; 0x080808, 0x80A0FF, 0xCF87E8, 0xBDBDBD, 0x808080, 0x323437, 0x80A0FF, 0x8CC85F, 0xE3C78A, 0xFF5189, 0x79DAC8, 0x80A0FF, 0x080808 };

pub(super) const SYNTHWAVE_84: Theme = theme! { "synthwave-84", "Synthwave '84"; 0x262335, 0xFF7EDB, 0x36F9F6, 0xFFFFFF, 0x848BBD, 0x495495, 0xFF7EDB, 0x72F1B8, 0xFEDE5D, 0xFE4450, 0x03EDF9, 0xFF7EDB, 0x262335 };

pub(super) const MATRIX: Theme = theme! { "matrix", "Matrix"; 0x050B05, 0x00FF41, 0x00CC33, 0xD8FFD8, 0x397D39, 0x0F3D0F, 0x00FF41, 0x00FF41, 0xCFFF04, 0xFF3B30, 0x39FF14, 0x00FF41, 0x050B05 };

pub(super) const ZENBURN: Theme = theme! { "zenburn", "Zenburn"; 0x3F3F3F, 0xDCA3A3, 0x8CD0D3, 0xDCDCCC, 0x7F9F7F, 0x5F5F5F, 0xDCA3A3, 0x7F9F7F, 0xF0DFAF, 0xCC9393, 0x8CD0D3, 0xDCA3A3, 0x3F3F3F };

pub const ALL: &[Theme] = &[
    CLAUDE,
    CODEX,
    BTOP,
    NORD,
    DRACULA,
    GRUVBOX,
    SOLARIZED_DARK,
    MONOKAI,
    ONE_DARK,
    TOKYO_NIGHT,
    CATPPUCCIN_MOCHA,
    ROSE_PINE,
    KANAGAWA_WAVE,
    EVERFOREST_DARK,
    AYU_MIRAGE,
    GITHUB_DARK,
    SOLARIZED_LIGHT,
    CATPPUCCIN_LATTE,
    GITHUB_LIGHT,
    ROSE_PINE_DAWN,
    NIGHT_OWL,
    MATERIAL_OCEAN,
    HORIZON,
    ICEBERG,
    MOONFLY,
    SYNTHWAVE_84,
    MATRIX,
    ZENBURN,
    MONO,
];

/// Theme at `index` in [`ALL`], clamped to the last entry for anything past
/// the end — a cursor cannot pick a theme that does not exist.
pub fn at(index: usize) -> Theme {
    ALL[index.min(ALL.len() - 1)]
}

/// The `ui.theme` id that selects the user-supplied `ui.custom_theme` palette.
pub const CUSTOM_ID: &str = "custom";

/// The `ui.theme` id of the TTY-safe monochrome palette.
pub const MONO_ID: &str = "mono";
