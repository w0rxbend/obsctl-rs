//! The presentation vocabulary every widget shares: frames, labels, meters,
//! glyph policy and text fitting. One facade, so `chrome::x` paths hold.

mod frame;
mod glyph;
mod label;
mod meter;
mod text;

pub use super::broadcast::*;
pub use frame::*;
pub use glyph::*;
pub use label::*;
pub use meter::*;
pub(crate) use text::{pad_center, truncate_to_cells};

#[cfg(test)]
mod tests {
    use ratatui::style::Modifier;

    use super::text::pad_center;
    use crate::tui::model::TuiModel;

    use super::*;
    use crate::tui::appearance::AppearancePrefs;

    #[test]
    fn pad_center_always_returns_exactly_the_requested_width() {
        assert_eq!(pad_center("Mic", 9), "   Mic   ");
        // An odd remainder favours the right, so the text never drifts left
        // of centre as a strip widens.
        assert_eq!(pad_center("Mic", 4), "Mic ");
        assert_eq!(pad_center("Desktop Audio", 9).chars().count(), 9);
        assert_eq!(pad_center("Mic", 0), "");
    }

    #[test]
    fn format_duration_handles_none() {
        assert_eq!(format_duration(None), "--:--");
    }

    #[test]
    fn format_duration_formats_minutes_and_seconds() {
        assert_eq!(format_duration(Some(65_000)), "01:05");
    }

    #[test]
    fn format_duration_formats_hours_when_long() {
        assert_eq!(format_duration(Some(3_661_000)), "01:01:01");
    }

    fn advanced_model() -> TuiModel {
        TuiModel::default()
    }

    #[test]
    fn badge_is_an_inverted_pill_in_the_advanced_ui() {
        let model = advanced_model();
        let pill = badge(&model, "LIVE", model.appearance.theme.danger);
        assert_eq!(pill.content, " LIVE ");
        assert_eq!(pill.style.bg, Some(model.appearance.theme.danger));
        assert!(pill.style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn badge_degrades_to_brackets_without_the_advanced_ui() {
        let model = TuiModel::with_appearance(AppearancePrefs {
            show_icons: false,
            advanced_ui: false,
            ..AppearancePrefs::default()
        });
        let pill = badge(&model, "LIVE", model.appearance.theme.danger);
        assert_eq!(pill.content, "[LIVE]");
        assert_eq!(pill.style.bg, None);
        assert_eq!(pill.style.fg, Some(model.appearance.theme.danger));
    }

    #[test]
    fn meter_is_fixed_width_and_uses_the_track_for_empty_cells() {
        let model = advanced_model();
        let spans = meter(
            &model,
            Some(0.5),
            10,
            model.appearance.theme.success,
            model.appearance.theme.danger,
        );
        assert_eq!(spans.len(), 10);
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text.chars().count(), 10);
        assert!(text.starts_with('█'));
        // The tail sits on the track color, not on the gradient.
        assert_eq!(spans[9].style.fg, Some(model.appearance.theme.track()));
    }

    #[test]
    fn meter_marks_the_fractional_boundary_cell() {
        let model = advanced_model();
        // 0.55 of 10 cells: five full cells, then a half cell.
        let spans = meter(
            &model,
            Some(0.55),
            10,
            model.appearance.theme.info,
            model.appearance.theme.info,
        );
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text.chars().take(5).filter(|c| *c == '█').count(), 5);
        assert_eq!(text.chars().nth(5), Some('▄'));
    }

    #[test]
    fn meter_draws_a_bare_track_when_nothing_is_measured() {
        let model = advanced_model();
        let spans = meter(
            &model,
            None,
            6,
            model.appearance.theme.info,
            model.appearance.theme.info,
        );
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].content, "      ");
        assert_eq!(spans[0].style.fg, Some(model.appearance.theme.track()));
    }

    #[test]
    fn meter_falls_back_to_the_ascii_bar() {
        let model = TuiModel::with_appearance(AppearancePrefs {
            show_icons: false,
            advanced_ui: false,
            ..AppearancePrefs::default()
        });
        let spans = meter(
            &model,
            Some(0.5),
            10,
            model.appearance.theme.info,
            model.appearance.theme.info,
        );
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].content, "#####-----");
    }
}
