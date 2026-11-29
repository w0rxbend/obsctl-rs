//! Commands that act on OBS: scenes, profiles, collections, audio, outputs.

use serde_json::{Value, json};
use tracing::{info, warn};

use super::CommandExecutor;
use crate::domain::aliases::{resolve, resolve_audio};
use crate::domain::errors::ObsctlError;
use crate::domain::result::Result;
use crate::domain::volume::percent_to_mul;
use crate::obs::client::ObsClient;
use crate::obs::protocol::RequestData;
use crate::obs::requests;
use crate::obs::state::ObsSnapshot;
use crate::server::commands::args::{required_string, required_u8_percentage};

impl CommandExecutor {
    pub(super) async fn cmd_set_scene(&self, args: &Value) -> Result<Value> {
        let target = required_string(args, "target")?;
        let client = self.require_obs().await?;
        let entries = self.state.scene_aliases().await;

        let resolved = resolve(&target, &entries)?;
        let obs_name = resolved.name.clone();

        client
            .request(requests::set_current_program_scene(&obs_name)?)
            .await?;
        info!("Scene set to: {obs_name}");
        Ok(json!({ "message": format!("scene set: {obs_name}") }))
    }

    pub(super) async fn cmd_set_profile(&self, args: &Value) -> Result<Value> {
        self.cmd_set_named_selection(args, NamedSelection::PROFILE)
            .await
    }

    pub(super) async fn cmd_set_scene_collection(&self, args: &Value) -> Result<Value> {
        self.cmd_set_named_selection(args, NamedSelection::SCENE_COLLECTION)
            .await
    }

    /// Switch OBS to a profile or a scene collection.
    ///
    /// Unlike scenes and audio inputs, these two have no aliases or shortcuts,
    /// so the target must already be one of the names in the snapshot. They
    /// differ only in which list is searched, which request is sent, which
    /// not-found error is raised, and what they are called, so those four
    /// live in `selection`.
    async fn cmd_set_named_selection(
        &self,
        args: &Value,
        selection: NamedSelection,
    ) -> Result<Value> {
        let target = required_string(args, "target")?;
        let client = self.require_obs().await?;

        let snap = self.state.snapshot().await;
        let known = (selection.known_names)(&snap).iter().any(|n| n == &target);
        drop(snap);
        if !known {
            // Not `ObsRequestFailed`: no request was made, the name is simply
            // not one OBS knows. Scenes and audio inputs report the same class
            // of mistake through their own not-found codes.
            return Err((selection.not_found)(target));
        }

        client.request((selection.build_request)(&target)?).await?;
        info!("{} set to: {target}", selection.label);
        Ok(json!({ "message": format!("{} set: {target}", selection.lowercase_label) }))
    }

    pub(super) async fn cmd_set_mute(&self, args: &Value, muted: bool) -> Result<Value> {
        let client = self.require_obs().await?;
        let obs_name = self.resolve_audio_target(args).await?;

        client
            .request(requests::set_input_mute(&obs_name, muted)?)
            .await?;
        let action = if muted { "muted" } else { "unmuted" };
        Ok(json!({ "message": format!("{action}: {obs_name}") }))
    }

    pub(super) async fn cmd_toggle_mute(&self, args: &Value) -> Result<Value> {
        let client = self.require_obs().await?;
        let obs_name = self.resolve_audio_target(args).await?;

        client
            .request(requests::toggle_input_mute(&obs_name)?)
            .await?;
        Ok(json!({ "message": format!("mute toggled: {obs_name}") }))
    }

    pub(super) async fn cmd_set_volume(&self, args: &Value) -> Result<Value> {
        let percent = required_u8_percentage(args, "percent")?;
        let client = self.require_obs().await?;
        let obs_name = self.resolve_audio_target(args).await?;

        client
            .request(requests::set_input_volume(
                &obs_name,
                percent_to_mul(percent),
            )?)
            .await?;
        Ok(json!({ "message": format!("volume set to {percent}%: {obs_name}") }))
    }

    /// Turn the caller's `target` — which may be an OBS input name, a
    /// configured alias, or a single-key shortcut — into the name OBS itself
    /// uses. Every audio command starts this way.
    ///
    /// Callers resolve *after* `require_obs`, so that with no OBS connection
    /// the reply is "OBS unavailable" rather than "no such input" — the
    /// snapshot an unreachable daemon holds cannot be trusted to say which
    /// inputs exist.
    async fn resolve_audio_target(&self, args: &Value) -> Result<String> {
        let target = required_string(args, "target")?;
        let entries = self.state.audio_aliases().await;

        Ok(resolve_audio(&target, &entries)?.name.clone())
    }

    pub(super) async fn cmd_toggle_stream(&self) -> Result<Value> {
        self.toggle_output(requests::toggle_stream(), "streaming")
            .await
    }

    pub(super) async fn cmd_toggle_record(&self) -> Result<Value> {
        self.toggle_output(requests::toggle_record(), "recording")
            .await
    }

    /// Flip a stream or recording output and report where it ended up.
    ///
    /// OBS answers a toggle with the resulting `outputActive`, so the reply can
    /// say "started"/"stopped" rather than the ambiguous "toggled" — which is
    /// kept only for the case where OBS sends a reply we cannot read.
    async fn toggle_output(&self, request: RequestData, output: &str) -> Result<Value> {
        let client = self.require_obs().await?;
        let result = client.request(request).await?;

        let state = match result.get("outputActive").and_then(|v| v.as_bool()) {
            Some(true) => "started",
            Some(false) => "stopped",
            None => {
                warn!("Malformed toggle response for {output}: missing or invalid outputActive");
                "toggled"
            }
        };

        info!("{output} {state}");
        Ok(json!({ "message": format!("{output} {state}") }))
    }

    pub(super) async fn require_obs(&self) -> Result<ObsClient> {
        self.obs.require().await
    }
}

/// The parts that differ between "set the current profile" and "set the
/// current scene collection": where the known names live in the snapshot, how
/// to build the OBS request, which error says the name is unknown, and how to
/// name the thing in a message.
struct NamedSelection {
    known_names: fn(&ObsSnapshot) -> &[String],
    build_request: fn(&str) -> Result<RequestData>,
    not_found: fn(String) -> ObsctlError,
    label: &'static str,
    lowercase_label: &'static str,
}

impl NamedSelection {
    const PROFILE: Self = Self {
        known_names: |snap| &snap.profiles,
        build_request: requests::set_current_profile,
        not_found: ObsctlError::ProfileNotFound,
        label: "Profile",
        lowercase_label: "profile",
    };

    const SCENE_COLLECTION: Self = Self {
        known_names: |snap| &snap.scene_collections,
        build_request: requests::set_current_scene_collection,
        not_found: ObsctlError::SceneCollectionNotFound,
        label: "Scene collection",
        lowercase_label: "scene collection",
    };
}
