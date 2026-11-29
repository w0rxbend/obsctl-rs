//! Where each channel strip goes: how many fit, which scroll into view, and
//! which one a click lands on. Shared with hit-testing.

use ratatui::layout::{Position, Rect};

/// Outer size of one channel strip, its own border included, and the blank
/// column left between neighbouring strips.
///
/// Strips stretch to share out whatever the pane has spare, between the
/// narrowest that still fits a fader, a meter and a dB scale, and a cap that
/// stops two inputs from ballooning into half the screen each.
pub(super) const STRIP_MIN_WIDTH: u16 = 11;

pub(super) const STRIP_MAX_WIDTH: u16 = 16;

const STRIP_GAP: u16 = 1;

/// How many channel strips fit across `width` columns of pane interior, at
/// their narrowest.
pub fn visible_strips(width: u16) -> usize {
    if width < STRIP_MIN_WIDTH {
        return 0;
    }
    usize::from((width + STRIP_GAP) / (STRIP_MIN_WIDTH + STRIP_GAP)).max(1)
}

/// Index of the leftmost strip drawn, given where the cursor is.
///
/// Like the list panels, the audio matrix keeps no scroll state of its own:
/// the window is recomputed from the cursor every frame, which is what lets
/// mouse hit-testing reproduce the last frame's layout exactly.
pub(super) fn first_visible_strip(count: usize, cursor: usize, visible: usize) -> usize {
    if visible == 0 || count <= visible {
        return 0;
    }
    cursor
        .saturating_sub(visible - 1)
        .min(count.saturating_sub(visible))
}

/// Where each visible channel strip lands inside `inner` (the pane's area
/// with its border already removed), as `(input index, strip rect)`.
///
/// The strips share the pane's width evenly and the whole row is centered,
/// so a matrix with one or two inputs does not sit lopsided against the left
/// border once the per-strip cap kicks in.
///
/// Shared with [`crate::tui::mouse`] so a click resolves against the same
/// geometry the frame was drawn with.
pub fn strip_layout(inner: Rect, count: usize, cursor: usize) -> Vec<(usize, Rect)> {
    let visible = visible_strips(inner.width);
    if visible == 0 || inner.height == 0 || count == 0 {
        return Vec::new();
    }
    let shown = visible.min(count);
    let gaps = (shown as u16 - 1) * STRIP_GAP;
    let width = (inner.width.saturating_sub(gaps) / shown as u16).min(STRIP_MAX_WIDTH);
    let used = width * shown as u16 + gaps;
    let left = inner.x + inner.width.saturating_sub(used) / 2;

    let first = first_visible_strip(count, cursor, visible);
    (first..count)
        .take(shown)
        .enumerate()
        .map(|(slot, index)| {
            let offset = slot as u16 * (width + STRIP_GAP);
            let rect = Rect {
                x: left.saturating_add(offset),
                y: inner.y,
                width,
                height: inner.height,
            };
            (index, rect)
        })
        .collect()
}

/// Input index under `pos`, or `None` for the gap between strips, the pane
/// border, or empty space past the last strip.
pub fn strip_index_at(inner: Rect, count: usize, cursor: usize, pos: Position) -> Option<usize> {
    strip_layout(inner, count, cursor)
        .into_iter()
        .find(|(_, rect)| rect.contains(pos))
        .map(|(index, _)| index)
}
