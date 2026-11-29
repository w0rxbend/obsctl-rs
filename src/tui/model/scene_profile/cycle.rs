//! Where the scene-profile cycle key goes next.

use super::catalog::SceneCatalog;

/// What the scene-profile cycle key does next, decided by [`next`] and
/// carried out by the action layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SceneProfileCycle {
    /// The config defines no scene profiles, so there is nothing to cycle
    /// through and the keypress has only an explanation to offer.
    Undefined,
    /// Switch this profile on.
    Activate(String),
    /// Switch scene-profile filtering off, leaving each scene's own `hidden:`
    /// setting to decide again.
    Baseline,
}

/// Where the next press of the cycle key goes, given what is switched on now.
pub fn next(catalog: &SceneCatalog) -> SceneProfileCycle {
    let profiles = catalog.profiles;
    if profiles.is_empty() {
        return SceneProfileCycle::Undefined;
    }
    match catalog.active_index() {
        // Past the last profile is the baseline, not a wrap straight back
        // to the first.
        Some(index) if index + 1 >= profiles.len() => SceneProfileCycle::Baseline,
        Some(index) => SceneProfileCycle::Activate(profiles[index + 1].name.clone()),
        // Either nothing is switched on, or what is switched on names a
        // profile the config no longer defines — a config edited out from
        // under the daemon. Both start the cycle from the top.
        None => SceneProfileCycle::Activate(profiles[0].name.clone()),
    }
}
