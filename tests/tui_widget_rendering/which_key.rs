//! The which-key overlay.

use obsctl_rs::tui::keymap::Pending;
use obsctl_rs::tui::widgets;

use crate::support::render::{buf_string, term};
use crate::support::tui_models::model_connected;

#[test]
fn which_key_draws_nothing_until_a_sequence_is_pending() {
    let model = model_connected();
    let mut t = term(80, 24);
    t.draw(|f| {
        widgets::which_key::render(f, f.area(), &model);
    })
    .unwrap();
    assert!(
        buf_string(&t).trim().is_empty(),
        "no pending sequence should draw no popup"
    );
}

#[test]
fn which_key_lists_the_leader_menu_and_marks_groups() {
    let mut model = model_connected();
    model.pending = Pending::Leader;
    let mut t = term(90, 26);
    t.draw(|f| {
        widgets::which_key::render(f, f.area(), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.contains("<leader>"), "popup names the pending sequence");
    assert!(out.contains("+find"), "groups are marked with a leading +");
    assert!(out.contains("+stream"));
    assert!(out.contains("quit"), "plain actions are listed too");
}

#[test]
fn which_key_shows_the_subgroup_after_a_second_key() {
    let mut model = model_connected();
    model.pending = Pending::LeaderGroup('c');
    let mut t = term(90, 26);
    t.draw(|f| {
        widgets::which_key::render(f, f.area(), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.contains("<leader>c"));
    assert!(out.contains("reload config"));
    assert!(out.contains("validate config"));
}

#[test]
fn which_key_never_renders_a_raw_i18n_key() {
    // Labels come from `locales/en.yml` via `rust_i18n::t!`, which renders a
    // *missing* key as the key itself. A typo would therefore show up as
    // "tui.whichkey.…" in the popup instead of a word.
    for pending in [
        Pending::G,
        Pending::Leader,
        Pending::LeaderGroup('f'),
        Pending::LeaderGroup('p'),
        Pending::LeaderGroup('s'),
        Pending::LeaderGroup('c'),
        Pending::LeaderGroup('o'),
        Pending::LeaderGroup('u'),
    ] {
        let mut model = model_connected();
        model.pending = pending;
        let mut t = term(90, 26);
        t.draw(|f| {
            widgets::which_key::render(f, f.area(), &model);
        })
        .unwrap();
        let out = buf_string(&t);
        assert!(
            !out.contains("tui."),
            "{pending:?} rendered an unresolved i18n key: {out}"
        );
    }
}

#[test]
fn which_key_shows_a_typed_count_prefix() {
    let mut model = model_connected();
    model.pending = Pending::G;
    model.pending_count = Some(12);
    let mut t = term(90, 26);
    t.draw(|f| {
        widgets::which_key::render(f, f.area(), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.contains("12"), "the pending count is visible: {out}");
    assert!(out.contains("top of list"));
}

#[test]
fn which_key_uses_ascii_only_symbols_in_simplified_mode() {
    let mut model = model_connected();
    model.advanced_ui = false;
    model.show_icons = false;
    model.pending = Pending::Leader;
    let mut t = term(90, 26);
    t.draw(|f| {
        widgets::which_key::render(f, f.area(), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.is_ascii(),
        "simplified which-key emitted non-ASCII characters: {out}"
    );
}

#[test]
fn which_key_stays_silent_on_a_terminal_too_small_to_hold_it() {
    let mut model = model_connected();
    model.pending = Pending::Leader;
    let mut t = term(20, 5);
    t.draw(|f| {
        widgets::which_key::render(f, f.area(), &model);
    })
    .unwrap();
    assert!(buf_string(&t).trim().is_empty());
}
