use std::collections::HashSet;

use crate::error::ObsctlError;
use crate::obs::validation::validate_obs_name;
use serde_json::Value;
use tracing::warn;

/// Extract and validate an array of named OBS resources.
///
/// - Requires `list_key` to be present as an array.
/// - Reads `name_key` from each object. A missing or non-string field is skipped.
/// - Keeps surrounding spaces. Blank names, control characters, over-long
///   names, and duplicates are skipped.
/// - One skipped entry does not fail the list. A missing list does.
pub fn extract_resource_names(
    value: &Value,
    list_key: &str,
    name_key: &str,
) -> Result<Vec<String>, ObsctlError> {
    collect_unique_names(value, list_key, |item| {
        item.as_object()
            .and_then(|obj| obj.get(name_key))
            .and_then(Value::as_str)
    })
}

/// Extract and validate an array of plain string values (e.g. profile
/// names). Unlike `extract_resource_names`, entries are raw JSON strings
/// rather than `{ name_key: "..." }` objects.
pub fn extract_string_array(value: &Value, list_key: &str) -> Result<Vec<String>, ObsctlError> {
    collect_unique_names(value, list_key, Value::as_str)
}

/// The part both extractors have in common: require `list_key` to be an
/// array, pull one name out of each entry with `read_name`, and keep the
/// names [`validate_obs_name`] accepts.
///
/// An entry that cannot be read, that fails validation, or that repeats a
/// name already kept is counted and skipped. The caller still gets every
/// usable name. A missing list is the one failure left: there is nothing
/// to keep.
fn collect_unique_names<'a>(
    value: &'a Value,
    list_key: &str,
    read_name: impl Fn(&'a Value) -> Option<&'a str>,
) -> Result<Vec<String>, ObsctlError> {
    let list = value
        .get(list_key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            ObsctlError::ObsRequestFailed(format!("missing or invalid '{list_key}' payload"))
        })?;

    let mut names = Vec::with_capacity(list.len());
    let mut seen = HashSet::new();
    let mut rejected = 0usize;

    for item in list {
        let Some(raw) = read_name(item) else {
            rejected += 1;
            continue;
        };
        let name = match validate_obs_name(raw) {
            Ok(name) => name,
            Err(_) => {
                rejected += 1;
                continue;
            }
        };
        let owned = name.to_string();
        if !seen.insert(owned.clone()) {
            rejected += 1;
            continue;
        }
        names.push(owned);
    }

    if rejected > 0 {
        warn!(
            "{}",
            rust_i18n::t!("obs.names.skipped", count = rejected, list = list_key)
        );
    }

    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::extract_resource_names;
    use crate::support::validation::MAX_TARGET_TOKEN_LENGTH;
    use serde_json::json;

    #[test]
    fn extract_resource_names_skips_control_characters() {
        let payload = json!({
            "inputs": [
                { "inputName": "Mic\t1" },
                { "inputName": "Desktop" }
            ]
        });
        let names = extract_resource_names(&payload, "inputs", "inputName").unwrap();
        assert_eq!(names, vec!["Desktop".to_string()]);
    }

    #[test]
    fn extract_resource_names_skips_excessive_length() {
        let name = "a".repeat(MAX_TARGET_TOKEN_LENGTH + 1);
        let payload = json!({
            "inputs": [
                { "inputName": name },
                { "inputName": "Mic" }
            ]
        });
        let names = extract_resource_names(&payload, "inputs", "inputName").unwrap();
        assert_eq!(names, vec!["Mic".to_string()]);
    }

    #[test]
    fn extract_resource_names_skips_duplicates() {
        let payload = json!({
            "scenes": [
                { "sceneName": "Main" },
                { "sceneName": "Main" },
                { "sceneName": "BRB" }
            ]
        });
        let names = extract_resource_names(&payload, "scenes", "sceneName").unwrap();
        assert_eq!(names, vec!["Main".to_string(), "BRB".to_string()]);
    }

    #[test]
    fn extract_resource_names_skips_a_missing_name_field() {
        let payload = json!({
            "inputs": [ { "wrongField": "Mic" }, { "inputName": "Desktop" } ]
        });
        let names = extract_resource_names(&payload, "inputs", "inputName").unwrap();
        assert_eq!(names, vec!["Desktop".to_string()]);
    }

    #[test]
    fn extract_resource_names_rejects_a_missing_list() {
        assert!(extract_resource_names(&json!({}), "scenes", "sceneName").is_err());
    }

    #[test]
    fn extract_string_array_parses_plain_strings() {
        let payload = json!({ "profiles": ["Default", "Streaming"] });
        let names = super::extract_string_array(&payload, "profiles").unwrap();
        assert_eq!(names, vec!["Default".to_string(), "Streaming".to_string()]);
    }

    #[test]
    fn extract_string_array_skips_non_string_entries() {
        let payload = json!({ "profiles": ["Default", 5] });
        let names = super::extract_string_array(&payload, "profiles").unwrap();
        assert_eq!(names, vec!["Default".to_string()]);
    }

    #[test]
    fn extract_string_array_skips_duplicates() {
        let payload = json!({ "profiles": ["Default", "Default", "Streaming"] });
        let names = super::extract_string_array(&payload, "profiles").unwrap();
        assert_eq!(names, vec!["Default".to_string(), "Streaming".to_string()]);
    }

    /// A scene OBS spells with a trailing space is a different scene from the
    /// trimmed form. One unusable sibling must not drop the rest of the list.
    #[test]
    fn extract_resource_names_keeps_spaced_names_and_skips_bad_ones() {
        let over_long = "a".repeat(MAX_TARGET_TOKEN_LENGTH + 1);
        let payload = json!({
            "scenes": [
                { "sceneName": "Main" },
                { "sceneName": "Intro " },
                { "sceneName": over_long },
                { "sceneName": "Bad\nName" },
                { "sceneName": "Intro " }
            ]
        });
        let names = extract_resource_names(&payload, "scenes", "sceneName").unwrap();
        assert_eq!(names, vec!["Main".to_string(), "Intro ".to_string()]);
    }
}
