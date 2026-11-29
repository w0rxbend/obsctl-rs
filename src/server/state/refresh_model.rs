//! What a full refresh fetched from OBS, before it becomes a snapshot.

/// The obs-websocket versions reported during the handshake.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObsVersions {
    pub studio: String,
    pub websocket: String,
}

/// A set of things OBS can switch between, plus whichever one is currently
/// selected. Scenes, profiles, and scene collections all have this shape, and
/// keeping them as one type stops the three "current" strings from being
/// interchangeable at a call site.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub names: Vec<String>,
    /// Empty when OBS did not report a selection; becomes `None` in the snapshot.
    pub current: String,
}

impl Listing {
    pub fn new(names: Vec<String>, current: impl Into<String>) -> Self {
        Self {
            names,
            current: current.into(),
        }
    }

    pub(super) fn current_or_none(&self) -> Option<String> {
        (!self.current.is_empty()).then(|| self.current.clone())
    }
}

/// One audio input as OBS reports it, before config metadata is attached.
/// `volume_mul` is a linear multiplier (obs-websocket's `inputVolumeMul`), not
/// a percentage or a dB value — the snapshot derives both of those from it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawInputState {
    pub name: String,
    pub muted: Option<bool>,
    pub volume_mul: Option<f64>,
}

/// Whether the stream and recording outputs are running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputFlags {
    pub streaming: bool,
    pub recording: bool,
}

/// Everything one full OBS refresh learns from obs-websocket.
///
/// Deliberately does not carry the live metrics (`stats`, bitrate, durations):
/// those belong to the stats poller, and
/// [`StateStore::apply_full_refresh`] preserves them rather than asking each
/// caller to remember to copy them across.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RefreshedObsState {
    pub versions: ObsVersions,
    pub scenes: Listing,
    pub inputs: Vec<RawInputState>,
    pub profiles: Listing,
    pub collections: Listing,
    pub outputs: OutputFlags,
}
