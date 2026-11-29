//! The audio matrix, laid out the way OBS Studio's Audio Mixer is.
//!
//! Every input gets its own bordered **vertical channel strip**, and the
//! strips sit side by side with a blank column between them. A strip reads,
//! top to bottom:
//!
//! ```text
//! ╭── Mic ──╮  input name (accented when it is the selected strip)
//! │ mic [1] │  alias and keyboard shortcut, when the strip is tall enough
//! │ -3.0 dB │  the fader's gain, the same number OBS prints under the name
//! │▐ ███   0│  fader ┃ meter ┃ dB scale
//! │▐ ███ -20│
//! │▐ ███ -40│
//! │▐ ▓▓▓ -60│
//! ╰─ 🔊 80% ╯  mute state and volume
//! ```
//!
//! The name and the mute readout ride on the strip's own border, top and
//! bottom, the way OBS frames them — on a terminal that is two rows the
//! meter would otherwise not get.
//!
//! **Reading the meter.** The bar is colored by three zones, using OBS's own
//! default thresholds. Green (below -20 dBFS) is where background music and
//! alert sounds belong. Yellow (-20 to -9 dBFS) is where speech should sit.
//! Red (above -9 dBFS) means the signal is close to *clipping* — the
//! distortion you hear when audio is too loud for the gear reproducing it.
//! "dBFS" is decibels relative to full scale, so 0 is the loudest a digital
//! signal can be and every value below it is negative.
//!
//! The bar itself is a peak program meter: it jumps up instantly and falls
//! off gradually, and a brighter marker rides above it holding the loudest
//! value from the last few seconds. Both come from
//! [`MeterReading`](crate::tui::model::MeterReading).
//!
//! When the rich UI is on, each cell of the meter is drawn as a half-block
//! (`▀`) with one color in its foreground and another in its background,
//! which doubles the vertical resolution a short terminal pane can show.

pub mod geometry;
mod meter;
mod strip;

use ratatui::Frame;
use ratatui::layout::Rect;
use rust_i18n::t;

pub use self::geometry::{strip_index_at, strip_layout, visible_strips};
use self::strip::{RowPlan, STRIP_BORDER_ROWS, render_strip, strip_tag};
use crate::tui::model::{FocusPanel, TuiModel};
use crate::tui::widgets::chrome;

pub fn render(f: &mut Frame, area: Rect, model: &TuiModel) {
    let focused = model.focus == FocusPanel::Audio;
    let inputs = model.audio_inputs();

    let title = t!("tui.audio.title");
    let hint = chrome::phrase(model, "tui.audio.hint", "tui.audio.hint_ascii");
    let block = chrome::panel(
        model.symbol("🎚", "A"),
        &title,
        &hint,
        inputs.len(),
        focused,
        model,
    );
    let Some(inner) = chrome::frame(f, area, block) else {
        return;
    };

    let strips = strip_layout(inner, inputs.len(), model.panel_cursor(FocusPanel::Audio));
    if strips.is_empty() {
        // Either there is nothing to show or the pane is too narrow for even
        // one strip; say so rather than leaving an unexplained empty box.
        let note = if inputs.is_empty() {
            t!("tui.audio.no_inputs")
        } else {
            t!("tui.audio.too_narrow")
        };
        f.render_widget(chrome::placeholder(model, note.into_owned()), inner);
        return;
    }

    // One plan for the whole matrix: every strip devotes the same rows to
    // the same things, so the meters start and end level with each other and
    // their dB scales can be read straight across.
    let plan = RowPlan::for_height(
        usize::from(inner.height.saturating_sub(STRIP_BORDER_ROWS)),
        inputs.iter().any(|input| strip_tag(input).is_some()),
    );

    for (index, rect) in strips {
        render_strip(
            f,
            rect,
            &inputs[index],
            plan,
            index == model.panel_cursor(FocusPanel::Audio),
            model,
        );
    }
}

#[cfg(test)]
mod tests {
    use ratatui::layout::{Position, Rect};

