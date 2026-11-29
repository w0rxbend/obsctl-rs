//! Decoding obs-websocket replies into typed values: the reply half of the OBS
//! anti-corruption layer. obs-websocket field names stay inside this module.
//!
//! A malformed reply is logged here, with the request and field spelled out,
//! because only this module knows which field was missing. Each `warn!` text is
//! user-visible on the `logs` topic; keep it.

pub mod names;
pub mod stats;

use serde_json::Value;
use tracing::warn;

use crate::domain::names::checked_name;
use crate::domain::volume::is_valid_multiplier;
use crate::domain::{errors::ObsctlError, result::Result};

use self::names::{extract_resource_names, extract_string_array};

/// The scene names in a `GetSceneList` reply.
pub fn scene_names(response: &Value) -> Result<Vec<String>> {
    extract_resource_names(response, "scenes", "sceneName")
}

/// The input names in a `GetInputList` reply.
pub fn input_names(response: &Value) -> Result<Vec<String>> {
    extract_resource_names(response, "inputs", "inputName")
}

/// The program scene in a `GetCurrentProgramScene` reply, checked like any
/// other scene name.
pub fn current_program_scene(response: &Value) -> Result<String> {
    let current_scene = response
        .get("currentProgramSceneName")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            warn!("Malformed GetCurrentProgramScene response: missing `currentProgramSceneName`");
            ObsctlError::ObsRequestFailed(
                "GetCurrentProgramScene response missing `currentProgramSceneName`".to_string(),
            )
        })?;
    checked_name(current_scene)
        .map_err(|error| ObsctlError::ObsRequestFailed(format!("currentProgramSceneName {error}")))
}

/// The two "list plus current selection" replies, which are read alike and
/// differ only in their request and keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListingKind {
    Profiles,
    SceneCollections,
}

impl ListingKind {
    pub fn request_name(self) -> &'static str {
        match self {
            Self::Profiles => "GetProfileList",
            Self::SceneCollections => "GetSceneCollectionList",
        }
    }

    /// Key holding the array of names, e.g. `"profiles"`.
    fn list_key(self) -> &'static str {
        match self {
            Self::Profiles => "profiles",
            Self::SceneCollections => "sceneCollections",
        }
    }

    /// Key holding the currently selected name, e.g. `"currentProfileName"`.
    fn current_key(self) -> &'static str {
        match self {
            Self::Profiles => "currentProfileName",
            Self::SceneCollections => "currentSceneCollectionName",
        }
    }
}

/// The names and the current selection in a listing reply. A missing part is
/// logged and comes back empty: listings are secondary information.
pub fn named_listing(response: &Value, kind: ListingKind) -> (Vec<String>, String) {
    let names = extract_string_array(response, kind.list_key()).unwrap_or_else(|_| {
        warn!(
            "Malformed {} response: missing `{}`",
            kind.request_name(),
            kind.list_key()
        );
        Vec::new()
    });
    let current = response
        .get(kind.current_key())
        .and_then(|s| s.as_str())
        .unwrap_or_else(|| {
            warn!(
                "Malformed {} response: missing `{}`",
                kind.request_name(),
                kind.current_key()
            );
            ""
        })
        .to_string();
    (names, current)
}

/// Whether an output (stream or recording) is running, per a status or toggle
/// reply.
pub fn output_active(response: &Value) -> Option<bool> {
    response.get("outputActive").and_then(|b| b.as_bool())
}

/// [`output_active`] for a status reply that may not have arrived: `false`,
/// logged, when it did not or did not say.
pub fn output_active_or_false(response: Option<&Value>, request_name: &str) -> bool {
    response.and_then(output_active).unwrap_or_else(|| {
        warn!("Malformed {request_name} response: missing `outputActive`, defaulting to false");
        false
    })
}

/// [`output_active`] for a toggle reply; logged when it does not say, so the
/// caller can still report that the toggle went through.
pub fn toggled_output_active(response: &Value, output: &str) -> Option<bool> {
    let active = output_active(response);
    if active.is_none() {
        warn!("Malformed toggle response for {output}: missing or invalid outputActive");
    }
    active
}

/// Bytes sent so far by a stream output, from `GetStreamStatus`.
pub fn output_bytes(response: &Value) -> Option<u64> {
    response.get("outputBytes").and_then(|b| b.as_u64())
}

/// Extract `outputDuration` from a `GetStreamStatus`/`GetRecordStatus`
/// response, but only while `outputActive` is true (OBS keeps the last
/// duration around after stopping, which would otherwise look live).
pub fn output_duration_if_active(response: &Value) -> Option<u64> {
    if !output_active(response).unwrap_or(false) {
        return None;
    }
    response.get("outputDuration").and_then(|d| d.as_u64())
}

/// The mute state in a `GetInputMute` reply for `input_name`.
pub fn input_muted(response: &Value, input_name: &str) -> Option<bool> {
    let muted = response.get("inputMuted").and_then(|b| b.as_bool());
    if muted.is_none() {
        warn!("Malformed GetInputMute response for {input_name}: missing `inputMuted`");
    }
    muted
}

/// The linear volume in a `GetInputVolume` reply for `input_name`, if it is a
/// usable multiplier.
pub fn input_volume_mul(response: &Value, input_name: &str) -> Option<f64> {
    let Some(volume_mul) = response.get("inputVolumeMul").and_then(|f| f.as_f64()) else {
        warn!("Malformed GetInputVolume response for {input_name}: missing `inputVolumeMul`");
        return None;
    };
    if !is_valid_multiplier(volume_mul) {
        warn!(
            "Malformed GetInputVolume response for {input_name}: non-finite or negative `inputVolumeMul`"
        );
        return None;
    }
    Some(volume_mul)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn output_duration_if_active_returns_none_when_inactive() {
        let v = serde_json::json!({ "outputActive": false, "outputDuration": 5000 });
        assert_eq!(output_duration_if_active(&v), None);
    }

    #[test]
    fn output_duration_if_active_returns_duration_when_active() {
        let v = serde_json::json!({ "outputActive": true, "outputDuration": 5000 });
        assert_eq!(output_duration_if_active(&v), Some(5000));
    }

    #[test]
    fn output_duration_if_active_defaults_missing_active_to_false() {
        let v = serde_json::json!({ "outputDuration": 5000 });
        assert_eq!(output_duration_if_active(&v), None);
    }

    #[test]
    fn an_unusable_volume_is_dropped() {
        assert_eq!(
            input_volume_mul(&json!({ "inputVolumeMul": -1.0 }), "Mic"),
            None
        );
        assert_eq!(input_volume_mul(&json!({}), "Mic"), None);
        assert_eq!(
            input_volume_mul(&json!({ "inputVolumeMul": 0.5 }), "Mic"),
            Some(0.5)
        );
    }

    #[test]
    fn a_listing_with_missing_parts_comes_back_empty() {
        let (names, current) = named_listing(&json!({}), ListingKind::Profiles);
        assert!(names.is_empty());
        assert_eq!(current, "");
        let (names, current) = named_listing(
            &json!({ "sceneCollections": ["A", "B"], "currentSceneCollectionName": "B" }),
            ListingKind::SceneCollections,
        );
        assert_eq!(names, ["A", "B"]);
        assert_eq!(current, "B");
    }
}
