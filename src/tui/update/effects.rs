//! Daemon round-trips described as data, and running them.

use rust_i18n::t;

use super::outcome::{ActionCtx, ActionOutcome};
use crate::ipc::protocol::ServerCommand;
use crate::tui::gateway::session::TuiEventSession;
use crate::tui::gateway::{
    PaletteOutcome, ReplyStyle, activate_scene_profile, clear_scene_profile,
    dispatch_palette_command, persist_theme_choice, save_and_maybe_activate_scene_profile,
    send_simple_with_target,
};
use crate::tui::model::TuiModel;
use crate::tui::theme::Theme;

/// A daemon round-trip described as data rather than performed on the spot, so
/// that *deciding* what to send stays synchronous, socket-free, and testable
/// with nothing listening.
pub(super) enum DaemonWork {
    /// Send a command that takes no arguments, and report the reply in the
    /// style that suits it.
    Simple(ServerCommand, ReplyStyle),
    /// Send a command naming one target — a scene, profile, collection, or
    /// audio input — and report the reply.
    Targeted(ServerCommand, String),
    /// Re-open this TUI's event session with the daemon.
    RetryConnect,
    /// Run a line typed into the command palette.
    PaletteSubmit(String),
    /// Save the theme just confirmed in the settings view to the config file.
    ApplyTheme(Theme),
    /// Persist the scene profile the editor just built. `editing` names the
    /// profile it was opened on, which the daemon needs in order to move that
    /// entry rather than add a second one when the name has changed.
    SceneProfileSave {
        name: String,
        hidden: Vec<String>,
        editing: Option<String>,
    },
    /// Switch this scene profile on, so only the scenes it does not hide are
    /// left in the list.
    SceneProfileActivate(String),
    /// Switch scene-profile filtering off again.
    SceneProfileClear,
}

impl DaemonWork {
    pub(super) async fn run(self, model: &mut TuiModel, ctx: &ActionCtx<'_>) -> ActionOutcome {
        let socket_path = ctx.socket_path;
        match self {
            DaemonWork::Simple(command, reply) => {
                ActionOutcome::Status(reply.send(socket_path, command).await)
            }
            DaemonWork::Targeted(command, target) => {
                ActionOutcome::Status(send_simple_with_target(socket_path, command, &target).await)
            }
            DaemonWork::RetryConnect => match TuiEventSession::connect(socket_path).await {
                Ok(session) => {
                    model.daemon_link.mark_connected();
                    ctx.session.forward(session);
                    ActionOutcome::status(t!("tui.actions.reconnected"))
                }
                Err(e) => ActionOutcome::status(t!("tui.actions.retry_failed", error = e)),
            },
            DaemonWork::PaletteSubmit(input) => {
                match dispatch_palette_command(socket_path, &input).await {
                    PaletteOutcome::Quit => ActionOutcome::Quit,
                    PaletteOutcome::OpenSettings => {
                        model.open_theme_picker();
                        ActionOutcome::done()
                    }
                    PaletteOutcome::Status(message) => ActionOutcome::Status(message),
                }
            }
            DaemonWork::ApplyTheme(theme) => {
                ActionOutcome::status(persist_theme_choice(ctx.config_path, theme.id).await)
            }
            // One command, including when the name has changed. A save under
            // the new name followed by a delete of the old one would be two
            // rewrites of the config file — and the delete would switch the
            // scene profile off whenever the renamed one is the active one,
            // because a delete of the active profile is supposed to do exactly
            // that. Telling the daemon which entry is being replaced lets it
            // move that entry in place instead.
            //
            // A profile that did not exist before the keypress is switched on
            // by the same keypress: building one and then finding the scene
            // list unchanged is what made this feature look broken. Which
            // saves qualify is decided from the reply, in `tui::gateway`.
            DaemonWork::SceneProfileSave {
                name,
                hidden,
                editing,
            } => ActionOutcome::Status(
                save_and_maybe_activate_scene_profile(
                    socket_path,
                    &name,
                    &hidden,
                    editing.as_deref(),
                )
                .await,
            ),
            DaemonWork::SceneProfileActivate(name) => {
                ActionOutcome::Status(activate_scene_profile(socket_path, &name).await)
            }
            DaemonWork::SceneProfileClear => {
                ActionOutcome::Status(clear_scene_profile(socket_path).await)
            }
        }
    }
}

/// Where an action is handled: it is either finished already, or it needs a
/// round-trip to the daemon.
///
/// Which of the two an action is gets stated once, in [`dispatch`], whose
/// match is exhaustive: a newly added `TuiAction` fails to compile until it is
/// placed. Several lists kept in step by hand, meeting at a runtime `expect`,
/// would either kill the TUI on the first keypress or swallow the key whenever
/// one of them was forgotten.
pub(super) enum Dispatched {
    Done(ActionOutcome),
    Daemon(DaemonWork),
}

/// Nothing more to do — the action was a pure model update.
pub(super) fn done() -> Dispatched {
    Dispatched::Done(ActionOutcome::done())
}

pub(super) fn daemon(work: DaemonWork) -> Dispatched {
    Dispatched::Daemon(work)
}