    use super::geometry::{
        STRIP_MAX_WIDTH, STRIP_MIN_WIDTH, first_visible_strip, strip_index_at, visible_strips,
    };
    use super::meter::{FLOOR_DB, RED_DB, YELLOW_DB, linear_to_db, scale_labels, zone_color};
    use super::strip::gain_text;
    use crate::obs::state::AudioState;
    use crate::tui::theme::Theme;

    use super::*;

    fn rect(width: u16, height: u16) -> Rect {
        Rect::new(0, 0, width, height)
    }

    #[test]
    fn silence_reads_as_the_meter_floor() {
        assert_eq!(linear_to_db(0.0), FLOOR_DB);
        assert_eq!(linear_to_db(1e-9), FLOOR_DB);
    }

    #[test]
    fn full_scale_reads_as_zero_db() {
        assert!((linear_to_db(1.0) - 0.0).abs() < 1e-4);
        // OBS can briefly report above full scale; the meter tops out at 0.
        assert_eq!(linear_to_db(2.0), 0.0);
    }

    #[test]
    fn zones_follow_obs_warning_and_error_levels() {
        let theme = Theme::default_theme();
        assert_eq!(zone_color(-3.0, theme), theme.danger);
        assert_eq!(zone_color(RED_DB, theme), theme.danger);
        assert_eq!(zone_color(-15.0, theme), theme.warning);
        assert_eq!(zone_color(YELLOW_DB, theme), theme.warning);
        assert_eq!(zone_color(-45.0, theme), theme.success);
    }

    #[test]
    fn strips_fit_side_by_side_with_a_gap_between_them() {
        // 11-wide strips, one blank column apart: 11 + 1 + 11 + 1 + 11 = 35.
        assert_eq!(visible_strips(35), 3);
        assert_eq!(visible_strips(34), 2);
        assert_eq!(visible_strips(23), 2);
        assert_eq!(visible_strips(22), 1);
        assert_eq!(visible_strips(11), 1);
        assert_eq!(visible_strips(10), 0);
        assert_eq!(visible_strips(0), 0);
    }

    #[test]
    fn strip_layout_places_each_strip_after_the_previous_one() {
        let strips = strip_layout(rect(35, 10), 3, 0);
        let xs: Vec<u16> = strips.iter().map(|(_, r)| r.x).collect();
        assert_eq!(xs, vec![0, 12, 24]);
        assert!(strips.iter().all(|(_, r)| r.width == STRIP_MIN_WIDTH));
    }

    #[test]
    fn strips_share_out_the_spare_width_and_the_row_stays_centered() {
        // 44 columns, three strips: 14 each plus two gaps fills it exactly.
        let strips = strip_layout(rect(44, 10), 3, 0);
        assert!(strips.iter().all(|(_, r)| r.width == 14));
        assert_eq!(
            strips.iter().map(|(_, r)| r.x).collect::<Vec<_>>(),
            vec![0, 15, 30]
        );

        // Two inputs in the same pane hit the per-strip cap, so the leftover
        // is split between the two edges instead of trailing off the right.
        let pair = strip_layout(rect(44, 10), 2, 0);
        assert!(pair.iter().all(|(_, r)| r.width == STRIP_MAX_WIDTH));
        assert_eq!(pair[0].1.x, 5);
        assert_eq!(pair[1].1.x, 22);
    }

    #[test]
    fn the_window_scrolls_sideways_to_keep_the_cursor_visible() {
        // Six inputs, three visible: the cursor pins to the right edge.
        assert_eq!(first_visible_strip(6, 0, 3), 0);
        assert_eq!(first_visible_strip(6, 2, 3), 0);
        assert_eq!(first_visible_strip(6, 3, 3), 1);
        assert_eq!(first_visible_strip(6, 5, 3), 3);
        // Nothing scrolls when everything fits.
        assert_eq!(first_visible_strip(2, 1, 3), 0);
        assert_eq!(first_visible_strip(0, 0, 0), 0);
    }

