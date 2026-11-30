//! Commands that act on OBS: scenes, profiles, collections, audio, outputs.

use serde_json::Value;
use tracing::info;

use super::CommandExecutor;
use super::reply::{message_reply, volume_reply};
use crate::domain::aliases::resolve;
use crate::domain::names::ResourceKind;
use crate::domain::volume::percent_to_mul;
use crate::error::ObsctlError;
use crate::error::Result;
use crate::ipc::protocol::reply_action;
use crate::obs::client::ObsClient;
use crate::obs::queries::{self, ListingKind, Output};
use crate::obs::requests;
use crate::server::commands::args::{required_string, required_u8_percentage};
use crate::snapshot::ObsSnapshot;

impl CommandExecutor {
    pub(super) async fn cmd_set_scene(&self, args: &Value) -> Result<Value> {
        let target = required_string(args, "target")?;
        let client = self.require_obs().await?;
        let entries = self.state.scene_aliases().await;

        let resolved = resolve(&target, &entries, ResourceKind::Scene)?;
        let obs_name = resolved.name.clone();

        client
            .request(requests::set_current_program_scene(&obs_name)?)
            .await?;
        info!("Scene set to: {obs_name}");
        let message = format!("scene set: {obs_name}");
        message_reply(reply_action::SCENE_SET, message, Some(obs_name))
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

        let known = self
            .state
            .read(|snapshot| {
                (selection.known_names)(snapshot)
                    .iter()
                    .any(|name| name == &target)
            })
            .await;
        if !known {
            // Not `ObsRequestFailed`: no request was made, the name is simply
            // not one OBS knows. Scenes and audio inputs report the same class
            // of mistake through their own not-found codes.
            return Err((selection.not_found)(target));
        }

        queries::select(&client, selection.kind, &target).await?;
        info!("{} set to: {target}", selection.label);
        let message = format!("{} set: {target}", selection.lowercase_label);
        message_reply(selection.action, message, Some(target))
    }

    pub(super) async fn cmd_set_mute(&self, args: &Value, muted: bool) -> Result<Value> {
        let client = self.require_obs().await?;
        let obs_name = self.resolve_audio_target(args).await?;

        client
            .request(requests::set_input_mute(&obs_name, muted)?)
            .await?;
        let (action, word) = if muted {
            (reply_action::MUTED, "muted")
        } else {
            (reply_action::UNMUTED, "unmuted")
        };
        let message = format!("{word}: {obs_name}");
        message_reply(action, message, Some(obs_name))
    }

    pub(super) async fn cmd_toggle_mute(&self, args: &Value) -> Result<Value> {
        let client = self.require_obs().await?;
        let obs_name = self.resolve_audio_target(args).await?;

        client
            .request(requests::toggle_input_mute(&obs_name)?)
            .await?;
        let message = format!("mute toggled: {obs_name}");
        message_reply(reply_action::MUTE_TOGGLED, message, Some(obs_name))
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
        volume_reply(obs_name, percent)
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

        Ok(resolve(&target, &entries, ResourceKind::AudioInput)?
            .name
            .clone())
    }

    pub(super) async fn cmd_toggle_stream(&self) -> Result<Value> {
        self.toggle_output(Output::Stream, "streaming").await
    }

    pub(super) async fn cmd_toggle_record(&self) -> Result<Value> {
        self.toggle_output(Output::Record, "recording").await
    }

    /// Flip a stream or recording output and report where it ended up.
    ///
    /// OBS answers a toggle with the resulting `outputActive`, so the reply can
    /// say "started"/"stopped" rather than the ambiguous "toggled" — which is
    /// kept only for the case where OBS sends a reply we cannot read.
    async fn toggle_output(&self, which: Output, output: &str) -> Result<Value> {
        let client = self.require_obs().await?;
        let reported = queries::toggle_output(&client, which, output).await?;
        let (action, state) = output_reply(which, reported);

        info!("{output} {state}");
        message_reply(action, format!("{output} {state}"), None)
    }

    pub(super) async fn require_obs(&self) -> Result<ObsClient> {
        self.obs.require().await
    }
}

/// The parts that differ between "set the current profile" and "set the
/// current scene collection": where the known names live in the snapshot, how
/// which OBS selection to change, which error says the name is unknown, and how to
/// name the thing in a message.
struct NamedSelection {
    known_names: fn(&ObsSnapshot) -> &[String],
    kind: ListingKind,
    not_found: fn(String) -> ObsctlError,
    label: &'static str,
    lowercase_label: &'static str,
    action: &'static str,
}

impl NamedSelection {
    const PROFILE: Self = Self {
        known_names: |snap| &snap.profiles,
        kind: ListingKind::Profiles,
        not_found: ObsctlError::ProfileNotFound,
        label: "Profile",
        lowercase_label: "profile",
        action: reply_action::PROFILE_SET,
    };

    const SCENE_COLLECTION: Self = Self {
        known_names: |snap| &snap.scene_collections,
        kind: ListingKind::SceneCollections,
        not_found: ObsctlError::SceneCollectionNotFound,
        label: "Scene collection",
        lowercase_label: "scene collection",
        action: reply_action::SCENE_COLLECTION_SET,
    };
}

fn output_reply(which: Output, active: Option<bool>) -> (&'static str, &'static str) {
    match (which, active) {
        (Output::Stream, Some(true)) => (reply_action::STREAMING_STARTED, "started"),
        (Output::Stream, Some(false)) => (reply_action::STREAMING_STOPPED, "stopped"),
        (Output::Stream, None) => (reply_action::STREAMING_TOGGLED, "toggled"),
        (Output::Record, Some(true)) => (reply_action::RECORDING_STARTED, "started"),
        (Output::Record, Some(false)) => (reply_action::RECORDING_STOPPED, "stopped"),
        (Output::Record, None) => (reply_action::RECORDING_TOGGLED, "toggled"),
    }
}
