//! Where the last frame drew each clickable thing, and the geometry rules
//! that turn a mouse position back into a panel and a row.

use ratatui::layout::{Position, Rect};

use crate::tui::{
    model::{FocusPanel, TuiModel, View},
    widgets,
};

/// Which screen the last frame drew, since that decides what a click means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HitView {
    #[default]
    Main,
    Settings,
    /// The "daemon unavailable" screen — a click anywhere retries.
    Disconnected,
    /// The scene-profile editor is up. It is modal, so it answers every
    /// mouse event itself and nothing reaches the dashboard behind it.
    SceneProfile,
}

/// Where the last frame put each interactive region. Zero-sized rects are
/// treated as absent, which is what [`Rect::default`] gives for a screen
/// that never drew that panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hitboxes {
    pub view: HitView,
    pub scenes: Rect,
    pub audio: Rect,
    pub profiles: Rect,
    pub collections: Rect,
    pub logs: Rect,
    pub palette: Rect,
    pub settings_list: Rect,
    /// The scene-profile editor's list, as the *content* rect — the modal
    /// draws it inside its border rather than as a bordered panel of its own,
    /// so unlike the fields above this one has no border to subtract.
    pub scene_profile_list: Rect,
    /// Which item each scrollable list drew first, as reported by Ratatui
    /// after it laid the list out. See [`ListOffsets`].
    pub offsets: ListOffsets,
}

/// The scroll offset each list settled on in the frame these hitboxes
/// describe.
///
/// Taken from the `ListState` Ratatui writes back during rendering rather than
/// recomputed. The mouse code needs to know which item is drawn at the top of
/// a panel to turn a click row into an index, and it used to answer that with
/// a hand-port of Ratatui's `get_items_bounds`. Two consequences: the port had
/// to be kept in step with an unpinned `ratatui = "0.30"` by hand, and it was
/// derived from the selection rather than read from what was actually drawn,
/// so the two could disagree with nothing to notice. A minor version that
/// changed list scrolling would have moved every click in a scrolled panel to
/// the neighbouring row with the whole suite still green.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListOffsets {
    pub scenes: usize,
    pub profiles: usize,
    pub collections: usize,
    pub settings: usize,
    pub scene_profile: usize,
}

/// Which offset belongs to which panel, in one place.
///
/// The mapping used to be written out wherever it was needed, so a panel
/// added to the dashboard had to be remembered in several matches at once.
impl std::ops::Index<FocusPanel> for ListOffsets {
    type Output = usize;

    fn index(&self, panel: FocusPanel) -> &usize {
        match panel {
            FocusPanel::Scenes => &self.scenes,
            FocusPanel::Profiles => &self.profiles,
            FocusPanel::Collections => &self.collections,
            // The audio matrix is columns of vertical strips, not a list; it
            // maps clicks through `audio::strip_index_at` instead, so it has
            // no scroll offset of its own to report.
            FocusPanel::Audio => &0,
        }
    }
}

/// Which rect belongs to which panel — the same idea as the offsets above,
/// and the reason neither `panel_at` nor the half-page motions have to spell
/// the mapping out again.
impl std::ops::Index<FocusPanel> for Hitboxes {
    type Output = Rect;

    fn index(&self, panel: FocusPanel) -> &Rect {
        match panel {
            FocusPanel::Scenes => &self.scenes,
            FocusPanel::Audio => &self.audio,
            FocusPanel::Profiles => &self.profiles,
            FocusPanel::Collections => &self.collections,
        }
    }
}

impl Hitboxes {
    /// The panel `pos` landed in, with the area it was drawn in, or `None`
    /// for a click outside all four. Panels never overlap, so the first hit
    /// is the only hit.
    pub(crate) fn panel_at(&self, pos: Position) -> Option<(FocusPanel, Rect)> {
        FocusPanel::ALL
            .into_iter()
            .map(|panel| (panel, self[panel]))
            .find(|(_, area)| contains(*area, pos))
    }
}

pub(crate) fn contains(area: Rect, pos: Position) -> bool {
    area.width > 0 && area.height > 0 && area.contains(pos)
}

/// Content area of a bordered panel — every list here is drawn inside a
/// one-cell block border. The one place that border rule is written.
pub(crate) fn content_rect(area: Rect) -> Rect {
    Rect {
        x: area.x.saturating_add(1),
        y: area.y.saturating_add(1),
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

/// Index of the item a click lands on. Every panel but the audio matrix is a
/// list of one-row items, so the lookup is a row lookup; the audio matrix
/// draws vertical channel strips side by side, so there it is a column
/// lookup against the same layout the widget used to draw them.
pub(crate) fn index_at(
    model: &TuiModel,
    hits: &Hitboxes,
    panel: FocusPanel,
    area: Rect,
    pos: Position,
) -> Option<usize> {
    match panel {
        FocusPanel::Audio => widgets::audio::geometry::strip_index_at(
            content_rect(area),
            model.panel_len(panel),
            model.panel_cursor(panel),
            pos,
        ),
        other => index_at_row(area, model.panel_len(other), hits.offsets[other], pos.y),
    }
}

/// Index of the list item drawn at row `y`, or `None` for a click on the
/// border or on empty space past the last item.
///
/// `first` is the item Ratatui actually drew at the top, from the frame that
/// produced these hitboxes — not a re-derivation of where it ought to have
/// scrolled to.
pub(crate) fn index_at_row(area: Rect, len: usize, first: usize, y: u16) -> Option<usize> {
    index_at_content_row(content_rect(area), len, first, y)
}

/// [`index_at_row`] for a list whose content rect is already known, which is
/// the case inside the scene-profile modal: its list is one section of the
/// popup's interior, not a bordered panel of its own.
///
/// Every list here draws one row per item, so the item under `y` is plain
/// arithmetic: the row's offset into the pane plus `first`, bounds-checked
/// against `len` and the pane's height.
pub(crate) fn index_at_content_row(inner: Rect, len: usize, first: usize, y: u16) -> Option<usize> {
    if inner.height == 0 || y < inner.y || y >= inner.y.saturating_add(inner.height) {
        return None;
    }
    let index = first.checked_add(usize::from(y - inner.y))?;
    (index < len).then_some(index)
}

impl Hitboxes {
    /// How far `Ctrl-D`/`Ctrl-U` (and `PgDn`/`PgUp`) move — half a screenful of
    /// whatever the current screen scrolls, and at least one step before the
    /// first frame has been drawn and the hitboxes are still empty.
    ///
    /// The list panels scroll rows; the audio matrix scrolls channel strips
    /// sideways, so half a page there is half the strips that fit across it, not
    /// half its height; and in the settings view the thing that moves is the
    /// theme list rather than any panel.
    pub(crate) fn half_page(&self, model: &TuiModel) -> usize {
        let rows_in = |area: Rect| usize::from(content_rect(area).height);
        let items = match (&model.view, model.focus) {
            (View::Settings, _) => rows_in(self.settings_list),
            (View::Main, FocusPanel::Audio) => widgets::audio::geometry::visible_strips(
                content_rect(self[FocusPanel::Audio]).width,
            ),
            (View::Main, panel) => rows_in(self[panel]),
        };
        (items / 2).max(1)
    }
}