    #[test]
    fn strip_layout_shows_the_cursor_even_when_it_is_off_the_right_edge() {
        let strips = strip_layout(rect(35, 10), 6, 5);
        let indices: Vec<usize> = strips.iter().map(|(index, _)| *index).collect();
        assert_eq!(indices, vec![3, 4, 5]);
    }

    #[test]
    fn strip_index_at_ignores_the_gaps_between_strips() {
        let inner = rect(35, 10);
        assert_eq!(strip_index_at(inner, 3, 0, Position::new(0, 0)), Some(0));
        assert_eq!(strip_index_at(inner, 3, 0, Position::new(10, 9)), Some(0));
        // Column 11 is the blank gap column.
        assert_eq!(strip_index_at(inner, 3, 0, Position::new(11, 0)), None);
        assert_eq!(strip_index_at(inner, 3, 0, Position::new(12, 0)), Some(1));
        assert_eq!(strip_index_at(inner, 3, 0, Position::new(24, 0)), Some(2));
        assert_eq!(strip_index_at(inner, 3, 0, Position::new(34, 0)), Some(2));
        // Empty space past the last strip, with only two inputs to draw.
        assert_eq!(strip_index_at(inner, 2, 0, Position::new(34, 0)), None);
    }

    #[test]
    fn every_strip_gets_the_same_row_plan_however_short_the_pane_is() {
        // Tall enough for the lot: name, tag, gain, meter, footer.
        let tall = RowPlan::for_height(12, true);
        assert!(tall.tag && tall.gain);
        assert_eq!(tall.meter, 10);

        // With no alias or shortcut anywhere, that row goes to the meter.
        assert_eq!(RowPlan::for_height(12, false).meter, 11);

        // As the pane shrinks the extras drop away in priority order, and
        // the meter is the last thing standing.
        assert!(RowPlan::for_height(7, true).tag);
        assert!(!RowPlan::for_height(6, true).tag);
        assert!(RowPlan::for_height(5, true).gain);
        assert!(!RowPlan::for_height(4, true).gain);
        assert_eq!(
            RowPlan::for_height(4, true),
            RowPlan {
                tag: false,
                gain: false,
                meter: 4,
            }
        );
        assert_eq!(RowPlan::for_height(0, true).meter, 0);
    }

    #[test]
    fn scale_labels_widen_their_step_on_short_meters() {
        let six = scale_labels(6);
        let printed: Vec<&str> = six.iter().filter_map(|l| l.as_deref()).collect();
        assert_eq!(printed, vec!["0", "-20", "-40", "-60"]);

        let twelve = scale_labels(12);
        assert_eq!(twelve.iter().filter(|l| l.is_some()).count(), 11);
        assert_eq!(twelve[0].as_deref(), Some("0"));

        assert!(scale_labels(0).is_empty());
    }

    #[test]
    fn gain_prefers_obs_decibels_and_falls_back_to_percent() {
        let db = AudioState {
            volume_db: Some(-3.25),
            volume_percent: Some(70),
            ..Default::default()
        };
        assert_eq!(gain_text(&db), "-3.2 dB");

        let silent = AudioState {
            volume_db: Some(f64::NEG_INFINITY),
            ..Default::default()
        };
        assert_eq!(gain_text(&silent), "-inf dB");

        let percent_only = AudioState {
            volume_percent: Some(40),
            ..Default::default()
        };
        assert_eq!(gain_text(&percent_only), "40%");

        assert_eq!(gain_text(&AudioState::default()), "");
    }

    #[test]
    fn the_tag_row_combines_alias_and_shortcut() {
        let both = AudioState {
            alias: Some("mic".into()),
            shortcut: Some("1".into()),
            ..Default::default()
        };
        assert_eq!(strip_tag(&both).as_deref(), Some("mic [1]"));
        assert_eq!(strip_tag(&AudioState::default()), None);
    }
}
