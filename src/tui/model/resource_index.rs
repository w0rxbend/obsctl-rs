//! The resource names the log pane tints. Cached in the model and rebuilt
//! with every snapshot.

use std::collections::{HashMap, HashSet};

use crate::snapshot::ObsSnapshot;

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
/// The entries are non-empty, unique under ASCII case-folding (the first
/// snapshot occurrence wins, even when another equal-length name sits between
/// the two), and ordered longest-name-first so that `highlight_message`'s
/// greedy prefix match never picks a shorter name that prefixes a longer one
/// — with "main" before "main-cam", the text "main-cam" would be tinted as
/// "main" plus a stray "-cam". Naming the type is what lets that ordering be
/// stated (and tested) in one place, rather than left as an unwritten side
/// effect of the function that builds the list.
///
/// `by_first_byte` repeats that longest-first order per bucket. The
/// highlighter walks only the bucket for the candidate's first byte, so a
/// line is not compared with every resource.
///
/// The names are owned `String`s rather than borrows of the snapshot because
/// the index is cached inside [`TuiModel`], and a borrowing index would make
/// the model self-referential.
#[derive(Clone, Debug, Default)]
pub(crate) struct ResourceIndex {
    entries: Vec<(String, LogResourceKind)>,
    by_first_byte: HashMap<u8, Vec<usize>>,
}

impl ResourceIndex {
    /// Build the index from the daemon's latest snapshot (`None` before the
    /// first one arrives, which yields an empty index).
    pub(crate) fn from_snapshot(snapshot: Option<&ObsSnapshot>) -> Self {
        let mut entries: Vec<(String, LogResourceKind)> = Vec::new();
        if let Some(snapshot) = snapshot {
            for scene in &snapshot.scenes {
                entries.push((scene.name.clone(), LogResourceKind::Scene));
                if let Some(alias) = scene.alias.as_deref() {
                    entries.push((alias.to_string(), LogResourceKind::Scene));
                }
            }
            for input in &snapshot.audio_inputs {
                entries.push((input.name.clone(), LogResourceKind::Audio));
                if let Some(alias) = input.alias.as_deref() {
                    entries.push((alias.to_string(), LogResourceKind::Audio));
                }
            }
            entries.extend(
                snapshot
                    .profiles
                    .iter()
                    .map(|profile| (profile.clone(), LogResourceKind::Profile)),
            );
            entries.extend(
                snapshot
                    .scene_collections
                    .iter()
                    .map(|collection| (collection.clone(), LogResourceKind::Collection)),
            );
        }
        entries.retain(|(name, _)| !name.is_empty());
        dedup_ascii_case(&mut entries);
        entries.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        let by_first_byte = bucket_by_first_byte(&entries);
        Self {
            entries,
            by_first_byte,
        }
    }

    /// The indexed names, longest first — see the type's invariant.
    #[cfg(test)]
    pub(crate) fn entries(&self) -> &[(String, LogResourceKind)] {
        &self.entries
    }

    /// Names that can match a candidate starting with `first_byte`, longest first.
    pub(crate) fn candidates(
        &self,
        first_byte: u8,
    ) -> impl Iterator<Item = &(String, LogResourceKind)> {
        self.by_first_byte
            .get(&ascii_bucket(first_byte))
            .into_iter()
            .flatten()
            .map(|&index| &self.entries[index])
    }
}

fn dedup_ascii_case(entries: &mut Vec<(String, LogResourceKind)>) {
    let mut seen = HashSet::new();
    entries.retain(|(name, _)| seen.insert(name.to_ascii_lowercase()));
}

fn bucket_by_first_byte(entries: &[(String, LogResourceKind)]) -> HashMap<u8, Vec<usize>> {
    let mut buckets: HashMap<u8, Vec<usize>> = HashMap::new();
    for (index, (name, _)) in entries.iter().enumerate() {
        let Some(&byte) = name.as_bytes().first() else {
            continue;
        };
        buckets.entry(ascii_bucket(byte)).or_default().push(index);
    }
    buckets
}

fn ascii_bucket(byte: u8) -> u8 {
    byte.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use crate::snapshot::{AudioState, ObsSnapshot, SceneState};

    use super::*;

    #[test]
    fn drops_case_insensitive_duplicates_that_sorting_does_not_make_adjacent() {
        let snapshot = ObsSnapshot {
            scenes: vec![
                SceneState {
                    name: "Main".into(),
                    ..SceneState::default()
                },
                SceneState {
                    name: "Cam1".into(),
                    ..SceneState::default()
                },
            ],
            audio_inputs: vec![AudioState {
                name: "main".into(),
                ..AudioState::default()
            }],
            ..ObsSnapshot::default()
        };

        let index = ResourceIndex::from_snapshot(Some(&snapshot));
        let mains: Vec<_> = index
            .entries()
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("main"))
            .collect();

        assert_eq!(mains.len(), 1, "both Main and main survived: {mains:?}");
        assert_eq!(mains[0].0, "Main");
        assert_eq!(mains[0].1, LogResourceKind::Scene);
        assert!(index.entries().iter().any(|(name, _)| name == "Cam1"));
    }
}
