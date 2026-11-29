//! The events OBS pushes, as the rest of the daemon sees them, and the
//! decoding from obs-websocket payloads (`decode`).

pub(crate) mod decode;

use serde_json::Value;

/// Events emitted by the OBS client to its supervisor.
#[derive(Debug, Clone, PartialEq)]
pub enum ObsEvent {
    CurrentProgramSceneChanged {
        scene_name: String,
    },
    SceneListChanged,
    InputCreated {
        input_name: String,
    },
    InputRemoved {
        input_name: String,
    },
    InputMuteStateChanged {
        input_name: String,
        muted: bool,
    },
    InputVolumeChanged {
        input_name: String,
        volume_mul: f64,
        volume_db: f64,
    },
    /// High-frequency (~60 fps) per-input RMS magnitude, linear 0-1 scale.
    InputVolumeMeters {
        inputs: Vec<(String, f32)>,
    },
    StreamStateChanged {
        active: bool,
    },
    RecordStateChanged {
        active: bool,
    },
    CurrentProfileChanged {
        profile_name: String,
    },
    ProfileListChanged,
    CurrentSceneCollectionChanged {
        scene_collection_name: String,
    },
    SceneCollectionListChanged,
    Other {
        event_type: String,
        data: Value,
    },
}
