//! Fitting text into a number of terminal cells.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Longest prefix of `text` that fits in `cells` terminal cells.
///
/// Counting characters is not the same as counting cells: an emoji or a CJK
/// ideograph occupies two. Truncating by character would let a name overflow
/// its strip, and ratatui would then clip the row's last cell.
pub(crate) fn truncate_to_cells(text: &str, cells: usize) -> String {
    let mut used = 0;
    let mut out = String::new();
    for ch in text.chars() {
        let width = ch.width().unwrap_or(0);
        if used + width > cells {
            break;
        }
        used += width;
        out.push(ch);
    }
    out
}

/// Center `text` in exactly `width` cells, truncating when it does not fit.
pub(crate) fn pad_center(text: &str, width: usize) -> String {
    let trimmed = truncate_to_cells(text, width);
    let len = trimmed.width();
    let left = width.saturating_sub(len) / 2;
    let right = width.saturating_sub(left + len);
    let mut padded = " ".repeat(left);
    padded.push_str(&trimmed);
    padded.push_str(&" ".repeat(right));
    padded
}
