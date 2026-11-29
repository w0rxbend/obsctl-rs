//! Turning a [`TuiAction`] into a change to the model, and — when the action
//! is one the daemon has to answer — into the round-trip that answers it.
//!
//! One exhaustive [`dispatch`] decides which of the two an action is, so the
//! keyboard, the mouse, and the command palette all meet in a single list
//! rather than in three that have to be kept in step.

use rust_i18n::t;

mod audio;
mod effects;
mod navigation;
mod outcome;
mod scene_profile;

use self::audio::{adjust_focused_volume, volume_delta};
use self::effects::{DaemonWork, Dispatched, daemon, done};
use self::navigation::activate_focused;
pub(in crate::tui) use self::outcome::{ActionCtx, ActionOutcome};
use self::scene_profile::scene_profile_action;
use crate::{
    ipc::protocol::ServerCommand,
    tui::{
        action::TuiAction,
        gateway::ReplyStyle,
        model::{CommandPaletteState, FocusPanel, SceneProfileCycle, TuiModel},
    },
};

pub(super) async fn handle_action(
    action: TuiAction,
    model: &mut TuiModel,
    ctx: &ActionCtx<'_>,
) -> ActionOutcome {
    // Only the two bookkeeping actions extend a half-typed sequence;
    // everything else completes (or abandons) it, which is what takes the
    // which-key overlay back down.
    let keeps_pending = matches!(action, TuiAction::PushCount(_) | TuiAction::SetPending(_));
    let outcome = run_action(action, model, ctx).await;
    if !keeps_pending {
        model.clear_pending();
    }
    outcome
}

/// Run one action: classify it, then await the daemon if that is what it
/// turned out to need.
async fn run_action(action: TuiAction, model: &mut TuiModel, ctx: &ActionCtx<'_>) -> ActionOutcome {
    match dispatch(action, model, ctx) {
        Dispatched::Done(outcome) => outcome,
        Dispatched::Daemon(work) => work.run(model, ctx).await,
    }
}

