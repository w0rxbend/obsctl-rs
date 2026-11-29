//! Saving, switching and clearing scene profiles, and what the replies say.

use std::path::Path;

use rust_i18n::t;
use serde_json::Value;

use super::replies::reply_payload;
use super::requests::{checked_target, sanitize_target_arg};
use super::session::send_command;
use crate::domain::result::Result;
use crate::domain::scene_profiles::MAX_HIDDEN_SCENES_PER_PROFILE;
use crate::ipc::protocol::{CommandPayload, ServerCommand, ServerMessage};

/// Save a scene profile: `name`, the scenes it hides, and — when the editor
/// was opened on an existing profile — which entry this is replacing.
///
/// Every name is validated here, before anything reaches the wire, because
/// the daemon rejects the whole payload over a single unusable entry — and a
/// scene name comes from OBS, which does not share obsctl's idea of what a
/// usable name is.
///
/// `rename_from` is passed through untouched apart from that validation: which
/// entry it identifies, and whether the name has changed at all, are questions
/// the daemon answers with its own trim-and-lowercase comparison. Deciding
/// either here is how a stored name with surrounding whitespace used to be
/// read as a rename that had not happened.
pub(in crate::tui) async fn send_save_scene_profile(
    socket_path: &Path,
    name: &str,
    hidden: &[String],
    rename_from: Option<&str>,
) -> std::result::Result<SceneProfileReply, String> {
    let name = checked_target(name)?;
    let rename_from = rename_from.map(checked_target).transpose()?;
    if hidden.len() > MAX_HIDDEN_SCENES_PER_PROFILE {
        return Err(t!(
            "tui.daemon.too_many_hidden_scenes",
            max = MAX_HIDDEN_SCENES_PER_PROFILE.to_string()
        )
        .into_owned());
    }
    let mut scenes = Vec::with_capacity(hidden.len());
    for scene in hidden {
        match sanitize_target_arg(scene) {
            Ok(scene) => scenes.push(scene),
            Err(error) => {
                return Err(t!("tui.daemon.invalid_scene_name", error = error).into_owned());
            }
        }
    }

    let payload = CommandPayload::save_scene_profile(&name, &scenes, rename_from.as_deref());
    scene_profile_reply(send_command(socket_path, payload).await)
}

/// The parts of a scene-profile reply the TUI renders for itself.
///
/// The daemon's `message` field is one English sentence written for the CLI's
/// stdout. Beside it the daemon sends the numbers that sentence leaves out,
/// and those are what make an activation legible: a scene profile is a *deny*
/// list, so the useful thing to say is which profile is on and how many scenes
/// it is taking off the list. Reading them here means the wording can be
/// localized and can differ per call site without the wire message moving.
///
/// The warnings are kept as a count only. Their full text is already on its
/// way to the log panel: the daemon publishes each one on the `logs` topic as
/// it makes the change, and the TUI is subscribed to that topic.
pub(in crate::tui) struct SceneProfileReply {
    /// How many scenes of the ones OBS has this profile takes off the list —
    /// the daemon has already checked its entries against the scene list, so
    /// this is what the user will see disappear, not what the config file
    /// lists.
    pub(super) hidden: usize,
    /// Whether a save added a profile that did not exist a moment ago. Only a
    /// save reply carries this; everything else leaves it `false`.
    pub(super) created: bool,
    /// Whether the profile a save wrote is the one currently in effect. A save
    /// never switches a profile on, but editing the profile that is *already*
    /// on moves the scene list immediately, and the two outcomes need
    /// different sentences. Only a save reply carries this.
    pub(super) active: bool,
    /// How many config-validation warnings this change produced.
    pub(super) warnings: usize,
}

impl SceneProfileReply {
    /// Read the fields out of a reply payload, treating anything missing or
    /// mistyped as absent.
    ///
    /// A reply that has grown or lost a field must not cost the user their
    /// status line — the change still happened, and saying nothing about it is
    /// the failure mode this whole stage exists to remove.
    pub(super) fn parse(result: Option<&Value>) -> Self {
        let field = |key: &str| result.and_then(|value| value.get(key));
        Self {
            hidden: field("hidden")
                .and_then(Value::as_u64)
                .and_then(|count| usize::try_from(count).ok())
                .unwrap_or(0),
            created: field("created").and_then(Value::as_bool).unwrap_or(false),
            active: field("active").and_then(Value::as_bool).unwrap_or(false),
            warnings: field("warnings")
                .and_then(Value::as_array)
                .map_or(0, Vec::len),
        }
    }

    /// A profile was switched on: say which, and how much of the scene list it
    /// just took away.
    pub(in crate::tui) fn activated_line(&self, name: &str) -> String {
        self.line("tui.panels.scene_profiles.activated", name)
    }

