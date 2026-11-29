//! Colour arithmetic shared by themes and widgets.

use ratatui::style::Color;

/// Linearly blend two truecolor `Color`s; falls back to `a` for non-Rgb
/// variants (e.g. the `mono` theme's named colors) since blending named
/// terminal colors isn't meaningful.
pub fn blend(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    match (a, b) {
        (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) => {
            let lerp =
                |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
            Color::Rgb(lerp(ar, br), lerp(ag, bg), lerp(ab, bb))
        }
        _ => a,
    }
}