/// Apply `action` to the model and say what, if anything, still has to be
/// sent to the daemon.
///
/// Synchronous and socket-free by construction: everything that needs the
/// daemon comes back as a [`DaemonWork`] value for [`run_action`] to await, so
/// this whole classification can be exercised in unit tests with no daemon
/// running. The match is exhaustive on purpose — no wildcard arm — because
/// that is what makes the single list above trustworthy.
fn dispatch(action: TuiAction, model: &mut TuiModel, ctx: &ActionCtx<'_>) -> Dispatched {
    match action {
        // --- leaving, and the vim bookkeeping keys ---
        TuiAction::Quit => Dispatched::Done(ActionOutcome::Quit),
        TuiAction::SetPending(pending) => {
            model.pending = pending;
            done()
        }
        TuiAction::ClearPending => {
            model.cancel();
            done()
        }
        TuiAction::PushCount(digit) => {
            model.push_count(digit);
            done()
        }

        // --- the command line ---
        TuiAction::OpenPalette { prefix, seed } => {
            model.open_palette(prefix, seed);
            done()
        }
        TuiAction::ClosePalette => {
            model.command_palette.close();
            done()
        }
        TuiAction::PaletteChar(c) => {
            model.edit_palette(|palette| palette.input.push(c));
            done()
        }
        TuiAction::PaletteBackspace => {
            model.edit_palette(|palette| {
                palette.input.pop();
            });
            done()
        }
        TuiAction::PaletteClear => {
            model.edit_palette(CommandPaletteState::clear_to_prefix);
            done()
        }
        TuiAction::PaletteDeleteWord => {
            model.edit_palette(CommandPaletteState::delete_word);
            done()
        }
        TuiAction::CompleteNext => {
            model.command_palette.cycle_next();
            done()
        }
        TuiAction::CompletePrev => {
            model.command_palette.cycle_prev();
            done()
        }
        // The line is taken and the palette closed before the round-trip, so
        // the daemon's reply lands on a command line the user has finished
        // with rather than one they have started retyping.
        TuiAction::PaletteSubmit => {
            let input = model.command_palette.input.clone();
            model.command_palette.close();
            daemon(DaemonWork::PaletteSubmit(input))
        }

        // --- panel focus ---
        TuiAction::FocusScenes => {
            model.focus = FocusPanel::Scenes;
            done()
        }
        TuiAction::FocusAudio => {
            model.focus = FocusPanel::Audio;
            done()
        }
        TuiAction::FocusProfiles => {
            model.focus = FocusPanel::Profiles;
            done()
        }
        TuiAction::FocusCollections => {
            model.focus = FocusPanel::Collections;
            done()
        }
        TuiAction::FocusPaneLeft => {
            model.focus = model.focus.left();
            done()
        }
        TuiAction::FocusPaneRight => {
            model.focus = model.focus.right();
            done()
        }
        TuiAction::FocusPaneUp => {
            model.focus = model.focus.up();
            done()
        }
        TuiAction::FocusPaneDown => {
            model.focus = model.focus.down();
            done()
        }
        TuiAction::FocusPaneNext => {
            model.focus = model.focus.next();
            done()
        }
        TuiAction::FocusPanePrev => {
            model.focus = model.focus.prev();
            done()
        }

        // --- motions ---
        TuiAction::NavUp(rows) => {
            model.nav_up(rows);
            done()
        }
        TuiAction::NavDown(rows) => {
            model.nav_down(rows);
            done()
        }
        TuiAction::NavTop => {
            model.nav_top();
            done()
        }
        TuiAction::NavBottom => {
            model.nav_bottom();
            done()
        }
        TuiAction::NavHalfPageUp => {
            model.nav_up(ctx.hits.half_page(model));
            done()
        }
        TuiAction::NavHalfPageDown => {
            model.nav_down(ctx.hits.half_page(model));
            done()
        }
        TuiAction::SelectIndex(panel, index) => {
            model.focus = panel;
            model.set_panel_cursor(panel, index);
            done()
        }
        TuiAction::LogScrollUp(lines) => {
            let visible = usize::from(ctx.hits.logs.height.saturating_sub(2));
            model.scroll_logs_up(lines, visible);
            done()
        }
        TuiAction::LogScrollDown(lines) => {
            model.scroll_logs_down(lines);
            done()
        }

        // --- acting on the focused row ---
        TuiAction::Activate => activate_focused(model),
        TuiAction::ActivateIndex(panel, index) => {
            model.focus = panel;
            model.set_panel_cursor(panel, index);
            activate_focused(model)
        }
        TuiAction::ToggleMute => match model.focused_audio().map(|a| a.name.clone()) {
            Some(name) => daemon(DaemonWork::Targeted(ServerCommand::ToggleMute, name)),
            None => done(),
        },
        TuiAction::VolumeDown(steps) => {
            adjust_focused_volume(model, ctx.vol_tx, -volume_delta(steps));
            done()
        }
        TuiAction::VolumeUp(steps) => {
            adjust_focused_volume(model, ctx.vol_tx, volume_delta(steps));
            done()
        }

        // --- appearance and the settings view ---
        TuiAction::ToggleIcons => {
            model.appearance.show_icons = !model.appearance.show_icons;
            let key = if model.appearance.show_icons {
                "tui.actions.icons_on"
            } else {
                "tui.actions.icons_off"
            };
            Dispatched::Done(ActionOutcome::status(t!(key)))
        }
        TuiAction::ToggleAdvancedUi => {
            model.appearance.advanced_ui = !model.appearance.advanced_ui;
            let key = if model.appearance.advanced_ui {
                "tui.actions.advanced_ui_on"
            } else {
                "tui.actions.advanced_ui_off"
            };
            Dispatched::Done(ActionOutcome::status(t!(key)))
        }
        TuiAction::OpenSettings => {
            model.open_theme_picker();
            done()
        }
        TuiAction::CloseSettings => {
            model.cancel_theme_picker();
            done()
        }
        TuiAction::SettingsSelect(index) => {
            model.preview_theme(index);
            done()
        }
        TuiAction::ApplySettingsTheme => daemon(DaemonWork::ApplyTheme(model.apply_theme_picker())),

        // --- send this to the daemon and report what it said ---
        //
        // One row each, and the row is the whole implementation: these eight
        // used to be a separate lookup table consulted before the match, which
        // is one more list to keep in step for no gain.
        TuiAction::ReloadConfig => simple(ServerCommand::ReloadConfig, ReplyStyle::Acknowledge),
        TuiAction::DumpConfig => simple(ServerCommand::DumpConfig, ReplyStyle::Acknowledge),
        TuiAction::ToggleStream => simple(ServerCommand::ToggleStream, ReplyStyle::Acknowledge),
        TuiAction::ToggleRecord => simple(ServerCommand::ToggleRecord, ReplyStyle::Acknowledge),
        TuiAction::ReconnectObs => simple(ServerCommand::ReconnectObs, ReplyStyle::Acknowledge),
        TuiAction::ValidateConfig => simple(ServerCommand::ValidateConfig, ReplyStyle::ShowPayload),
        TuiAction::ObsStatus => simple(ServerCommand::GetObsStatus, ReplyStyle::ShowPayload),
        TuiAction::ServerStatus => simple(ServerCommand::GetServerStatus, ReplyStyle::ShowPayload),
        TuiAction::RetryConnect => daemon(DaemonWork::RetryConnect),

        // --- the scene-profile editor ---
        //
        // Every one of these is a pure model update except the four that
        // change what is stored on disk, and those close the modal first: the
        // daemon answers with a fresh snapshot, and the scene list the user
        // came back to is what shows the result.
        TuiAction::OpenSceneProfiles => {
            model.open_scene_profiles();
            done()
        }
        // The one scene-profile action that needs no modal: it reads the
        // cycle's next step off the snapshot and sends it. The status line it
        // produces is the same one the picker's `a` and the palette's
        // `:scene-profile` produce, so switching profiles reads the same
        // whichever way the user reached it.
        TuiAction::SceneProfileCycleNext => match model.next_scene_profile() {
            SceneProfileCycle::Activate(name) => daemon(DaemonWork::SceneProfileActivate(name)),
            SceneProfileCycle::Baseline => daemon(DaemonWork::SceneProfileClear),
            SceneProfileCycle::Undefined => Dispatched::Done(ActionOutcome::status(
                t!("tui.panels.scene_profiles.none_defined").into_owned(),
            )),
        },
        TuiAction::CloseSceneProfiles => {
            model.close_scene_profiles();
            done()
        }
        TuiAction::SceneProfile(action) => scene_profile_action(action, model),
    }
}

fn simple(command: ServerCommand, reply: ReplyStyle) -> Dispatched {
    daemon(DaemonWork::Simple(command, reply))
}

#[cfg(test)]
mod tests;
