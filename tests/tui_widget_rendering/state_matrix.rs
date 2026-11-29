//! Every widget in every state, and the golden master of what each draws.

use ratatui::layout::Rect;

use obsctl_rs::obs::state::ObsSnapshot;
use obsctl_rs::tui::keymap::Pending;
use obsctl_rs::tui::model::TuiModel;
use obsctl_rs::tui::widgets;

use crate::support::render::{buf_string, term};
use crate::support::tui_models::{
    FIXED_TIME, model_connected, model_daemon_disconnected, snap_disconnected_with_error,
};

#[test]
fn all_widgets_survive_minimum_terminal_size() {
    let model = model_connected();
    let mut t = term(20, 4);
    t.draw(|f| {
        let area = f.area();
        widgets::header::render(f, area, &model);
    })
    .unwrap();

    let mut t2 = term(20, 4);
    t2.draw(|f| {
        let area = f.area();
        let _ = widgets::scenes::render(f, area, &model);
    })
    .unwrap();

    let mut t3 = term(20, 4);
    t3.draw(|f| {
        let area = f.area();
        widgets::audio::render(f, area, &model);
    })
    .unwrap();
}

type DrawWidget = fn(&mut ratatui::Frame, Rect, &TuiModel);

/// Every widget that draws from the model, as one call each. Overlays get a
/// model with themselves opened.
const MATRIX_WIDGETS: &[(&str, DrawWidget)] = &[
    ("header", |f, area, model| {
        widgets::header::render(f, area, model)
    }),
    ("live_bar_badges", |f, area, model| {
        widgets::live_bar::render(f, area, model, true)
    }),
    ("live_bar_plain", |f, area, model| {
        widgets::live_bar::render(f, area, model, false)
    }),
    ("status", |f, area, model| {
        widgets::status::render(f, area, model)
    }),
    ("connection", |f, area, model| {
        widgets::connection::render(f, area, model)
    }),
    ("connection_unavailable", |f, area, model| {
        widgets::connection::render_unavailable(f, area, model)
    }),
    ("scenes", |f, area, model| {
        let _ = widgets::scenes::render(f, area, model);
    }),
    ("audio", |f, area, model| {
        widgets::audio::render(f, area, model)
    }),
    ("profiles", |f, area, model| {
        let _ = widgets::profiles::render(f, area, model);
    }),
    ("collections", |f, area, model| {
        let _ = widgets::collections::render(f, area, model);
    }),
    ("logs", |f, area, model| {
        widgets::logs::render(f, area, model)
    }),
    ("command_palette", |f, area, model| {
        let mut model = model.clone();
        model.open_palette(Some(':'), "scene ");
        widgets::command_palette::render(f, area, &model)
    }),
    ("stats", |f, area, model| {
        widgets::stats::render(f, area, model)
    }),
    ("settings", |f, area, model| {
        let _ = widgets::settings::render(f, area, model);
    }),
    ("scene_profile", |f, area, model| {
        let mut model = model.clone();
        model.open_scene_profiles();
        let _ = widgets::scene_profile::render(f, area, &model);
    }),
    ("which_key", |f, area, model| {
        let mut model = model.clone();
        model.pending = Pending::Leader;
        widgets::which_key::render(f, area, &model)
    }),
];

/// The four states every widget must handle.
fn matrix_states() -> Vec<(&'static str, TuiModel)> {
    let mut obs_error = model_connected();
    obs_error.set_snapshot(snap_disconnected_with_error());

    let mut empty = model_connected();
    empty.logs.clear();
    empty.set_snapshot(ObsSnapshot {
        connected: true,
        updated_at: FIXED_TIME,
        ..ObsSnapshot::default()
    });

    vec![
        ("connected", model_connected()),
        ("daemon_disconnected", model_daemon_disconnected()),
        ("obs_error", obs_error),
        ("empty", empty),
    ]
}

fn with_appearance(model: &TuiModel, rich: bool) -> TuiModel {
    let mut model = model.clone();
    model.appearance.advanced_ui = rich;
    model.appearance.show_icons = rich;
    model
}

fn draw(widget: DrawWidget, model: &TuiModel, width: u16, height: u16) -> String {
    let mut t = term(width, height);
    t.draw(|f| widget(f, f.area(), model)).unwrap();
    buf_string(&t)
}

/// No widget panics at any size, emits non-ASCII in ASCII mode, or shows a
/// raw i18n key, in any of the four states.
#[test]
fn every_widget_handles_every_state_size_and_appearance() {
    for (widget_name, widget) in MATRIX_WIDGETS {
        for (state, model) in matrix_states() {
            for rich in [true, false] {
                let model = with_appearance(&model, rich);
                for (width, height) in [(80, 20), (20, 4), (4, 2)] {
                    let out = draw(*widget, &model, width, height);
                    let case = format!("{widget_name}/{state}/rich={rich}/{width}x{height}");
                    assert!(!out.contains("tui."), "{case} shows a raw i18n key:\n{out}");
                    if !rich {
                        assert!(out.is_ascii(), "{case} is not ASCII:\n{out}");
                    }
                }
            }
        }
    }
}

/// What each widget draws at 80x20, per state and appearance, compared with
/// `tests/fixtures/tui/<widget>.txt`. `OBSCTL_BLESS=1` re-records; review the
/// diff, since a change here is a visible change.
#[test]
fn widget_output_matches_the_golden_master() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tui");
    let bless = std::env::var_os("OBSCTL_BLESS").is_some_and(|v| v == "1");
    let mut changed = Vec::new();
    for (widget_name, widget) in MATRIX_WIDGETS {
        let mut rendered = String::new();
        for (state, model) in matrix_states() {
            for rich in [true, false] {
                let mode = if rich { "rich" } else { "ascii" };
                rendered.push_str(&format!("== {state} / {mode} ==\n"));
                rendered.push_str(&draw(*widget, &with_appearance(&model, rich), 80, 20));
            }
        }
        let path = dir.join(format!("{widget_name}.txt"));
        if bless {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, &rendered).unwrap();
        } else if std::fs::read_to_string(&path).ok().as_deref() != Some(rendered.as_str()) {
            changed.push(path.display().to_string());
        }
    }
    assert!(
        changed.is_empty(),
        "widget output changed (review, then OBSCTL_BLESS=1): {changed:?}"
    );
}
