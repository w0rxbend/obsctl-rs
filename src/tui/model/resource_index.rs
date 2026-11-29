//! The resource names the log pane tints. Cached in the model and rebuilt
//! with every snapshot.

use crate::obs::state::ObsSnapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// What kind of OBS resource a name in the log pane refers to.
pub(crate) enum LogResourceKind {
    Scene,
    Audio,
    Profile,
    Collection,
}

/// The resource names the log pane tints, paired with what kind of thing each
/// one names.
///
/// The entries are non-empty, case-insensitively unique, and ordered
/// longest-name-first so that `highlight_message`'s greedy prefix match never
/// picks a shorter name that prefixes a longer one — with "main" before
/// "main-cam", the text "main-cam" would be tinted as "main" plus a stray
/// "-cam". That ordering used to be an unwritten side effect of the function
/// that built the list; naming the type is what lets the invariant be stated
/// (and tested) in one place.
///
/// The names are owned `String`s rather than borrows of the snapshot because
/// the index is cached inside [`TuiModel`], and a borrowing index would make
/// the model self-referential.
#[derive(Clone, Debug, Default)]
pub(crate) struct ResourceIndex(Vec<(String, LogResourceKind)>);

impl ResourceIndex {
    /// Build the index from the daemon's latest snapshot (`None` before the
    /// first one arrives, which yields an empty index).
    pub(crate) fn from_snapshot(snapshot: Option<&ObsSnapshot>) -> Self {
        let mut resources: Vec<(String, LogResourceKind)> = Vec::new();
        if let Some(snapshot) = snapshot {
            for scene in &snapshot.scenes {
                resources.push((scene.name.clone(), LogResourceKind::Scene));
                if let Some(alias) = scene.alias.as_deref() {
                    resources.push((alias.to_string(), LogResourceKind::Scene));
                }
            }
            for input in &snapshot.audio_inputs {
                resources.push((input.name.clone(), LogResourceKind::Audio));
                if let Some(alias) = input.alias.as_deref() {
                    resources.push((alias.to_string(), LogResourceKind::Audio));
                }
            }
            resources.extend(
                snapshot
                    .profiles
                    .iter()
                    .map(|profile| (profile.clone(), LogResourceKind::Profile)),
            );
            resources.extend(
                snapshot
                    .scene_collections
                    .iter()
                    .map(|collection| (collection.clone(), LogResourceKind::Collection)),
            );
        }
        resources.retain(|(name, _)| !name.is_empty());
        resources.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        resources.dedup_by(|left, right| left.0.eq_ignore_ascii_case(&right.0));
        Self(resources)
    }

    /// The indexed names, longest first — see the type's invariant.
    pub(crate) fn entries(&self) -> &[(String, LogResourceKind)] {
        &self.0
    }
}
