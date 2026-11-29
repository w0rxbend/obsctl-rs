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

/// WCAG relative luminance of an RGB colour, 0.0 (black) to 1.0 (white);
/// `None` for a named terminal colour, whose actual RGB is the terminal's.
pub fn luminance(color: Color) -> Option<f64> {
    let Color::Rgb(r, g, b) = color else {
        return None;
    };
    let channel = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    Some(0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b))
}

/// WCAG contrast ratio between two RGB colours, 1.0 to 21.0; `None` when
/// either is a named terminal colour.
pub fn contrast_ratio(a: Color, b: Color) -> Option<f64> {
    let (la, lb) = (luminance(a)?, luminance(b)?);
    let (light, dark) = if la >= lb { (la, lb) } else { (lb, la) };
    Some((light + 0.05) / (dark + 0.05))
}

/// `color` moved toward `toward` just far enough to reach `minimum` contrast
/// against `background`, in steps of 5%. Unchanged when it already passes,
/// or when contrast cannot be measured (named terminal colours).
pub fn with_min_contrast(color: Color, toward: Color, background: Color, minimum: f64) -> Color {
    (0..=20)
        .map(|step| blend(color, toward, step as f32 / 20.0))
        .find(|candidate| {
            contrast_ratio(*candidate, background).is_none_or(|ratio| ratio >= minimum)
        })
        .unwrap_or(toward)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_on_white_is_twenty_one_to_one() {
        let ratio = contrast_ratio(Color::Rgb(0, 0, 0), Color::Rgb(255, 255, 255)).unwrap();
        assert!((ratio - 21.0).abs() < 0.01, "{ratio}");
        assert_eq!(contrast_ratio(Color::Reset, Color::Rgb(0, 0, 0)), None);
    }

    #[test]
    fn a_passing_colour_is_left_alone() {
        let white = Color::Rgb(255, 255, 255);
        let black = Color::Rgb(0, 0, 0);
        assert_eq!(with_min_contrast(white, black, black, 4.5), white);
    }
}