    /// A profile that already existed was edited.
    ///
    /// Which of the two sentences is the truthful one turns on whether the
    /// edited profile is the one in effect. It if is not, nothing on the
    /// dashboard moved, and saying so is what stops an unmoved scene list from
    /// reading as a save that did not work. If it *is*, the daemon re-resolved
    /// the scene list from the profile as it wrote it — the rows on screen
    /// changed as the save landed — and the old wording, which claimed the
    /// active profile was unchanged, described a different event from the one
    /// the user just watched happen.
    pub(super) fn saved_line(&self, name: &str) -> String {
        let key = if self.active {
            "tui.panels.scene_profiles.saved_active"
        } else {
            "tui.panels.scene_profiles.saved"
        };
        self.line(key, name)
    }

    /// A profile was created and switched on in the one keypress.
    pub(in crate::tui) fn saved_and_activated_line(&self, name: &str) -> String {
        self.line("tui.panels.scene_profiles.saved_and_activated", name)
    }

    pub(super) fn line(&self, key: &'static str, name: &str) -> String {
        let sentence = t!(key, name = name, count = self.hidden.to_string()).into_owned();
        if self.warnings == 0 {
            return sentence;
        }
        let warnings = t!(
            "tui.panels.scene_profiles.warnings_suffix",
            count = self.warnings.to_string()
        );
        format!("{sentence} {warnings}")
    }
}

/// What a finished save leaves to do.
///
/// The rule lives here, in one readable place, rather than inside the
/// round-trip: a profile the user has *just built* is one they want to see
/// working, so it is switched on; an edit of a profile that already existed is
/// not, because the editor lets someone work on a profile they are not using
/// and swapping the scene list out from under them would be a surprise. The
/// daemon refuses to make that distinction — it cannot tell an edit the user
/// wants applied from one they do not — so it never activates on save and
/// hands back `created` for the client to decide with.
pub(super) enum SaveFollowUp {
    /// Nothing left to send; this is the status line.
    Done(String),
    /// The profile is new — switch to it.
    Activate,
}

pub(super) fn save_follow_up(name: &str, saved: &SceneProfileReply) -> SaveFollowUp {
    if saved.created {
        SaveFollowUp::Activate
    } else {
        SaveFollowUp::Done(saved.saved_line(name))
    }
}

/// Save a scene profile and, when it turns out to be a new one, switch to it.
///
/// Two round-trips on the same socket path rather than one command, because
/// activating on save is a client decision (see [`SaveFollowUp`]) and the
/// server's `save_scene_profile` deliberately does not make it.
pub(in crate::tui) async fn save_and_maybe_activate_scene_profile(
    socket_path: &Path,
    name: &str,
    hidden: &[String],
    rename_from: Option<&str>,
) -> String {
    // Trimmed once up front so the three status lines below quote the name the
    // config file will hold, not whatever spacing the editor's text field was
    // left with. Both sends validate again, which costs nothing: the check is
    // idempotent.
    let name = match checked_target(name) {
        Ok(name) => name,
        Err(line) => return line,
    };
    let saved = match send_save_scene_profile(socket_path, &name, hidden, rename_from).await {
        Ok(reply) => reply,
        Err(line) => return line,
    };
    match save_follow_up(&name, &saved) {
        SaveFollowUp::Done(line) => line,
        SaveFollowUp::Activate => match send_set_scene_profile(socket_path, &name).await {
            Ok(active) => active.saved_and_activated_line(&name),
            // The save happened and stays happened; only the switch failed —
            // the config could have been edited underneath us between the two
            // commands. Reporting a plain success here would leave the user
            // waiting for a scene list that is never going to shrink.
            Err(error) => t!(
                "tui.panels.scene_profiles.activation_failed",
                name = name,
                error = error
            )
            .into_owned(),
        },
    }
}

/// Switch a scene profile on and describe what that did.
///
/// Shared by the picker's `a`, the palette's `:scene-profile <name>`, and the
/// follow-up a freshly created profile gets, so all three report the same
/// event with the same sentence.
pub(in crate::tui) async fn activate_scene_profile(socket_path: &Path, name: &str) -> String {
    match send_set_scene_profile(socket_path, name).await {
        Ok(reply) => reply.activated_line(name),
        Err(line) => line,
    }
}

/// Switch scene-profile filtering off, handing the per-scene `hidden` flags
/// back their say — which is the part a user cannot guess and the line says.
pub(in crate::tui) async fn clear_scene_profile(socket_path: &Path) -> String {
    let payload = CommandPayload::simple(ServerCommand::ClearSceneProfile);
    match reply_payload(send_command(socket_path, payload).await) {
        Ok(_) => t!("tui.panels.scene_profiles.cleared").into_owned(),
        Err(line) => line,
    }
}

async fn send_set_scene_profile(
    socket_path: &Path,
    name: &str,
) -> std::result::Result<SceneProfileReply, String> {
    let name = checked_target(name)?;
    let payload = CommandPayload::with_target(ServerCommand::SetSceneProfile, &name);
    scene_profile_reply(send_command(socket_path, payload).await)
}

fn scene_profile_reply(
    res: Result<ServerMessage>,
) -> std::result::Result<SceneProfileReply, String> {
    reply_payload(res).map(|result| SceneProfileReply::parse(result.as_ref()))
}
