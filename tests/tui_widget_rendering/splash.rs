//! The startup splash.

use obsctl_rs::tui::widgets;

use crate::support::render::{buf_string, term};
use crate::support::tui_models::model_connected;

#[test]
fn splash_renders_wordmark_tagline_and_progress_bar() {
    let mut t = term(60, 12);
    t.draw(|f| {
        widgets::splash::render_with_appearance(
            f,
            obsctl_rs::tui::theme::Theme::default_theme(),
            0,
            40,
            true,
            true,
        );
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains("O B S"),
        "should show the wordmark; got: {out}"
    );
    assert!(
        out.contains("Broadcast control, without breaking flow."),
        "should show the tagline; got: {out}"
    );
    assert!(
        out.contains("0%"),
        "should show progress percentage; got: {out}"
    );
    assert!(
        out.contains("SYNC"),
        "should show animated loader; got: {out}"
    );
    assert!(out.contains("LIVE"), "should show animated live identity");
}

#[test]
fn splash_renders_large_logo_and_layered_loaders() {
    let mut t = term(100, 20);
    t.draw(|f| {
        widgets::splash::render_with_appearance(
            f,
            obsctl_rs::tui::theme::Theme::default_theme(),
            12,
            40,
            true,
            true,
        );
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.contains("██████"), "should render large OBSCTL logo");
    assert!(
        out.contains("Scenes, audio, profiles, recording, and live telemetry"),
        "should describe the app"
    );
    assert!(out.contains("STUDIO LINK"), "should render the boot card");
    assert!(out.contains("LIVE"), "should render the live badge");
    assert!(out.contains("SIGNAL"), "should render slither loader");
    assert!(out.contains("LIQUID"), "should render liquid-wave loader");
}

#[test]
fn splash_progress_bar_fills_as_frames_advance() {
    let mut t = term(60, 12);
    t.draw(|f| {
        widgets::splash::render_with_appearance(
            f,
            obsctl_rs::tui::theme::Theme::default_theme(),
            40,
            40,
            true,
            true,
        );
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains("████████████████████████"),
        "bar should be fully filled at the last frame; got: {out}"
    );
}

#[test]
fn splash_renders_the_preparing_band() {
    let mut t = term(100, 20);
    t.draw(|f| {
        widgets::splash::render_with_appearance(
            f,
            obsctl_rs::tui::theme::Theme::default_theme(),
            12,
            40,
            true,
            true,
        );
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(
        out.contains("Preparing..."),
        "should label the preparing stage; got: {out}"
    );
    // The band is a field of braille dots (U+2800..U+28FF). Its content is
    // reseeded every render, so assert the character class, not the glyphs.
    let braille = out
        .chars()
        .filter(|c| ('\u{2800}'..='\u{28FF}').contains(c))
        .count();
    assert!(
        braille >= 20,
        "expected a braille shimmer band, found {braille} braille cells in: {out}"
    );
}

#[test]
fn splash_preparing_band_shimmers_between_renders() {
    let render_once = || {
        let mut t = term(100, 20);
        t.draw(|f| {
            widgets::splash::render_with_appearance(
                f,
                obsctl_rs::tui::theme::Theme::default_theme(),
                12,
                40,
                true,
                true,
            );
        })
        .unwrap();
        buf_string(&t)
    };
    // Same frame number, different noise — the band is what animates here.
    // 1-in-256^44 says this cannot collide by chance.
    assert_ne!(
        render_once(),
        render_once(),
        "the preparing band should reseed on every render"
    );
}

#[test]
fn splash_preparing_band_is_ascii_noise_in_simplified_mode() {
    let mut t = term(100, 20);
    t.draw(|f| {
        widgets::splash::render_with_appearance(
            f,
            obsctl_rs::tui::theme::Theme::default_theme(),
            12,
            40,
            false,
            false,
        );
    })
    .unwrap();
    let out = buf_string(&t);
    assert!(out.is_ascii(), "ASCII splash must stay ASCII: {out}");
    assert!(out.contains("Preparing..."), "got: {out}");
}

#[test]
fn splash_survives_minimum_terminal_size() {
    let mut t = term(20, 4);
    t.draw(|f| {
        widgets::splash::render_with_appearance(
            f,
            obsctl_rs::tui::theme::Theme::default_theme(),
            5,
            40,
            true,
            true,
        );
    })
    .unwrap();
}

/// The dashboard half of this check lives in `src/tui/render.rs`, where it
/// goes through the real frame renderer.
#[test]
fn simplified_ui_renders_settings_unavailable_and_splash_as_ascii_only() {
    let mut model = model_connected();
    model.advanced_ui = false;
    // Icons remain enabled in config by default; simplified mode must still
    // force every widget onto its ASCII fallback.
    model.show_icons = true;

    let mut settings = term(100, 20);
    settings
        .draw(|f| {
            let _ = widgets::settings::render(f, f.area(), &model);
        })
        .unwrap();
    assert!(buf_string(&settings).is_ascii());

    let mut unavailable = term(100, 20);
    unavailable
        .draw(|f| widgets::connection::render_unavailable(f, f.area(), &model))
        .unwrap();
    let unavailable_output = buf_string(&unavailable);
    assert!(
        unavailable_output.is_ascii(),
        "simplified connection view emitted non-ASCII characters: {unavailable_output}"
    );

    let mut splash = term(100, 20);
    splash
        .draw(|f| {
            widgets::splash::render_with_appearance(f, model.theme, 12, 40, false, false);
        })
        .unwrap();
    let splash_output = buf_string(&splash);
    assert!(
        splash_output.is_ascii(),
        "simplified splash emitted non-ASCII characters: {splash_output}"
    );
    assert!(splash_output.contains("OBSCTL STARTUP"));
    assert!(splash_output.contains("LIVE"));
}
