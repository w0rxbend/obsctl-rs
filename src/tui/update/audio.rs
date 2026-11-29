//! Mute and volume on the focused audio input.

use tokio::sync::mpsc;

use crate::domain::volume::VolumePercent;
use crate::tui::model::TuiModel;

/// Percentage points one `h`/`l` (or `←`/`→`) nudge moves the focused input.
const VOLUME_STEP: i16 = 5;

pub(super) fn volume_delta(steps: usize) -> i16 {
    let steps = i16::try_from(steps).unwrap_or(i16::MAX);
    steps
        .saturating_mul(VOLUME_STEP)
        .clamp(0, i16::from(VolumePercent::MAX))
}

/// Adjust the focused input's volume by `delta` percentage points: update the
/// model immediately (optimistic feedback) and enqueue the new target on the
/// debouncer so the actual `set_volume` command fires once the burst settles.
/// The command's outcome arrives later on the status channel; nothing is
/// reported here.
pub(super) fn adjust_focused_volume(
    model: &mut TuiModel,
    vol_tx: &mpsc::UnboundedSender<(String, u8)>,
    delta: i16,
) {
    let Some((name, new_percent)) = model.adjusted_focused_volume(delta) else {
        return;
    };
    model.set_audio_volume_local(&name, new_percent);
    // Unbounded: keypresses are human-rate, and we must never drop the newest
    // target (which would strand the displayed level out of sync with OBS).
    let _ = vol_tx.send((name, new_percent));
}
