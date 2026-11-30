//! How one OBS event changes the snapshot. Synchronous and transport-free.

use time::OffsetDateTime;

use crate::obs::events::ObsEvent;
use crate::snapshot::{AudioState, ObsSnapshot};

/// Fold one OBS event into the cached snapshot, reporting whether anything
/// actually changed.
///
/// `false` means "identical snapshot" and stops a redundant broadcast: OBS
/// re-announces state the daemon already holds (a scene switched to the one
/// already live, a mute set to the value already set), and every client is
/// woken by a broadcast.
///
/// The `updated_at` stamp is applied here, once, rather than in each arm of
/// [`mutate_snapshot`]. A copy of the line in every arm would leave a new event
/// handler one forgotten line away from changing the snapshot while leaving it
/// claiming it had not changed.
pub(super) fn apply_to_snapshot(snapshot: &mut ObsSnapshot, event: ObsEvent) -> bool {
    let changed = mutate_snapshot(snapshot, event);
    if changed {
        snapshot.updated_at = OffsetDateTime::now_utc();
    }
    changed
}

/// Write `next` into `slot` unless it is already there, answering "did this
/// change anything?".
///
/// Most of [`mutate_snapshot`]'s arms are that same compare-then-assign, and
/// each one written out by hand was a chance to compare one field and assign
/// another, or to answer `true` for a write that changed nothing — which would
/// broadcast an identical snapshot to every connected client.
pub(super) fn set_if_changed<T: PartialEq>(slot: &mut T, next: T) -> bool {
    if *slot == next {
        return false;
    }
    *slot = next;
    true
}

/// Apply `event` to `snapshot`, answering only "did this change anything?".
/// Callers get the timestamp handling from [`apply_to_snapshot`].
fn mutate_snapshot(snapshot: &mut ObsSnapshot, event: ObsEvent) -> bool {
    match event {
        ObsEvent::CurrentProgramSceneChanged { scene_name } => {
            program_scene_changed(snapshot, scene_name)
        }
        // The supervisor answers these with a full refresh, which broadcasts
        // the new snapshot itself. Reporting "changed" here would publish a
        // byte-identical snapshot before the refresh has fetched anything.
        ObsEvent::SceneListChanged => false,
        ObsEvent::InputCreated { input_name } => input_created(snapshot, input_name),
        ObsEvent::InputRemoved { input_name } => input_removed(snapshot, input_name),
        ObsEvent::InputMuteStateChanged { input_name, muted } => {
            input_mute_changed(snapshot, &input_name, muted)
        }
        ObsEvent::InputVolumeChanged {
            input_name,
            volume_mul,
            volume_db,
        } => input_volume_changed(snapshot, &input_name, volume_mul, volume_db),
        ObsEvent::StreamStateChanged { active } => set_if_changed(&mut snapshot.streaming, active),
        ObsEvent::RecordStateChanged { active } => set_if_changed(&mut snapshot.recording, active),
        ObsEvent::CurrentProfileChanged { profile_name } => {
            set_if_changed(&mut snapshot.current_profile, Some(profile_name))
        }
        ObsEvent::ProfileListChanged => false,
        ObsEvent::CurrentSceneCollectionChanged {
            scene_collection_name,
        } => set_if_changed(
            &mut snapshot.current_scene_collection,
            Some(scene_collection_name),
        ),
        ObsEvent::SceneCollectionListChanged => false,
        // High-frequency; don't update the snapshot or broadcast.
        ObsEvent::InputVolumeMeters { .. } => false,
    }
}

/// A scene switch: record the new current scene, and only then re-derive the
/// per-scene `active` flags — they are already correct when the scene did not
/// actually change.
fn program_scene_changed(snapshot: &mut ObsSnapshot, scene_name: String) -> bool {
    if !set_if_changed(&mut snapshot.current_scene, Some(scene_name.clone())) {
        return false;
    }
    for s in snapshot.scenes.iter_mut() {
        s.active = s.name == scene_name;
    }
    true
}

/// A new audio input is appended unless the snapshot already lists it.
fn input_created(snapshot: &mut ObsSnapshot, input_name: String) -> bool {
    if snapshot.audio_inputs.iter().any(|a| a.name == input_name) {
        return false;
    }
    snapshot.audio_inputs.push(AudioState {
        name: input_name,
        ..AudioState::default()
    });
    true
}

/// An input going away drops it from the list; absence is not a change.
fn input_removed(snapshot: &mut ObsSnapshot, input_name: String) -> bool {
    let before = snapshot.audio_inputs.len();
    snapshot.audio_inputs.retain(|a| a.name != input_name);
    snapshot.audio_inputs.len() != before
}

/// A mute event for an input the snapshot knows, unless it re-states the mute
/// it already holds.
fn input_mute_changed(snapshot: &mut ObsSnapshot, input_name: &str, muted: bool) -> bool {
    let Some(input) = snapshot
        .audio_inputs
        .iter_mut()
        .find(|a| a.name == input_name)
    else {
        return false;
    };
    set_if_changed(&mut input.muted, Some(muted))
}

/// A volume event for an input the snapshot knows, unless it re-states the
/// level that input already holds.
///
/// OBS reports both forms, and its dB is rounded rather than exactly
/// `mul_to_db` of its multiplier. Either value differing is a change; the
/// write then keeps what OBS sent, including that rounded dB.
fn input_volume_changed(
    snapshot: &mut ObsSnapshot,
    input_name: &str,
    volume_mul: f64,
    volume_db: f64,
) -> bool {
    let Some(input) = snapshot
        .audio_inputs
        .iter_mut()
        .find(|a| a.name == input_name)
    else {
        return false;
    };
    let changed = input.volume_mul != Some(volume_mul) || input.volume_db != Some(volume_db);
    if changed {
        input.set_level_with_db(volume_mul, volume_db);
    }
    changed
}
