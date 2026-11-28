//! What the fake OBS reports when a test has not prepared a response.

use serde_json::{Value, json};

/// Scenes in the default `GetSceneList`; the first is the program scene.
const DEFAULT_SCENES: &[&str] = &["Main", "BRB"];

/// Inputs in the default `GetInputList`, as (name, kind).
const DEFAULT_INPUTS: &[(&str, &str)] = &[
    ("Mic", "alsa_input_capture"),
    ("Desktop", "pulse_output_capture"),
];

/// Every request type the daemon sends. Anything else is answered the way
/// OBS answers an unknown request type: with a failed status.
const KNOWN_REQUEST_TYPES: &[&str] = &[
    "GetVersion",
    "GetSceneList",
    "GetCurrentProgramScene",
    "GetInputList",
    "GetInputMute",
    "GetInputVolume",
    "GetStats",
    "GetStreamStatus",
    "GetRecordStatus",
    "GetProfileList",
    "GetSceneCollectionList",
    "SetCurrentProgramScene",
    "SetCurrentProfile",
    "SetCurrentSceneCollection",
    "SetInputMute",
    "SetInputVolume",
    "ToggleInputMute",
    "ToggleStream",
    "ToggleRecord",
];

/// The default reply data for a known request type; `None` for an unknown one.
/// Requests OBS answers without data (the `Set*` family) reply with `null`.
pub fn default_obs_world(request_type: &str) -> Option<Value> {
    if !KNOWN_REQUEST_TYPES.contains(&request_type) {
        return None;
    }
    Some(match request_type {
        "GetVersion" => json!({
            "obsVersion": "30.0.0",
            "obsWebSocketVersion": "5.0.0",
            "rpcVersion": 1,
        }),
        "GetSceneList" => json!({
            "currentProgramSceneName": DEFAULT_SCENES[0],
            "scenes": DEFAULT_SCENES
                .iter()
                .enumerate()
                .map(|(index, name)| json!({ "sceneName": name, "sceneIndex": index }))
                .collect::<Vec<_>>(),
        }),
        "GetCurrentProgramScene" => json!({
            "currentProgramSceneName": DEFAULT_SCENES[0],
        }),
        "GetInputList" => json!({
            "inputs": DEFAULT_INPUTS
                .iter()
                .map(|(name, kind)| json!({ "inputName": name, "inputKind": kind }))
                .collect::<Vec<_>>(),
        }),
        "GetInputMute" => json!({ "inputMuted": false }),
        "GetInputVolume" => json!({
            "inputVolumeMul": 1.0,
            "inputVolumeDb": 0.0,
        }),
        "GetStats" => json!({
            "cpuUsage": 12.5,
            "memoryUsage": 512.0,
            "availableDiskSpace": 100_000.0,
            "activeFps": 60.0,
            "averageFrameRenderTime": 3.2,
            "renderSkippedFrames": 0,
            "renderTotalFrames": 1000,
            "outputSkippedFrames": 0,
            "outputTotalFrames": 1000,
        }),
        "GetStreamStatus" | "GetRecordStatus" => json!({
            "outputActive": false,
            "outputDuration": 0,
            "outputBytes": 0,
        }),
        "GetProfileList" => json!({
            "currentProfileName": "Default",
            "profiles": ["Default", "Streaming"],
        }),
        "GetSceneCollectionList" => json!({
            "currentSceneCollectionName": "Podcast",
            "sceneCollections": ["Podcast", "Gaming"],
        }),
        "ToggleStream" | "ToggleRecord" => json!({ "outputActive": true }),
        "ToggleInputMute" => json!({ "inputMuted": true }),
        _ => Value::Null,
    })
}
