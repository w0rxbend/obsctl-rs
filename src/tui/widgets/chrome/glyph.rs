//! Glyph policy: the rich glyph or its plain-ASCII stand-in, per the
//! appearance switches.

use ratatui::style::Style;
use ratatui::text::Span;
use rust_i18n::t;

use crate::tui::appearance::Appearance;

/// Pick between a box-drawing / chart / typography glyph and its plain-ASCII
/// stand-in, on `advanced_ui` alone.
///
/// The model has two separate switches. `show_icons` is about emoji and
/// pictograms — 🎬, ⚡, ✔ — which some terminals render at the wrong width or
/// not at all. `advanced_ui` is about whether the terminal can do Unicode
/// box drawing and shading at all. [`TuiModel::symbol`] is the twin of this
/// function for the first switch (it is gated on `rich_ui()`, meaning both
/// must be on); this one is for the second.
///
/// Widgets used to write the second decision out inline, thirty-five times,
/// and one of them reached for the wrong switch — so with icons off but
/// Unicode on, the status pane drew its big letters out of `#` while the
/// settings swatches and the stats bars beside it stayed `█`. Naming the
/// decision is what stops the two from being answered differently.
pub fn glyph(
    look: impl Into<Appearance>,
    advanced: &'static str,
    plain: &'static str,
) -> &'static str {
    let look: Appearance = look.into();
    if look.prefs.advanced_ui {
        advanced
    } else {
        plain
    }
}

/// [`glyph`] for a pair of *translation keys* rather than a pair of literal
/// glyphs: looks the chosen key up and hands back the translated text.
///
/// The rule this encodes is the one written down at `locales/en.yml:112-117`:
/// a key ending in `_ascii` is the plain-ASCII spelling of the key above it,
/// and which of the two a widget wants is a question about what the terminal
/// can draw — arrows, box drawing, typographic punctuation — so it is decided
/// on `advanced_ui`, not on whether the user asked for emoji. Only an inline
/// pictogram literal (`look.symbol("🎬", "S")`) is a `show_icons` question.
///
/// Writing `t!(glyph(look, a, b))` by hand worked, but it left the choice
/// looking interchangeable with `t!(look.symbol(a, b))`, which reads the
/// other switch — and the two spellings had already drifted apart across the
/// panels. Naming the lookup is what keeps every hint answering the same
/// question.
pub fn phrase(
    look: impl Into<Appearance>,
    advanced_key: &'static str,
    plain_key: &'static str,
) -> String {
    let look: Appearance = look.into();
    t!(glyph(look, advanced_key, plain_key)).to_string()
}

/// [`glyph`] for the call sites that build a string a character at a time,
/// such as the fill and empty cells of a bar.
pub fn glyph_char(look: impl Into<Appearance>, advanced: char, plain: char) -> char {
    let look: Appearance = look.into();
    if look.prefs.advanced_ui {
        advanced
    } else {
        plain
    }
}

/// The vertical rule drawn between two readouts sharing one row.
///
/// The live bar and the status pane each had their own copy, identical down
/// to the two spaces either side; one file changing its gutter would have
/// silently unaligned the two rows the user sees stacked on top of each
/// other.
pub fn separator(look: impl Into<Appearance>) -> Span<'static> {
    let look: Appearance = look.into();
    Span::styled(
        glyph(look, "  │  ", "  |  "),
        Style::default().fg(look.prefs.theme.border),
    )
}

/// Rewrite the typographic punctuation an ASCII-only terminal cannot show —
/// the ellipsis `…` and the em dash `—` — into plain equivalents, unless the
/// model is drawing the advanced UI.
///
/// Five messages used to be stored twice, once spelled with the typographic
/// character and once with the ASCII one, sitting in the two arms of an
/// `if`. That is two chances to fix a wording and only remember one of them,
/// and it had already produced five slightly different spellings of the same
/// idea. Writing the sentence once in its typographic form and passing it
/// through here keeps the pair in step — which is what `connection` was
/// already doing by hand for its em dash.
pub fn typographic(look: impl Into<Appearance>, text: &str) -> String {
    let look: Appearance = look.into();
    if look.prefs.advanced_ui {
        text.to_string()
    } else {
        text.replace('…', "...").replace('—', "-")
    }
}

pub fn status_dot(active: bool, fancy: bool) -> &'static str {
    match (active, fancy) {
        (true, true) => "●",
        (false, true) => "○",
        (true, false) => "*",
        (false, false) => "-",
    }
}
