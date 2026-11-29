//! Audio meter readings and how their peaks fall off between frames.

/// One audio input's volume-meter state.
///
/// OBS reports a bare magnitude several times a second and nothing else, but
/// its own meter shows two moving things: a bar that falls off gradually
/// after the sound stops (a "peak program meter"), and a marker parked at the
/// loudest value from the last few seconds. Both are derived here from the
/// raw samples so the terminal meter reads the way the OBS one does.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MeterReading {
    /// Magnitude (0-1) reported by the most recent `InputVolumeMeters` event.
    pub level: f32,
    /// Peak program level (0-1) — `level` with fall-off decay applied. This
    /// is what the meter's main bar draws.
    pub peak_program: f32,
    /// Loudest level (0-1) seen in the last few seconds, drawn as a marker
    /// above the bar so a brief clip stays visible after it has passed.
    pub peak_hold: f32,
}

/// Fraction of the bar that survives one meter sample once the input goes
/// quiet. Multiplying by a constant is a constant drop in decibels, so 0.88
/// is roughly -1.1 dB per sample; at the ~20 samples a second obs-websocket
/// sends that lands near OBS's own 23.5 dB/s default fall-off.
pub(super) const PEAK_PROGRAM_FALLOFF: f32 = 0.88;

/// The same idea for the peak marker, tuned so a peak takes ~20 seconds to
/// slide from the top of the meter to its floor — OBS's peak hold window.
pub(super) const PEAK_HOLD_FALLOFF: f32 = 0.985;
