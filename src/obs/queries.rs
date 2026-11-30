//! Typed reads and writes on an [`ObsClient`]: send the request, decode the
//! reply. What the daemon does when one fails (fail a refresh, degrade a
//! field) is the caller's policy; this module only reports what happened.

use crate::obs::client::ObsClient;
use crate::obs::error::Result;
use crate::obs::requests;
use crate::obs::responses;
pub use crate::obs::responses::ListingKind;
use crate::snapshot::stats::ObsStats;

/// An OBS output that can be started, stopped and asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Stream,
    Record,
}

impl Output {
    fn status_request_name(self) -> &'static str {
        match self {
            Self::Stream => "GetStreamStatus",
            Self::Record => "GetRecordStatus",
        }
    }
}

/// What a status poll learned about an output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputStatus {
    /// `false` when the reply did not say.
    pub active: bool,
    /// Bytes sent so far (streams only).
    pub bytes: Option<u64>,
    /// Elapsed time, only while the output is active.
    pub duration_ms: Option<u64>,
}

pub async fn scene_names(client: &ObsClient) -> Result<Vec<String>> {
    let response = client.request(requests::get_scene_list()).await?;
    responses::scene_names(&response)
}

pub async fn current_program_scene(client: &ObsClient) -> Result<String> {
    let response = client
        .request(requests::get_current_program_scene())
        .await?;
    responses::current_program_scene(&response)
}

pub async fn input_names(client: &ObsClient) -> Result<Vec<String>> {
    let response = client.request(requests::get_input_list()).await?;
    responses::input_names(&response)
}

/// A listing's names and current selection; `Err` only when the request
/// itself failed.
pub async fn named_listing(client: &ObsClient, kind: ListingKind) -> Result<(Vec<String>, String)> {
    let request = match kind {
        ListingKind::Profiles => requests::get_profile_list(),
        ListingKind::SceneCollections => requests::get_scene_collection_list(),
    };
    let response = client.request(request).await?;
    Ok(responses::named_listing(&response, kind))
}

/// Make `name` the current selection of `kind`.
pub async fn select(client: &ObsClient, kind: ListingKind, name: &str) -> Result<()> {
    let request = match kind {
        ListingKind::Profiles => requests::set_current_profile(name)?,
        ListingKind::SceneCollections => requests::set_current_scene_collection(name)?,
    };
    client.request(request).await?;
    Ok(())
}

/// Whether `output` is running; `false`, logged, when OBS did not say.
pub async fn output_active_or_false(client: &ObsClient, output: Output) -> bool {
    let request = match output {
        Output::Stream => requests::get_stream_status(),
        Output::Record => requests::get_record_status(),
    };
    let response = client.request(request).await.ok();
    responses::output_active_or_false(response.as_ref(), output.status_request_name())
}

/// One poll of `output`'s status; `None` when the request failed.
pub async fn output_status(client: &ObsClient, output: Output) -> Option<OutputStatus> {
    let request = match output {
        Output::Stream => requests::get_stream_status(),
        Output::Record => requests::get_record_status(),
    };
    let response = client.request(request).await.ok()?;
    Some(OutputStatus {
        active: responses::output_active(&response).unwrap_or(false),
        bytes: responses::output_bytes(&response),
        duration_ms: responses::output_duration_if_active(&response),
    })
}

/// Toggle `output`; the state it ended in, when OBS said (`label` names the
/// output in the log line for a reply that did not).
pub async fn toggle_output(
    client: &ObsClient,
    output: Output,
    label: &str,
) -> Result<Option<bool>> {
    let request = match output {
        Output::Stream => requests::toggle_stream(),
        Output::Record => requests::toggle_record(),
    };
    let response = client.request(request).await?;
    Ok(responses::toggled_output_active(&response, label))
}

/// One input's mute state and volume. `Err` only when a request cannot be
/// built for `name`; a failed or malformed reply leaves that field `None`.
pub async fn input_state(client: &ObsClient, name: &str) -> Result<(Option<bool>, Option<f64>)> {
    let mute_request = requests::get_input_mute(name)?;
    let volume_request = requests::get_input_volume(name)?;
    // Neither reply is an input to the other. A failed field stays None.
    let (muted, volume_mul) = tokio::join!(
        async {
            client
                .request(mute_request)
                .await
                .ok()
                .and_then(|response| responses::input_muted(&response, name))
        },
        async {
            client
                .request(volume_request)
                .await
                .ok()
                .and_then(|response| responses::input_volume_mul(&response, name))
        },
    );
    Ok((muted, volume_mul))
}

/// OBS performance counters; `Err` when the request failed.
pub async fn stats(client: &ObsClient) -> Result<ObsStats> {
    let response = client.request(requests::get_stats()).await?;
    Ok(responses::stats::decode_stats(&response))
}
