//! Keyboard input: which part of the TUI answers a key (see `KeyMode`), and
//! the per-mode bindings in the submodules.

mod dashboard;
mod disconnected;
mod motion;
mod palette;
mod scene_profile;
mod settings;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use self::dashboard::{main_key, pending_key};
use self::disconnected::disconnected_key;
use self::palette::palette_key;
use self::scene_profile::scene_profile_key;
use self::settings::settings_key;
use crate::tui::action::TuiAction;
use crate::tui::model::{KeyMode, TuiModel};

/// What Esc does right now. The mouse's right-click reuses it, so the two
/// cannot drift apart.
pub(crate) fn escape_action(model: &TuiModel) -> Option<TuiAction> {
    handle_key(model, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
}

pub fn handle_key(model: &TuiModel, key: KeyEvent) -> Option<TuiAction> {
    // The precedence, and why the editor comes before the key sequence, is
    // documented on `KeyMode`.
    match model.key_mode() {
        KeyMode::Palette => palette_key(model, key),
        KeyMode::SceneProfile => model
            .scene_profile
            .as_ref()
            .and_then(|editor| scene_profile_key(editor, key)),
        KeyMode::KeySequence => pending_key(model, key),
        KeyMode::Settings => settings_key(model, key),
        KeyMode::Disconnected => disconnected_key(key),
        KeyMode::Dashboard => main_key(model, key),
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    pub use crate::tui::action::{SceneProfileAction, TuiAction};
    use crate::tui::keymap::LEADER;
    use crate::tui::model::Pending;
    use crate::tui::model::{FocusPanel, SceneProfileStage, TuiModel};

    use super::*;
    use crate::tui::model::View;
    use crossterm::event::KeyEventKind;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl_key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::CONTROL)
    }

    fn ch(c: char) -> KeyEvent {
        key(KeyCode::Char(c))
    }

    /// A model with the daemon link up, which is where every binding but the
    /// disconnected screen's applies.
    fn connected_model() -> TuiModel {
        let mut model = TuiModel::default();
        model.daemon_link.mark_connected();
        model
    }

    /// The disconnected page offers "R to retry, q to quit" and draws neither
    /// the palette nor the which-key popup, so those are the only keys that
    /// do anything there.
    #[test]
    fn the_disconnected_screen_answers_only_retry_and_quit() {
        let model = TuiModel::default();
        assert_eq!(handle_key(&model, ch('R')), Some(TuiAction::RetryConnect));
        assert_eq!(handle_key(&model, ch('q')), Some(TuiAction::Quit));
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('c'))),
            Some(TuiAction::Quit)
        );
        for silent in [
            ch(':'),
            ch('/'),
            ch(' '),
            ch('r'),
            ch('D'),
            ch('P'),
            ch('j'),
        ] {
            assert_eq!(handle_key(&model, silent), None, "{silent:?}");
        }
    }

    /// A palette or sequence left open when the daemon went away is not
    /// drawn on the disconnected page, so it does not take keys there.
    #[test]
    fn a_hidden_palette_or_sequence_does_not_take_keys_while_disconnected() {
        let mut model = TuiModel::default();
        model.command_palette.active = true;
        assert_eq!(handle_key(&model, ch('x')), None);
        assert_eq!(handle_key(&model, ch('R')), Some(TuiAction::RetryConnect));

        model.command_palette.active = false;
        model.pending = Pending::Leader;
        assert_eq!(handle_key(&model, ch('R')), Some(TuiAction::RetryConnect));
    }

    #[test]
    fn ctrl_arrows_navigate_between_panes() {
        let model = connected_model();
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Right)),
            Some(TuiAction::FocusPaneRight)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Left)),
            Some(TuiAction::FocusPaneLeft)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Down)),
            Some(TuiAction::FocusPaneDown)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Up)),
            Some(TuiAction::FocusPaneUp)
        );
    }

    #[test]
    fn ctrl_vim_keys_navigate_between_panes() {
        let model = connected_model();
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('l'))),
            Some(TuiAction::FocusPaneRight)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('h'))),
            Some(TuiAction::FocusPaneLeft)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('j'))),
            Some(TuiAction::FocusPaneDown)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('k'))),
            Some(TuiAction::FocusPaneUp)
        );
    }

    #[test]
    fn ctrl_pane_navigation_takes_priority_over_audio_panel_keys() {
        let mut model = connected_model();
        model.focus = FocusPanel::Audio;
        assert_eq!(
            handle_key(&model, key(KeyCode::Left)),
            Some(TuiAction::NavUp(1))
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Down)),
            Some(TuiAction::VolumeDown(1))
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Left)),
            Some(TuiAction::FocusPaneLeft)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('h'))),
            Some(TuiAction::FocusPaneLeft)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('j'))),
            Some(TuiAction::FocusPaneDown)
        );
    }

    #[test]
    fn a_ctrl_modified_g_is_not_a_motion() {
        // `g` opens the which-key menu and `G` jumps to the bottom, but only
        // unmodified: a modifier must never fall through to the plain
        // binding, the way `Ctrl-k` does not mean "move up".
        let model = connected_model();
        assert_eq!(handle_key(&model, ctrl_key(KeyCode::Char('g'))), None);
        assert_eq!(handle_key(&model, ctrl_key(KeyCode::Char('G'))), None);
    }

    #[test]
    fn the_audio_matrix_swaps_the_navigation_axes() {
        let mut model = connected_model();
        model.focus = FocusPanel::Audio;
        // Sideways moves between channel strips...
        for k in [KeyCode::Left, KeyCode::Char('h')] {
            assert_eq!(handle_key(&model, key(k)), Some(TuiAction::NavUp(1)));
        }
        for k in [KeyCode::Right, KeyCode::Char('l')] {
            assert_eq!(handle_key(&model, key(k)), Some(TuiAction::NavDown(1)));
        }
        // ...and up/down rides the fader of the selected one.
        for k in [KeyCode::Up, KeyCode::Char('k')] {
            assert_eq!(handle_key(&model, key(k)), Some(TuiAction::VolumeUp(1)));
        }
        for k in [KeyCode::Down, KeyCode::Char('j')] {
            assert_eq!(handle_key(&model, key(k)), Some(TuiAction::VolumeDown(1)));
        }

        // Every other panel keeps up/down as its list motion.
        model.focus = FocusPanel::Scenes;
        assert_eq!(
            handle_key(&model, key(KeyCode::Down)),
            Some(TuiAction::NavDown(1))
        );
        assert_eq!(handle_key(&model, key(KeyCode::Left)), None);
    }

    #[test]
    fn tab_and_shift_tab_cycle_panels() {
        let model = connected_model();
        assert_eq!(
            handle_key(&model, key(KeyCode::Tab)),
            Some(TuiAction::FocusPaneNext)
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::BackTab)),
            Some(TuiAction::FocusPanePrev)
        );
    }

    #[test]
    fn colon_opens_the_palette_with_a_colon_and_slash_with_a_slash() {
        let model = connected_model();
        assert_eq!(
            handle_key(&model, ch(':')),
            Some(TuiAction::OpenPalette {
                prefix: Some(':'),
                seed: ""
            })
        );
        assert_eq!(
            handle_key(&model, ch('/')),
            Some(TuiAction::OpenPalette {
                prefix: Some('/'),
                seed: ""
            })
        );
    }

    #[test]
    fn space_opens_the_leader_menu_and_a_second_key_resolves_within_it() {
        let mut model = connected_model();
        assert_eq!(
            handle_key(&model, ch(LEADER)),
            Some(TuiAction::SetPending(Pending::Leader))
        );

        model.pending = Pending::Leader;
        assert_eq!(
            handle_key(&model, ch('s')),
            Some(TuiAction::SetPending(Pending::LeaderGroup('s')))
        );

        model.pending = Pending::LeaderGroup('s');
        assert_eq!(handle_key(&model, ch('s')), Some(TuiAction::ToggleStream));
    }

    #[test]
    fn leader_shadows_the_plain_binding_on_the_same_key() {
        // Bare `s` focuses the scenes panel; `<leader>s` must open the stream
        // group instead of focusing anything.
        let mut model = connected_model();
        assert_eq!(handle_key(&model, ch('s')), Some(TuiAction::FocusScenes));
        model.pending = Pending::Leader;
        assert_eq!(
            handle_key(&model, ch('s')),
            Some(TuiAction::SetPending(Pending::LeaderGroup('s')))
        );
    }

    #[test]
    fn an_unmapped_key_mid_sequence_dismisses_instead_of_firing_a_command() {
        let mut model = connected_model();
        model.pending = Pending::Leader;
        // `q` quits from the main view, but here it is `<leader>q`.
        assert_eq!(handle_key(&model, ch('q')), Some(TuiAction::Quit));
        // `z` is mapped nowhere in the leader menu.
        assert_eq!(handle_key(&model, ch('z')), Some(TuiAction::ClearPending));
        assert_eq!(
            handle_key(&model, key(KeyCode::Esc)),
            Some(TuiAction::ClearPending)
        );
    }

    #[test]
    fn gg_and_shift_g_jump_to_the_ends_of_the_list() {
        let mut model = connected_model();
        assert_eq!(
            handle_key(&model, ch('g')),
            Some(TuiAction::SetPending(Pending::G))
        );
        model.pending = Pending::G;
        assert_eq!(handle_key(&model, ch('g')), Some(TuiAction::NavTop));

        model.pending = Pending::None;
        assert_eq!(handle_key(&model, ch('G')), Some(TuiAction::NavBottom));
    }

    #[test]
    fn digits_build_a_count_prefix_that_scales_the_next_motion() {
        let mut model = connected_model();
        // A leading zero is not a count.
        assert_eq!(handle_key(&model, ch('0')), None);
        assert_eq!(handle_key(&model, ch('1')), Some(TuiAction::PushCount(1)));

        model.pending_count = Some(1);
        assert_eq!(handle_key(&model, ch('0')), Some(TuiAction::PushCount(0)));

        model.pending_count = Some(10);
        assert_eq!(handle_key(&model, ch('j')), Some(TuiAction::NavDown(10)));
        assert_eq!(handle_key(&model, ch('k')), Some(TuiAction::NavUp(10)));
    }

    #[test]
    fn count_scales_volume_nudges_too() {
        let mut model = connected_model();
        model.focus = FocusPanel::Audio;
        model.pending_count = Some(3);
        assert_eq!(handle_key(&model, ch('k')), Some(TuiAction::VolumeUp(3)));
        assert_eq!(handle_key(&model, ch('j')), Some(TuiAction::VolumeDown(3)));
        // The count scales the sideways strip motion just the same.
        assert_eq!(handle_key(&model, ch('l')), Some(TuiAction::NavDown(3)));
        assert_eq!(handle_key(&model, ch('h')), Some(TuiAction::NavUp(3)));
    }

    #[test]
    fn ctrl_d_and_ctrl_u_scroll_by_half_a_pane() {
        let model = connected_model();
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('d'))),
            Some(TuiAction::NavHalfPageDown)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('u'))),
            Some(TuiAction::NavHalfPageUp)
        );
    }

    #[test]
    fn ctrl_t_opens_settings_from_main_view() {
        let model = connected_model();
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('t'))),
            Some(TuiAction::OpenSettings)
        );
    }

    #[test]
    fn f2_opens_settings_from_main_view() {
        let model = connected_model();
        assert_eq!(
            handle_key(&model, key(KeyCode::F(2))),
            Some(TuiAction::OpenSettings)
        );
    }

    #[test]
    fn settings_view_intercepts_navigation_and_close_keys() {
        let mut model = connected_model();
        model.view = View::Settings;

        assert_eq!(
            handle_key(&model, key(KeyCode::Down)),
            Some(TuiAction::NavDown(1))
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Up)),
            Some(TuiAction::NavUp(1))
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Enter)),
            Some(TuiAction::ApplySettingsTheme)
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Esc)),
            Some(TuiAction::CloseSettings)
        );
        // 'q' closes settings rather than quitting the whole app.
        assert_eq!(handle_key(&model, ch('q')), Some(TuiAction::CloseSettings));

        // Sanity: KeyEventKind default is Press, matching the harness filter.
        assert_eq!(key(KeyCode::Esc).kind, KeyEventKind::Press);
    }

    #[test]
    fn settings_view_supports_vim_motions_and_counts() {
        let mut model = connected_model();
        model.view = View::Settings;

        assert_eq!(
            handle_key(&model, ch('g')),
            Some(TuiAction::SetPending(Pending::G))
        );
        model.pending = Pending::G;
        assert_eq!(handle_key(&model, ch('g')), Some(TuiAction::NavTop));

        model.pending = Pending::None;
        assert_eq!(handle_key(&model, ch('G')), Some(TuiAction::NavBottom));

        model.pending_count = Some(5);
        assert_eq!(handle_key(&model, ch('j')), Some(TuiAction::NavDown(5)));
    }

    /// The settings view used to reach `_ => None` for all of these, so the
    /// page keys did nothing there and — worse — Ctrl-C could not end the
    /// program once the theme picker was open.
    #[test]
    fn settings_view_answers_the_same_page_and_quit_keys_as_the_dashboard() {
        let mut model = connected_model();
        model.view = View::Settings;

        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('c'))),
            Some(TuiAction::Quit)
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::PageDown)),
            Some(TuiAction::NavHalfPageDown)
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::PageUp)),
            Some(TuiAction::NavHalfPageUp)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('d'))),
            Some(TuiAction::NavHalfPageDown)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('u'))),
            Some(TuiAction::NavHalfPageUp)
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Home)),
            Some(TuiAction::NavTop)
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::End)),
            Some(TuiAction::NavBottom)
        );
    }

    /// The `g` prefix is resolved by `keymap::resolve` on every screen, so the
    /// settings view cannot drift away from what `gg` means elsewhere.
    #[test]
    fn a_pending_sequence_resolves_the_same_way_in_the_settings_view() {
        let mut model = connected_model();
        model.view = View::Settings;
        model.pending = Pending::G;

        assert_eq!(handle_key(&model, ch('g')), Some(TuiAction::NavTop));
        // An unmapped second key dismisses the overlay rather than firing
        // whatever that key means on its own.
        assert_eq!(handle_key(&model, ch('z')), Some(TuiAction::ClearPending));
        assert_eq!(
            handle_key(&model, key(KeyCode::Esc)),
            Some(TuiAction::ClearPending)
        );
    }

    #[test]
    fn palette_editing_keys_are_vim_flavoured() {
        let mut model = connected_model();
        model.command_palette.active = true;
        model.command_palette.input = ":scene Main".to_string();

        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('u'))),
            Some(TuiAction::PaletteClear)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('w'))),
            Some(TuiAction::PaletteDeleteWord)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('n'))),
            Some(TuiAction::CompleteNext)
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('p'))),
            Some(TuiAction::CompletePrev)
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Down)),
            Some(TuiAction::CompleteNext)
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Backspace)),
            Some(TuiAction::PaletteBackspace)
        );
    }

    #[test]
    fn backspacing_over_the_prompt_prefix_closes_the_palette() {
        let mut model = connected_model();
        model.command_palette.active = true;
        model.command_palette.input = ":".to_string();
        assert_eq!(
            handle_key(&model, key(KeyCode::Backspace)),
            Some(TuiAction::ClosePalette)
        );
    }

    /// `P` and `p` are one Shift apart and mean unrelated things — cycling
    /// scene profiles versus focusing the Profiles panel, which lists OBS
    /// profiles. A binding added on the wrong case would be caught here
    /// rather than by a user whose scene list changed when they meant to
    /// change panels.
    #[test]
    fn shift_p_cycles_scene_profiles_while_plain_p_focuses_the_profiles_panel() {
        let model = connected_model();
        assert_eq!(
            handle_key(&model, ch('P')),
            Some(TuiAction::SceneProfileCycleNext)
        );
        assert_eq!(handle_key(&model, ch('p')), Some(TuiAction::FocusProfiles));
        // And the modal still opens on the leader sequence, unchanged.
        let mut pending = connected_model();
        pending.pending = Pending::Leader;
        assert_eq!(
            handle_key(&pending, ch('P')),
            Some(TuiAction::OpenSceneProfiles)
        );
        assert_eq!(
            handle_key(&pending, ch('N')),
            Some(TuiAction::SceneProfileCycleNext),
            "and <leader>N is the same cycle the bare P runs"
        );
    }

    // --- the scene-profile editor ---

    /// A model with the editor open on `stage`, reached the way a user reaches
    /// it: `<leader>P`, then Enter on the "new scene profile" row, then a
    /// typed name.
    fn editor_on(stage: SceneProfileStage) -> TuiModel {
        let mut model = connected_model();
        model.open_scene_profiles();
        if stage != SceneProfileStage::Picker {
            model.scene_profile_confirm_picker();
        }
        if stage == SceneProfileStage::Scenes {
            model.scene_profile_edit_name(|name| name.push('a'));
            assert!(model.scene_profile_commit_name().is_ok());
        }
        assert_eq!(model.scene_profile.as_ref().unwrap().stage(), stage);
        model
    }

    /// The whole reason the editor is consulted before the pending state
    /// machine: `Space` is the leader key, and a scene profile called
    /// "late night" has one in the middle of it.
    #[test]
    fn space_types_a_character_while_naming_instead_of_opening_the_leader_menu() {
        let model = editor_on(SceneProfileStage::Naming);
        assert_eq!(
            handle_key(&model, ch(LEADER)),
            Some(TuiAction::SceneProfile(SceneProfileAction::NameChar(' ')))
        );
        assert_eq!(
            handle_key(&model, ch('n')),
            Some(TuiAction::SceneProfile(SceneProfileAction::NameChar('n')))
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Enter)),
            Some(TuiAction::SceneProfile(SceneProfileAction::NameCommit))
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Esc)),
            Some(TuiAction::SceneProfile(SceneProfileAction::NameCancel))
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('u'))),
            Some(TuiAction::SceneProfile(SceneProfileAction::NameClear))
        );
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('w'))),
            Some(TuiAction::SceneProfile(SceneProfileAction::NameDeleteWord))
        );
    }

    /// A half-typed leader sequence does not survive the editor opening, and
    /// while the editor is up the pending machine never gets the key.
    #[test]
    fn the_editor_answers_keys_before_a_pending_sequence_does() {
        let mut model = editor_on(SceneProfileStage::Picker);
        model.pending = Pending::Leader;
        assert_eq!(
            handle_key(&model, ch('s')),
            None,
            "`<leader>s` would open the stream group on the dashboard"
        );
        assert_eq!(
            handle_key(&model, ch('j')),
            Some(TuiAction::SceneProfile(SceneProfileAction::NavDown(1)))
        );
    }

    /// The palette is checked first, so a command line opened over the editor
    /// still takes what is typed at it.
    #[test]
    fn the_palette_still_wins_over_the_editor() {
        let mut model = editor_on(SceneProfileStage::Picker);
        model.command_palette.active = true;
        model.command_palette.input = ":sc".to_string();
        assert_eq!(
            handle_key(&model, ch('e')),
            Some(TuiAction::PaletteChar('e'))
        );
    }

    #[test]
    fn the_picker_activates_clears_deletes_and_closes() {
        let model = editor_on(SceneProfileStage::Picker);
        assert_eq!(
            handle_key(&model, key(KeyCode::Enter)),
            Some(TuiAction::SceneProfile(SceneProfileAction::PickerConfirm))
        );
        assert_eq!(
            handle_key(&model, ch('a')),
            Some(TuiAction::SceneProfile(SceneProfileAction::Activate))
        );
        assert_eq!(
            handle_key(&model, ch('c')),
            Some(TuiAction::SceneProfile(SceneProfileAction::ClearActive))
        );
        assert_eq!(
            handle_key(&model, ch('d')),
            Some(TuiAction::SceneProfile(SceneProfileAction::Delete))
        );
        assert_eq!(
            handle_key(&model, ch('q')),
            Some(TuiAction::CloseSceneProfiles)
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Esc)),
            Some(TuiAction::CloseSceneProfiles)
        );
        // Ctrl-C still ends the program, as it does from every other screen.
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('c'))),
            Some(TuiAction::Quit)
        );
    }

    /// While a delete is waiting to be confirmed the picker's own keys are
    /// off. `a` is the neighbour of `d`, and a user who has just been asked
    /// "delete streaming?" must not be able to answer it by switching a
    /// profile on.
    #[test]
    fn a_pending_delete_takes_every_key_until_it_is_answered() {
        let mut model = connected_model();
        model.set_snapshot(crate::snapshot::ObsSnapshot {
            scene_profiles: vec![crate::snapshot::SceneProfileState {
                name: "streaming".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        });
        model.open_scene_profiles();
        assert_eq!(
            model.scene_profile_request_delete().as_deref(),
            Some("streaming")
        );

        assert_eq!(
            handle_key(&model, ch('y')),
            Some(TuiAction::SceneProfile(SceneProfileAction::DeleteConfirm))
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Enter)),
            Some(TuiAction::SceneProfile(SceneProfileAction::DeleteConfirm))
        );
        for cancel in [ch('n'), ch('q'), key(KeyCode::Esc)] {
            assert_eq!(
                handle_key(&model, cancel),
                Some(TuiAction::SceneProfile(SceneProfileAction::DeleteCancel))
            );
        }
        // Not an answer, and not a way past the question either.
        assert_eq!(handle_key(&model, ch('a')), None);
        assert_eq!(handle_key(&model, ch('j')), None);
        // Ctrl-C is still the way out of the program.
        assert_eq!(
            handle_key(&model, ctrl_key(KeyCode::Char('c'))),
            Some(TuiAction::Quit)
        );
    }

    #[test]
    fn the_scene_stage_toggles_renames_saves_and_goes_back() {
        let model = editor_on(SceneProfileStage::Scenes);
        assert_eq!(
            handle_key(&model, ch('t')),
            Some(TuiAction::SceneProfile(SceneProfileAction::ToggleHidden))
        );
        assert_eq!(
            handle_key(&model, ch('n')),
            Some(TuiAction::SceneProfile(SceneProfileAction::BeginNaming))
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Enter)),
            Some(TuiAction::SceneProfile(SceneProfileAction::Save))
        );
        assert_eq!(
            handle_key(&model, key(KeyCode::Esc)),
            Some(TuiAction::SceneProfile(SceneProfileAction::Back))
        );
        // `q` is unbound here: there are unsaved toggles to lose.
        assert_eq!(handle_key(&model, ch('q')), None);
    }

    #[test]
    fn leader_is_inert_while_the_palette_is_open() {
        let mut model = connected_model();
        model.command_palette.active = true;
        model.command_palette.input = ":scene".to_string();
        assert_eq!(
            handle_key(&model, ch(LEADER)),
            Some(TuiAction::PaletteChar(' '))
        );
    }
}
