//! The profiles and collections panels.

use ratatui::layout::Rect;

use obsctl_rs::tui::widgets;

use crate::support::render::{buf_string, term};
use crate::support::tui_models::model_connected;

#[test]
fn profiles_renders_active_profile_marker() {
    let model = model_connected();
    let mut t = term(60, 10);
    t.draw(|f| {
        let _ = widgets::profiles::render(f, Rect::new(0, 0, 60, 10), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.contains("Profiles"), "should show Profiles title");
    assert!(out.contains("Default"), "should show profile name");
    assert!(out.contains("Streaming"), "should show all profiles");
    assert!(out.contains("▶"), "should show active marker");
}

#[test]
fn profiles_renders_empty_list_without_panic() {
    let mut model = model_connected();
    model.update_snapshot(|snap| {
        snap.profiles.clear();
        snap.current_profile = None;
    });
    let mut t = term(60, 10);
    t.draw(|f| {
        let _ = widgets::profiles::render(f, Rect::new(0, 0, 60, 10), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.contains("Profiles"), "should still render block title");
}

#[test]
fn collections_renders_active_collection_marker() {
    let model = model_connected();
    let mut t = term(60, 10);
    t.draw(|f| {
        let _ = widgets::collections::render(f, Rect::new(0, 0, 60, 10), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.contains("Collections"), "should show Collections title");
    assert!(out.contains("Podcast"), "should show collection name");
    assert!(out.contains("Gaming"), "should show all collections");
    assert!(out.contains("▶"), "should show active marker");
}

#[test]
fn collections_renders_empty_list_without_panic() {
    let mut model = model_connected();
    model.update_snapshot(|snap| {
        snap.scene_collections.clear();
        snap.current_scene_collection = None;
    });
    let mut t = term(60, 10);
    t.draw(|f| {
        let _ = widgets::collections::render(f, Rect::new(0, 0, 60, 10), &model);
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains("Collections"),
        "should still render block title"
    );
}
