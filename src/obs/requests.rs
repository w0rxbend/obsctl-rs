use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;

use crate::domain::volume::is_valid_multiplier;
use crate::error::ObsctlError;
use crate::obs::protocol::RequestData;
use crate::obs::validation::validate_obs_name;

static OBS_REQ_COUNTER: AtomicU64 = AtomicU64::new(1);

fn next_id() -> String {
    let n = OBS_REQ_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("obs-{n:06}")
}

fn req(type_: &str) -> RequestData {
    RequestData {
        request_type: type_.to_string(),
        request_id: next_id(),
        request_data: None,
    }
}

fn req_with(type_: &str, data: serde_json::Value) -> RequestData {
    RequestData {
        request_type: type_.to_string(),
        request_id: next_id(),
        request_data: Some(data),
    }
}

type RequestResult<T> = Result<T, ObsctlError>;

fn validate_name(name: &str, field: &str) -> RequestResult<String> {
    validate_obs_name(name)
        .map(str::to_owned)
        .map_err(|error| ObsctlError::ObsRequestFailed(format!("{field} must be valid: {error}")))
}

/// A request whose payload is a single validated name, e.g.
/// `SetCurrentProfile` with `{"profileName": "Streaming"}`.
fn named_request(request_type: &str, field: &str, name: &str) -> RequestResult<RequestData> {
    let name = validate_name(name, field)?;
    Ok(req_with(request_type, json!({ field: name })))
}

pub fn get_version() -> RequestData {
    req("GetVersion")
}

pub fn get_scene_list() -> RequestData {
    req("GetSceneList")
}

pub fn get_current_program_scene() -> RequestData {
    req("GetCurrentProgramScene")
}

pub fn set_current_program_scene(scene_name: &str) -> RequestResult<RequestData> {
    named_request("SetCurrentProgramScene", "sceneName", scene_name)
}

pub fn get_input_list() -> RequestData {
    req("GetInputList")
}

pub fn get_input_mute(input_name: &str) -> RequestResult<RequestData> {
    named_request("GetInputMute", "inputName", input_name)
}

pub fn set_input_mute(input_name: &str, muted: bool) -> RequestResult<RequestData> {
    let input_name = validate_name(input_name, "inputName")?;
    Ok(req_with(
        "SetInputMute",
        json!({ "inputName": input_name, "inputMuted": muted }),
    ))
}

pub fn toggle_input_mute(input_name: &str) -> RequestResult<RequestData> {
    named_request("ToggleInputMute", "inputName", input_name)
}

pub fn get_input_volume(input_name: &str) -> RequestResult<RequestData> {
    named_request("GetInputVolume", "inputName", input_name)
}

pub fn set_input_volume(input_name: &str, volume_mul: f64) -> RequestResult<RequestData> {
    if !is_valid_multiplier(volume_mul) {
        return Err(ObsctlError::ObsRequestFailed(
            "inputVolumeMul must be finite and non-negative".to_string(),
        ));
    }

    let input_name = validate_name(input_name, "inputName")?;
    Ok(req_with(
        "SetInputVolume",
        json!({ "inputName": input_name, "inputVolumeMul": volume_mul }),
    ))
}

pub fn get_stream_status() -> RequestData {
    req("GetStreamStatus")
}

pub fn get_record_status() -> RequestData {
    req("GetRecordStatus")
}

/// CPU/memory/disk/render stats (`GetStats`). Does not include stream
/// bitrate; that's derived from `GetStreamStatus`'s `outputBytes` delta
/// since obs-websocket has no direct bitrate field.
pub fn get_stats() -> RequestData {
    req("GetStats")
}

pub fn get_profile_list() -> RequestData {
    req("GetProfileList")
}

pub fn set_current_profile(profile_name: &str) -> RequestResult<RequestData> {
    named_request("SetCurrentProfile", "profileName", profile_name)
}

pub fn get_scene_collection_list() -> RequestData {
    req("GetSceneCollectionList")
}

pub fn set_current_scene_collection(scene_collection_name: &str) -> RequestResult<RequestData> {
    named_request(
        "SetCurrentSceneCollection",
        "sceneCollectionName",
        scene_collection_name,
    )
}

pub fn toggle_stream() -> RequestData {
    req("ToggleStream")
}

pub fn toggle_record() -> RequestData {
    req("ToggleRecord")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_ids_are_unique() {
        let a = get_version();
        let b = get_version();
        assert_ne!(a.request_id, b.request_id);
    }

    #[test]
    fn set_scene_includes_name() {
        let r = set_current_program_scene("Main Scene").unwrap();
        let data = r.request_data.unwrap();
        assert_eq!(data["sceneName"], "Main Scene");
    }

    #[test]
    fn set_scene_collection_includes_name() {
        let r = set_current_scene_collection("Podcast Setup").unwrap();
        let data = r.request_data.unwrap();
        assert_eq!(data["sceneCollectionName"], "Podcast Setup");
    }

    #[test]
    fn set_volume_includes_mul() {
        let r = set_input_volume("Mic", 0.5).unwrap();
        let data = r.request_data.unwrap();
        assert!((data["inputVolumeMul"].as_f64().unwrap() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn set_volume_rejects_invalid_request_payloads() {
        assert!(set_input_volume("Mic\n", 0.5).is_err());
        assert!(set_input_volume("Mic", f64::NAN).is_err());
    }

    #[test]
    fn request_name_rejects_excessive_length() {
        let long_name = "a".repeat(crate::support::validation::MAX_TARGET_TOKEN_LENGTH + 1);
        assert!(set_current_program_scene(&long_name).is_err());
        assert!(set_input_volume(&long_name, 0.5).is_err());
        assert!(get_input_mute(&long_name).is_err());
        assert!(set_input_mute(&long_name, true).is_err());
        assert!(toggle_input_mute(&long_name).is_err());
        assert!(get_input_volume(&long_name).is_err());
        assert!(set_current_scene_collection(&long_name).is_err());
    }

    #[test]
    fn request_name_keeps_surrounding_spaces() {
        let r = set_current_program_scene("  Main Scene  ").unwrap();
        assert_eq!(
            r.request_data.as_ref().unwrap()["sceneName"],
            "  Main Scene  "
        );

        assert!(set_current_program_scene("bad\nname").is_err());
        assert!(set_current_program_scene("   ").is_err());
    }
}
