//! Scenes and obsctl scene profiles as clients see them.

use serde::{Deserialize, Serialize};

/// One obsctl scene profile — a named set of scene-visibility choices — as
/// clients see it. Nothing to do with an OBS profile, which is what
/// [`ObsSnapshot::profiles`] holds.
///
/// It lives here, beside the rest of the snapshot, because `snapshot` is the
/// one module both the daemon and the TUI are allowed to import: the TUI needs
/// the hidden lists to open the profile editor with the right rows already
/// marked, and fetching them separately would let the editor disagree with the
/// scene list it is drawn over.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SceneProfileState {
    pub name: String,
    /// Scene names this profile hides, spelled as OBS spells them.
    pub hidden: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SceneState {
    pub name: String,
    pub alias: Option<String>,
    pub shortcut: Option<String>,
    pub group: Option<String>,
    pub active: bool,
    pub hidden: bool,
}
