# L03 — TUI presentation layer: deep review

- **Lane:** L03-tui-presentation
- **Scope:** `src/tui/widgets/*.rs`, `src/tui/theme.rs`, `src/tui/layout.rs`. Neighbours are touched only where a finding requires it: `src/tui/model.rs`, `src/tui/render.rs`, `src/tui/mouse.rs`, `src/tui/daemon.rs`, `src/tui/actions.rs`, `src/tui/app.rs`, `locales/*.yml`, `tests/tui_widget_rendering.rs`.
- **Date:** 2026-11-28
- **Mode:** read-only review. The verifier re-opened every cited range.
- **Skills applied:** refactoring-guru, code-perfection, clean-code-guard (review mode), code-complete, code-review-and-quality, code-review (evidence standard only; there is no PR or diff), rust-systems-contracts (UTF-8 slicing, u16 maths), rust-linux-apps (Ratatui terminal rules: grapheme width, ASCII fallback, tiny terminals), frontend-ui-engineering (color-only signalling, contrast, empty/error states), frontend-design (token coherence, motion).
- **Not applied:**
  - frontend-dev-guidelines targets React, MUI and TanStack, so it does not fit. Only its "separate data from presentation" idea carried over (L03-04, L03-07).
  - cargo was not run, per the lane rules. The parse_hex panic follows from Rust `str` slicing rules and has not been executed. One contrast figure (nord, 2.16) was recomputed independently. The other contrast figures come from the reviewer.

## 1. How to use this report

- Each finding below stands alone: exact items, source lines, destination paths, ordered steps and the cargo targets to run.
- Line numbers match `main` at 89a1e92.
- Every step must leave `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test --all-targets --all-features` green.
- **Pure moves and visible changes never share a commit.** Each visible change (colour, glyph, text) is its own change with a test written first.
- Keep old paths compiling through `pub use` re-exports until every call site has migrated. Delete the re-exports last.

## 2. Summary

Totals: **29 findings raised. 29 survive: 13 confirmed, 16 adjusted, 0 refuted.** By severity: 4 high, 14 medium, 11 low.

1. **High, bug:** `theme::parse_hex` slices by byte after a byte-length check, so a non-ASCII `ui.custom_theme` colour such as `"aébcd"` panics at TUI startup (L03-01).
2. **High, UX:** the command palette chooses danger or success colour from the literal `"error"` prefix of a *translated* string. `Cannot connect to daemon: …` renders green, and in the uk locale every failure renders green. The state is shown by colour alone (L03-02).
3. **High, god file:** `widgets/chrome.rs` is 578 production lines doing six jobs: glyph policy, frames, headings, meters, badges/placeholders, broadcast formatting and text measurement (L03-03).
4. **High, boundary:** every chrome helper takes the 2948-line `TuiModel` but reads only `theme`, `advanced_ui`, `show_icons` and `anim.frame`. Splash has no model, so it duplicates the vocabulary (L03-04).
5. **Medium, inverted dependency:** `tui::model` imports `widgets::logs::ResourceIndex` (model → widgets → model). Its `ResourceKind` also clashes with `domain::names::ResourceKind` (L03-05).
6. **Medium, misplaced policy:** stream-health thresholds sit in `stats.rs` and dB meter policy sits in `audio.rs`. Audio strip geometry, which mouse hit-testing uses, lives in a rendering file (L03-06, L03-07).
7. **Medium, duplication:**
   - six hand-rolled bordered blocks (L03-09);
   - three popup-centring implementations (L03-10);
   - `fit_to_columns` duplicates `truncate_to_cells` (L03-21).
8. **Medium, conventions:**
   - English literals that bypass `t!` (L03-12);
   - the wrong glyph switch for carets and arrows (L03-11);
   - Unicode leaking in ASCII mode (L03-14);
   - an untranslated theme label (L03-13);
   - focus shown only by colour in ASCII mode (L03-15);
   - muted text below 4.5:1 contrast in most themes (L03-16).
9. **Low:**
   - dead `connection::render` (L03-20);
   - a widget importing `service::systemd_user_service` (L03-28);
   - theme module structure (L03-22);
   - flag arguments (L03-24);
   - comment rot (L03-26);
   - a 2736-line test monolith (L03-29).

## 3. Prior refactor assessment

Verified with `git show --stat`:

| Commit | Touched in scope | Verdict |
|---|---|---|
| c516762 | chrome.rs +144, live_bar, logs, name_list, connection, header, audio | Real deduplication into `chrome`. Every helper is still bound to `&TuiModel`. |
| b011b90 "split oversized modules" | theme.rs, logs.rs (+185/-), chrome.rs +21, audio, command_palette, header, name_list | **Correction to the reviewer:** this commit *did* touch the widget layer. It still did no directory-level split: audio.rs, logs.rs and chrome.rs each remain several modules in one file. |
| 64156bb shared vocabulary | chrome +105, layout +46, many widgets | Real dedup: frame, placeholder, glyph, separator, typographic. It extracted vocabulary but drew no boundary. Splash cannot use any of it. |
| 1d71ff0 design tokens | theme +137, chrome +194, header, live_bar, logs | Genuine design-system gain (surface, surface_hi, on_color, gradient, selection_style, badge, meter). chrome.rs grew into a mixed module. Several widgets still hand-build blocks. |
| 5ba49a8 i18n pass | splash, live_bar, header, settings, status, which_key, audio | Moved `truncate_to_cells` and `pad_center` into chrome, and introduced the `_ascii` key-pair convention. Coverage is incomplete (L03-12), and the pair convention is enforced by comment only (L03-11). |
| 2e30b98 Sonar | theme.rs -544/+137 (macro), scenes.rs | Real reduction, not relocation. |

Net result: the earlier rounds removed real duplication inside widgets, but code mostly moved *sideways into chrome.rs* and no layer boundaries were drawn. The following are still entangled:

- model → widgets (`ResourceIndex`);
- widgets → service (the systemd hint);
- mouse → widget geometry;
- domain-like policy (stream health, dB zones) inside renderers.

Nothing proposed below repeats completed work. Every proposal builds on the chrome vocabulary and the derived tokens.

## 4. Proposed module split

### 4.1 Before

```
src/tui/
  theme.rs            741 (prod 419)  catalog + config parsing + i18n label + tokens + selection policy; imports tui::anim for blend
  layout.rs           305 (prod 174)  compute(&Frame, ..), PALETTE_ROW_HEIGHT pub
  widgets/
    mod.rs             34
    chrome.rs         674 (prod 578)  glyph policy, frames, headings, meters, badges, placeholders, broadcast fmt, text width
    audio.rs          815 (prod 638)  dB maths + strip geometry (used by mouse/render) + rendering
    logs.rs           585 (prod 448)  ResourceIndex (used by model) + tokenizer + rendering
    stats.rs          472 (prod 369)  health policy + rendering
    splash.rs         529 (prod 508)  own centring, own blocks, own glyph logic
    live_bar.rs       350 (prod 311)
    scene_profile.rs  431 (prod 393)  own centring/share
    which_key.rs      162             own centring, own fit_to_columns
    settings.rs, header.rs, status.rs, scenes.rs, name_list.rs, profiles.rs, collections.rs,
    command_palette.rs, connection.rs (dead render + service import)
```

### 4.2 After

```
src/tui/
  appearance.rs     (new) Appearance {theme, advanced_ui, show_icons, frame}: Copy; rich, symbol, glyph,
                          glyph_char, phrase, typographic, pulse; KeyPair {advanced, plain}
  color.rs          (new) blend (moved from anim.rs:62, re-exported by anim); luminance, contrast_ratio
  theme/
    mod.rs                Theme struct, display_label, index -> Option<usize>, re-exports
    catalog.rs            theme!/rgb! macros, 28 palette consts, ALL, at, by_id, MONO_ID
    custom.rs             CUSTOM_ID, parse_hex (ASCII-hex guard), from_custom_spec, resolve (depends on config::model)
    tokens.rs             *_MIX consts, ON_COLOR_DARK/LIGHT, surface, surface_hi, track, fade, gradient,
                          on_color, lift, selection_style, later muted_text
  layout.rs               compute(area: Rect, show_stats), centered_rect, centered_share; PALETTE_ROW_HEIGHT private
  log_index.rs      (new) ResourceIndex, LogResourceKind (renamed)
  stream_health.rs  (new) Health, thresholds, DropStat, StreamHealth, assess()   (pure, no ratatui)
  status_line.rs    (new, model-lane coordination) StatusLine {severity, text}, StatusSeverity
  widgets/
    mod.rs                fill_background, module list
    chrome/
      mod.rs              pub use facade (chrome::x keeps compiling)
      frame.rs            card, bordered, overlay, render_overlay, PanelTitle, panel, frame, focus_frame,
                          breathing_border, ascii_aware, ASCII_BORDER (+ASCII_BORDER_FOCUSED later)
      label.rs            heading, badge, filter_badge_span (ex self_badge), placeholder*, status_dot
      meter.rs            ratio_bar, EIGHTHS, meter
      text.rs             truncate_to_cells, pad_center, pad_end
    broadcast.rs    (new) format_duration, broadcast_detail, broadcast_pulse_color
    audio/
      mod.rs              render, RowPlan; pub use geometry::{strip_index_at, strip_layout, visible_strips}
      geometry.rs         STRIP_* consts, visible_strips, first_visible_strip, strip_layout, strip_index_at
      meter.rs            FLOOR_*/RED_DB/YELLOW_DB, linear_to_db, zone_color, unlit_color, sub_bounds,
                          MeterColumn(s), meter_columns, MeterMark, meter_mark, meter_color, scale_labels
      strip.rs            render_strip, strip_lines, strip_tag, gain_text, footer_line, meter_line,
                          fader_span, meter_spans, stacked_cell, scale_span
    logs/
      mod.rs              render, log_line, style_for_level, level_label
      highlight.rs        highlight_message + next_token helpers, matchers, KeywordClass, KEYWORDS, token_style
    stats.rs              rendering over StreamHealth
    live_bar.rs           rendering; MeterSpec
    command_palette.rs    reads StatusLine severity
    which_key.rs, scene_profile.rs   chrome::render_overlay + layout::centered_*; which_key takes anchor Rect
    settings.rs, splash.rs, header.rs, status.rs, scenes.rs, name_list.rs, profiles.rs, collections.rs
    connection.rs         render_unavailable only; imports service::hints
src/service/hints.rs (new) SYSTEMCTL_ENABLE_HINT
tests/tui_widget_rendering/main.rs + per-widget modules (same cargo target name)
```

**Dependency direction (verifier fix):** `appearance.rs` must not import `tui::model`. Put `impl From<&TuiModel> for Appearance` (or `TuiModel::appearance()`) in `model.rs`, so the arrow points model → appearance. Otherwise the new chrome guard is meaningless. `stream_health.rs` stays under `src/tui`. Moving it to `src/domain` would make domain depend on `obs::state::ObsStats`. No guard forbids that today, but it widens domain's dependencies, so leave that for the domain lane to decide.

### 4.3 Responsibility per new file

| File | Owns | Must not depend on |
|---|---|---|
| appearance.rs | glyph/symbol/phrase decisions, frame clock read | tui::model, widgets |
| color.rs | colour maths | anything in tui |
| theme/catalog.rs | palette data | config, i18n |
| theme/custom.rs | parsing user colours | widgets |
| theme/tokens.rs | derived design tokens | widgets, model |
| log_index.rs | derived resource lookup for log highlighting | widgets |
| stream_health.rs | health verdict policy | ratatui |
| widgets/chrome/* | presentation vocabulary | tui::model (after L03-04) |
| widgets/audio/geometry.rs | strip geometry shared with mouse | ratatui rendering widgets (Rect is fine) |

### 4.4 Move table

| Item | From | To | Finding |
|---|---|---|---|
| truncate_to_cells, pad_center | chrome.rs:553-577 | widgets/chrome/text.rs | L03-03 |
| ratio_bar, EIGHTHS, meter | chrome.rs:246-345 | widgets/chrome/meter.rs | L03-03 |
| heading, heading_unbolded, heading_inner, badge, self_badge, placeholder* | chrome.rs:151-189, 267-282, 431-479 | widgets/chrome/label.rs | L03-03 |
| bordered, ASCII_BORDER, ascii_aware, focus_frame, FOCUS_ACCENT_MIX, breathing_border, panel, panel_badged, frame | chrome.rs:16-54, 135-141, 199-238, 349-454 | widgets/chrome/frame.rs | L03-03 |
| glyph, phrase, glyph_char, typographic, status_dot | chrome.rs:56-130, 481-488 | appearance.rs (re-exported from chrome) | L03-03/04 |
| format_duration, broadcast_detail, broadcast_pulse_color | chrome.rs:490-546 | widgets/broadcast.rs | L03-03 |
| TuiModel::symbol/rich_ui bodies | model.rs:720-726 | appearance.rs (model delegates) | L03-04 |
| ResourceIndex, ResourceKind | logs.rs:110-116, 204-262 | log_index.rs (rename LogResourceKind) | L03-05 |
| audio geometry | audio.rs:75-84, 125-190 | widgets/audio/geometry.rs | L03-06 |
| audio meter policy | audio.rs:58-106, 449-487, 610-637 | widgets/audio/meter.rs | L03-06 |
| Health, thresholds, fps/frame/drop health fns | stats.rs:31-74, 314-357 | stream_health.rs | L03-07 |
| highlight_message + lexer | logs.rs:118-202, 264-427 | widgets/logs/highlight.rs | L03-08 |
| splash::centered, scene_profile::share/centred, which_key inline maths | splash.rs:42-55, scene_profile.rs:120-146, which_key.rs:118-128 | layout.rs | L03-10 |
| blend | anim.rs:62 | color.rs | L03-22 |
| theme pieces | theme.rs | theme/{catalog,custom,tokens}.rs | L03-22 |
| SYSTEMCTL_ENABLE_HINT | service/systemd_user_service.rs:14 | service/hints.rs | L03-28 |

### 4.5 Migration order

1. L03-01: parse_hex bug fix, test first.
2. L03-03: chrome split behind the facade.
3. L03-05 (log_index), L03-19 (layout signature), L03-28 (service hint).
4. L03-10 (centring), then L03-09 (card/overlay), then L03-21 (pad_end).
5. L03-04: Appearance, one helper at a time.
6. L03-06, L03-07, L03-08: audio, stats and logs splits. These can run in parallel.
7. L03-22: theme split. L03-23 step 1.
8. L03-17 and L03-24: parameter objects and flags.
9. Contract or visible changes, each separate and test first: L03-02, L03-11, L03-14, L03-25, L03-12, L03-13, L03-15, L03-16, L03-27.
10. Cleanup: L03-20 (after maintainer approval), L03-26, L03-18 (input-lane coordination), L03-29.

New guards for `tests/architecture_boundaries.rs`:

- `src/tui/model*` must not `use` `tui::widgets`.
- `src/tui/widgets/chrome` and `src/tui/appearance.rs` must not `use` `tui::model`.
- `src/tui` must not `use` `service::systemd_user_service`.

The existing guards match `use` statements only, so also grep for fully qualified `crate::tui::widgets::` paths in model.rs.

## 5. Findings

Ordered by severity.

### L03-01: `theme::parse_hex` panics on non-ASCII custom colours

- **Severity:** high. **Category:** security / robustness. **Smell:** missing validation at a trust boundary.
- **Locations:** `src/tui/theme.rs:232-241` (parse_hex), `:275-297` (from_custom_spec), `src/tui/app.rs:76` (Theme::resolve at startup). `src/config/model.rs:286` defines `CustomThemeConfig`, which has no validation.
- **Evidence:**
  ```rust
  if s.len() != 6 { return None; }
  let r = u8::from_str_radix(&s[0..2], 16).ok()?;
  ```
  `len()` counts bytes. `"aébcd"` is 6 bytes, and byte 2 falls inside `é`, so `&s[0..2]` panics. `from_str_radix` also accepts a leading `+`, so `"+f+f+f"` parses as rgb(15,15,15).
- **Impact:** a malformed colour in the config crashes the TUI at launch. The doc comment promises "degrade to the default rather than crash".
- **Recommendation:**
  1. Add unit tests in the `theme.rs` tests module: `parse_hex("aébcd") == None`, `parse_hex("+f+f+f") == None`, `parse_hex("#ABCDEF") == Some(..)`.
  2. Before slicing, add `if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }`.
  3. Optional, as a separate change coordinated with the config lane: `validate-config` warns about unparseable `ui.custom_theme` values. This needs new i18n keys.
- **Technique:** guard clause at the boundary. **Targets:** `src/tui/theme.rs` (later `theme/custom.rs`). **Effort:** S. **Risk:** none.
- **Depends on:** none. **Verify:** `cargo test --lib tui::theme`, `cargo test --test tui_widget_rendering`.
- **Flagged by:** clean-code-guard, rust-systems-contracts, code-review. **Verdict:** CONFIRMED (code at 232-241 exactly as quoted; config has no validation).

### L03-02: palette result colour keyed on the literal `"error"` prefix of translated text

- **Severity:** high. **Category:** ux-tui / contract. **Smell:** Primitive Obsession (severity encoded in a string).
- **Locations:**
  - `src/tui/widgets/command_palette.rs:44-66`
  - `locales/en.yml:262-268` (session keys plus the comment that documents the coupling)
  - `contrib/locales/uk.yml:259-260`
  - `src/tui/app.rs:272, 338`
  - `src/tui/model.rs:393` (`pub last_result: Option<String>`), `:755` (`set_last_result`)
- **Evidence:** `let style = if full.starts_with("error") { danger } else { success };`. `tui.session.cannot_connect` = `"Cannot connect to daemon: …"` and `daemon_disconnected` = `"Daemon disconnected: …"` do not start with "error", so both render green. uk strings never start with the English "error". The icon is `model.symbol("✉","msg:")` in both cases, so the state is signalled only by colour.
- **Impact:** wrong state signal for connection failures in English, and for every failure in uk. Fails the "no colour-only signalling" rule.
- **Recommendation:** this is one contract change spanning the model, app and daemon lanes, so coordinate with them.
  1. Create `src/tui/status_line.rs` with `pub enum StatusSeverity { Ok, Error, Info }` and `pub struct StatusLine { pub severity: StatusSeverity, pub text: String }`.
  2. Change `TuiModel.last_result` to `Option<StatusLine>`.
  3. Keep `set_last_result(impl Into<String>)` as an interim shim. **Verifier adjustment:** the shim must classify by the existing `starts_with("error")` rule, not default to `Info`. Otherwise current error lines lose their red colour while producers migrate. Add `set_error` and `set_ok`.
  4. Migrate the producers that already know the severity: `app.rs:272` and `:338` become Error, and so do the daemon.rs reply paths and the `ActionOutcome::Status` errors. Then delete the prefix fallback.
  5. In the widget, map Error to `theme.danger` plus a distinct icon pair, e.g. `symbol("✖","x")`.
  6. Remove the coupling comment at en.yml:265-267.
  7. Tests: an Error line whose text has no "error" prefix renders with the danger fg, and a uk-style text does too.
- **Technique:** Replace Type Code with Class; Introduce Parameter Object. **Targets:** `src/tui/status_line.rs`, `src/tui/model.rs`, `src/tui/widgets/command_palette.rs`, `src/tui/app.rs`, `src/tui/daemon.rs`, `src/tui/actions.rs`, `locales/en.yml`.
- **Effort:** M. **Risk:** touches every producer. The shim keeps each step green. **Depends on:** none.
- **Verify:** `cargo test --test tui_widget_rendering command_palette`, `cargo test --lib tui::`.
- **Flagged by:** frontend-ui-engineering, code-review-and-quality, refactoring-guru. **Verdict:** ADJUSTED (the interim shim keeps prefix classification instead of defaulting to Info; line refs refined).

### L03-03: `widgets/chrome.rs` does six unrelated jobs

- **Severity:** high. **Category:** god-file. **Smell:** Large Module / Divergent Change.
- **Locations:** `src/tui/widgets/chrome.rs:1-578` (production; tests start at 579, file is 674 lines).
- **Evidence:**
  - glyph policy: 16-25, 56-130, 481-488;
  - frames: 36-54, 135-141, 199-238, 349-454;
  - headings: 151-189;
  - meters: 246-345;
  - badges and placeholders: 267-282, 431-479;
  - broadcast formatting: 490-546;
  - text width: 553-577.

  1d71ff0 added 194 lines here and c516762 added 144.
- **Impact:** every visual change lands in one file. The broadcast helpers serve only status.rs and live_bar.rs, and the text helpers serve only audio and which_key.
- **Recommendation:** pure moves, one commit each.
  1. Convert to `src/tui/widgets/chrome/mod.rs` with `mod frame; mod label; mod meter; mod text; pub use frame::*; …`, so `chrome::x` call sites compile unchanged. Keep the visibility of each item (`pub` vs `pub(crate)`).
  2. Move `truncate_to_cells` and `pad_center` to `chrome/text.rs`.
  3. Move `ratio_bar`, `EIGHTHS` and `meter` to `chrome/meter.rs`.
  4. Move `heading`, `heading_unbolded`, `heading_inner`, `badge`, `self_badge`, `placeholder`, `placeholder_line` and `placeholder_span` to `chrome/label.rs`. The rename is in L03-26.
  5. Move `bordered`, `ASCII_BORDER`, `ascii_aware`, `focus_frame`, `FOCUS_ACCENT_MIX`, `breathing_border`, `panel`, `panel_badged` and `frame` to `chrome/frame.rs`.
  6. Move `format_duration`, `broadcast_detail` and `broadcast_pulse_color` to `src/tui/widgets/broadcast.rs`, and update the status.rs and live_bar.rs imports. Alternatively, re-export them from chrome temporarily.
  7. Leave the glyph policy in `chrome/mod.rs` until L03-04 moves it to `appearance.rs`.
  8. Move the unit tests next to their items.
- **Technique:** Extract Module; Move Function. **Targets:** `src/tui/widgets/chrome/{mod,frame,label,meter,text}.rs`, `src/tui/widgets/broadcast.rs`. **Effort:** M. **Risk:** low; output is byte-identical.
- **Depends on:** none. **Verify:** `cargo test --lib tui::widgets`, `cargo test --test tui_widget_rendering`, clippy.
- **Flagged by:** refactoring-guru, code-perfection, clean-code-guard. **Verdict:** CONFIRMED.

### L03-04: chrome helpers and widgets take the whole `TuiModel` to read four fields

- **Severity:** high. **Category:** boundary. **Smells:** Data Clumps; Inappropriate Intimacy; Long Parameter List (splash).
- **Locations:** `src/tui/widgets/chrome.rs:36-546` (`model: &TuiModel` parameters), `src/tui/widgets/splash.rs:63-70` (`render_with_appearance(f, theme, frame, total, show_icons, advanced)`), `src/tui/model.rs:720-726` (`symbol`, `rich_ui`).
- **Evidence:** every chrome helper except `broadcast_detail` reads only `model.theme`, `model.advanced_ui`, `model.show_icons` and `model.anim.frame`. For example, `ascii_aware` (135-141) reads `advanced_ui`, and `focus_frame` (202-220) reads `advanced_ui`, `theme` and the anim blend. Splash re-passes the same clump as loose parameters and rebuilds its own blocks and glyph choices because no model exists at splash time.
- **Impact:**
  - the presentation vocabulary depends on the largest god type;
  - unit tests of chrome must build a full model;
  - splash duplicates the logic;
  - any model split drags these signatures along.
- **Recommendation:**
  1. Add `src/tui/appearance.rs` with `#[derive(Clone, Copy, Debug)] pub struct Appearance { pub theme: Theme, pub advanced_ui: bool, pub show_icons: bool, pub frame: u64 }`.
  2. Give it the methods `rich`, `symbol(rich, ascii)`, `glyph(adv, plain)`, `glyph_char`, `phrase(key, key_ascii)`, `typographic` and `pulse(period)`. Move the bodies from chrome.rs:56-130 and model.rs:720-726.
  3. In **model.rs** (not appearance.rs), add `impl From<&TuiModel> for Appearance` and `TuiModel::appearance()`. Make `TuiModel::symbol` and `rich_ui` delegate.
  4. Migrate chrome helpers one at a time to `ui: impl Into<Appearance>`, so call sites keep passing `model`. Leave `broadcast_detail` taking the model (it reads durations) or pass the durations explicitly.
  5. Replace splash `render_with_appearance(...)` with `render(f, ui: Appearance, total_frames)`, and reuse `chrome::glyph`, `ascii_aware` and `badge`.
  6. Add an architecture guard: `src/tui/widgets/chrome/**` and `src/tui/appearance.rs` must not `use crate::tui::model`.
- **Technique:** Introduce Parameter Object; Move Function. **Targets:** `src/tui/appearance.rs`, `src/tui/widgets/chrome/`, `src/tui/widgets/splash.rs`, `src/tui/model.rs`, `tests/architecture_boundaries.rs`.
- **Effort:** L. **Risk:** a large mechanical diff. Go helper by helper. **Depends on:** L03-03.
- **Verify:** `cargo test --test tui_widget_rendering`, `cargo test --lib tui::`, `cargo test --test architecture_boundaries`.
- **Flagged by:** refactoring-guru, clean-code-guard, frontend-ui-engineering, code-complete. **Verdict:** ADJUSTED (the From impl moves to model.rs so appearance does not depend on model; the exact grep counts from the reviewer were not re-verified, but the pattern was confirmed).

### L03-05: model imports a widget type (`widgets::logs::ResourceIndex`)

- **Severity:** medium. **Category:** boundary. **Smells:** Inappropriate Intimacy / module cycle; name collision.
- **Locations:** `src/tui/model.rs:15, 466, 521, 865, 1077`; `src/tui/widgets/logs.rs:110-116, 204-262`; `src/domain/names.rs:31`.
- **Evidence:** `use … widgets::logs::ResourceIndex` at model.rs:15. `self.cached_resource_index = ResourceIndex::from_snapshot(...)` at :1077. logs.rs:111 has `pub(crate) enum ResourceKind`, and `domain::names::ResourceKind` also exists.
- **Impact:** state depends on presentation (model → widgets → model). Grepping for `ResourceKind` returns two unrelated enums.
- **Recommendation:**
  1. Move `ResourceIndex`, its `from_snapshot`/`entries` and the enum to `src/tui/log_index.rs`. Register `mod log_index` in `src/tui/mod.rs`.
  2. Rename the enum to `LogResourceKind`.
  3. logs.rs and model.rs import from `tui::log_index`.
  4. Move the `resource_index_orders_longer_names…` test with the type.
  5. Add a guard: `src/tui/model.rs` must not `use crate::tui::widgets`.
- **Technique:** Move Class; Rename. **Targets:** `src/tui/log_index.rs`, `src/tui/widgets/logs.rs`, `src/tui/model.rs`, `tests/architecture_boundaries.rs`. **Effort:** S. **Risk:** low.
- **Depends on:** none. **Verify:** `cargo test --lib tui::`, `cargo test --test tui_widget_rendering logs`, `cargo test --test architecture_boundaries`.
- **Flagged by:** refactoring-guru, code-review-and-quality. **Verdict:** CONFIRMED.

### L03-06: audio.rs mixes dB policy, hit-test geometry and rendering

- **Severity:** medium. **Category:** god-file. **Smells:** Large Module; Divergent Change; Duplicate knowledge (20·log10).
- **Locations:** `src/tui/widgets/audio.rs:58-190, 243-269, 413-637` (production lines 1-638); consumers `src/tui/mouse.rs:154` and `src/tui/render.rs:137` (both fully qualified `crate::tui::widgets::audio::…`); `src/domain/volume.rs:42-48`.
- **Evidence:** `linear_to_db` (89-95) snaps `<1e-7` to `FLOOR_DB`, otherwise computes `(20*log10).clamp(FLOOR_DB, 0)`. `mul_to_db` returns `NEG_INFINITY` for `<=0`, otherwise `20*log10`.
- **Verifier parity analysis:** `mul_to_db(x).clamp(FLOOR_DB, 0)` equals `linear_to_db(x)` for every x:
  - negative or zero x: −∞ clamps to the floor;
  - tiny positive x: a large negative value clamps to the floor;
  - NaN: both paths give NaN.

  The swap is safe.
- **Impact:** mouse depends on a rendering module for geometry, and meter policy cannot be tested in isolation.
- **Recommendation:**
  1. Convert to `src/tui/widgets/audio/mod.rs` (render, RowPlan) with `pub use geometry::{strip_index_at, strip_layout, visible_strips};`.
  2. Create `audio/geometry.rs`: `STRIP_MIN_WIDTH`, `STRIP_MAX_WIDTH`, `STRIP_GAP`, `visible_strips`, `first_visible_strip`, `strip_layout`, `strip_index_at` and their tests.
  3. Create `audio/meter.rs`: `FLOOR_*`, `RED_DB`, `YELLOW_DB`, `linear_to_db`, `zone_color`, `unlit_color`, `sub_bounds`, `MeterColumn(s)`, `meter_columns`, `MeterMark`, `meter_mark`, `meter_color`, `scale_labels` and their tests.
  4. Create `audio/strip.rs`: `render_strip`, `strip_lines`, `strip_tag`, `gain_text`, `footer_line`, `meter_line`, `fader_span`, `meter_spans`, `stacked_cell`, `scale_span`.
  5. Optional, separate commit: replace the body of `linear_to_db` with `(crate::domain::volume::mul_to_db(f64::from(level)) as f32).clamp(FLOOR_DB, 0.0)`. Run `silence_reads_as_the_meter_floor` and the full-scale test before and after. tui → domain is the allowed direction.
  6. Optionally point mouse.rs and render.rs at `widgets::audio::geometry::…`.
- **Technique:** Extract Module; Substitute Algorithm. **Targets:** `src/tui/widgets/audio/{mod,geometry,meter,strip}.rs`. **Effort:** M. **Risk:** low.
- **Depends on:** none. **Verify:** `cargo test --lib tui::widgets::audio`, `cargo test --test tui_widget_rendering audio`, `cargo test --test tui_widget_rendering clicks_map_to_the_rows_ratatui_actually_drew`.
- **Flagged by:** refactoring-guru, code-perfection, rust-linux-apps. **Verdict:** ADJUSTED (parity proven; the mul_to_db reuse is optional and low value; the consumers use fully qualified paths).

### L03-07: stream-health policy inside the stats widget; long render; seven-parameter drop_line

- **Severity:** medium. **Category:** ddd-misplacement. **Smells:** misplaced policy; Long Method; Long Parameter List.
- **Locations:** `src/tui/widgets/stats.rs:31-74` (thresholds, Health, worse), `76-163` (render), `220-247` (drop_line), `314-357` (fps_health, frame_health, drop_rate, drop_health).
- **Evidence:** `fn drop_line(model, name, skipped, total, rate, health, scope)` at 220-228 is called twice with parallel arguments. render calls `chrome::panel(…, stats.map(|s| s.active_fps.round() as usize).unwrap_or(0), false, model)` (81-88).
- **Impact:** the health verdict cannot be reused (for example by the live bar or a CLI) without importing a widget.
- **Recommendation:**
  1. Create `src/tui/stream_health.rs` (no ratatui): `Health` plus `worse`, the threshold consts, `DropStat { skipped, total, rate: Option<f64>, health }`, `StreamHealth { fps, target_fps, fps_health, frame_usage, frame_health, render: DropStat, output: DropStat, verdict }`, and `pub fn assess(stats: &ObsStats, …) -> StreamHealth`. Mirror the inputs render uses today exactly.
  2. Keep `fn health_color(Health, Theme) -> Color` in stats.rs.
  3. render builds a `StreamHealth`, then maps it to lines. `drop_line(model, label, &DropStat, scope)`.
  4. Move the unit tests for `fps_health`, `frame_health`, `drop_health` and `worse`.
- **Technique:** Extract Module; Introduce Parameter Object; Extract Method. **Targets:** `src/tui/stream_health.rs`, `src/tui/widgets/stats.rs`. **Effort:** M. **Risk:** low.
- **Depends on:** none. **Verify:** `cargo test --lib tui::stream_health`, `cargo test --test tui_widget_rendering stats`.
- **Flagged by:** refactoring-guru, code-complete, clean-code-guard. **Verdict:** CONFIRMED.

### L03-08: logs `highlight_message` is an 85-line tokenizer loop in the rendering file

- **Severity:** medium. **Category:** code-smell. **Smells:** Long Method; Large Module.
- **Locations:** `src/tui/widgets/logs.rs:118-202` (loop), `264-427` (matchers, KeywordClass, KEYWORDS, token_style), `:92` (`ratatui::style::Modifier::BOLD` fully qualified although `Modifier` is imported).
- **Evidence:** a `while cursor < message.len()` loop with five branches (resource match, quoted string, arrow, word token, single char), each mutating the cursor and pushing spans.
- **Impact:** adding a token class means editing the loop. Only `render` and `log_line` are widget code.
- **Recommendation:**
  1. Create `src/tui/widgets/logs/mod.rs`: render, log_line, style_for_level, level_label.
  2. Create `logs/highlight.rs`: highlight_message, resource_matches, exact_resource_kind, is_boundary_word_char, is_token_char, resource_style, KeywordClass, KEYWORDS, token_style.
  3. Split the loop body into `resource_token`, `quoted_token`, `arrow_token` and `word_token`, each returning `Option<(usize, Style)>`, chained in today's precedence order: resource, quote, arrow, word, then a single char fallback.
  4. Replace the fully qualified `Modifier` at :92.
  5. Run the existing highlight tests unchanged before and after.
- **Technique:** Extract Method; Extract Module. **Targets:** `src/tui/widgets/logs/{mod,highlight}.rs`. **Effort:** M. **Risk:** medium; precedence must be preserved.
- **Depends on:** L03-05. **Verify:** `cargo test --lib tui::widgets::logs`, `cargo test --test tui_widget_rendering logs`.
- **Flagged by:** refactoring-guru, code-complete. **Verdict:** CONFIRMED.

### L03-09: bordered-block chain hand-rolled outside chrome

- **Severity:** medium. **Category:** duplication. **Smell:** Duplicate Code.
- **Locations:**
  - `src/tui/widgets/audio.rs:290-298`
  - `src/tui/widgets/scene_profile.rs:54-73`
  - `src/tui/widgets/which_key.rs:148-161`
  - `src/tui/widgets/settings.rs:30-37`
  - `src/tui/widgets/splash.rs:88-101, 177-181, 283-293`
  - existing helpers `chrome.rs:36-54, 419-428`
- **Evidence:** which_key builds `Block::default().borders(ALL).border_type(Rounded).border_style(fg border_focus).style(bg surface_hi()).title(..)`, then calls `ascii_aware`, `Clear` and `Paragraph::new(lines).block(block)`. settings.rs:30-37 builds a Double-border block **with no surface fill**, unlike other cards.
- **Impact:** the token rules (surface for cards, surface_hi for overlays) are repeated at each site, and settings has already drifted.
- **Recommendation:**
  1. In `chrome/frame.rs`, add `fn card(ui, border_type, border_color, fill: Color, title) -> Block`. Implement `bordered` and `panel_badged` with it.
  2. Add `fn overlay(ui, title) -> Block` (Rounded, border_focus, surface_hi, ascii-aware) and `fn render_overlay(f, popup, block) -> Option<Rect>` (Clear plus frame).
  3. scene_profile and which_key use `render_overlay`. which_key then renders `Paragraph::new(lines)` into the returned inner rect.
  4. audio strips use `card`.
  5. The settings fill decision is a separate visible change.
  6. Splash migrates only after L03-04.
- **Technique:** Extract Function. **Targets:** `src/tui/widgets/chrome/frame.rs` and the listed widgets. **Effort:** M. **Risk:** low.
- **Depends on:** L03-03. **Verify:** `cargo test --test tui_widget_rendering` (which_key_*, scene_profile_*, settings_*, audio_*).
- **Flagged by:** refactoring-guru, frontend-ui-engineering, frontend-design. **Verdict:** CONFIRMED.

### L03-10: three popup-centring implementations

- **Severity:** medium. **Category:** duplication. **Smells:** Duplicate Code; Feature Envy.
- **Locations:** `src/tui/widgets/splash.rs:42-55` (Layout-based `centered`), `src/tui/widgets/scene_profile.rs:120-146` (`share` and `centred`, u32-safe), `src/tui/widgets/which_key.rs:118-128` (inline arithmetic).
- **Impact:** the u16-overflow fix in `share` protects only one site.
- **Recommendation:**
  1. In `src/tui/layout.rs`, add `pub fn centered_rect(area, w, h) -> Rect` and `pub fn centered_share(area, pct_w, pct_h, min_w, min_h) -> Rect`. Move `share` there.
  2. **Characterise first.** Add a unit test comparing `splash::centered` with the arithmetic version over widths and heights 1..200. Ratatui's Layout with `Min(0)` gaps can round the odd cell differently. If they differ, keep two functions, or keep the Layout implementation for splash.
  3. Replace the call sites. Move the scene_profile overflow tests into layout.rs.
- **Technique:** Move Function. **Targets:** `src/tui/layout.rs` and the three widgets. **Effort:** S. **Risk:** low once parity is characterised.
- **Depends on:** none. **Verify:** `cargo test --lib tui::layout`, `cargo test --test tui_widget_rendering splash scene_profile which_key`.
- **Flagged by:** refactoring-guru, rust-linux-apps. **Verdict:** CONFIRMED.

### L03-11: glyph and symbol switch mixed up for the same glyph class

- **Severity:** medium. **Category:** ux-tui. **Smells:** Primitive Obsession (`(&str,&str)` pairs); Shotgun Surgery.
- **Locations:** `src/tui/widgets/scene_profile.rs:175-180` (caret uses `model.symbol("█","_")`), `src/tui/widgets/command_palette.rs:80-83` (caret uses `chrome::glyph`), `src/tui/widgets/which_key.rs:94-97` (arrow uses `model.symbol("→ ","> ")`), `src/tui/actions.rs:511-514, 612-615` (`t!(model.symbol("…delete_asked", "…delete_asked_ascii"))`), the rule at `src/tui/widgets/chrome.rs:56-92` and `locales/en.yml:115-121`.
- **Impact:** with icons off and Unicode on, the two carets differ, and `_ascii` keys are chosen by the wrong switch.
- **Recommendation:**
  1. After L03-04, add `KeyPair { advanced: &'static str, plain: &'static str }` with `key(ui)` in appearance.rs.
  2. Visible change, test first: switch scene_profile.rs:177 and which_key.rs:95 to `glyph`, and actions.rs:511 and 612 to `chrome::phrase`/`KeyPair::key`. Assert with the existing `*_follows_unicode_support_rather_than_the_icon_switch` pattern (show_icons=false, advanced_ui=true).
  3. Add a guard source scan. **Verifier note:** actions.rs puts the key on the next line, so the scan must strip whitespace before matching `model.symbol("tui.` or match the regex `symbol\(\s*"tui\.`.
- **Technique:** Introduce Parameter Object. **Targets:** `src/tui/appearance.rs`, `src/tui/widgets/scene_profile.rs`, `src/tui/widgets/which_key.rs`, `src/tui/widgets/name_list.rs`, `src/tui/actions.rs`, `tests/architecture_boundaries.rs`.
- **Effort:** M. **Risk:** behaviour changes only in the icons-off/Unicode-on mode. **Depends on:** L03-04 (KeyPair only; the three one-line fixes can land earlier).
- **Verify:** `cargo test --test tui_widget_rendering follows_unicode_support`.
- **Flagged by:** frontend-ui-engineering, clean-code-guard, refactoring-guru. **Verdict:** ADJUSTED (guard regex must handle multiline; the fixes are decoupled from KeyPair).

### L03-12: user-facing literals bypass `t!`

- **Severity:** medium. **Category:** ux-tui / convention.
- **Locations:**
  - `src/tui/widgets/stats.rs:173` ("FPS"), `:177` ("  target {}"), `:191-192` ("{}% budget", "-- budget"), `:198` ("FRAME")
  - `src/tui/widgets/live_bar.rs:64` ("SCN"), `:135` ("FPS {:.1}"), `:142` ("NET {bitrate} "), `:200` ("CPU"), `:210` ("MEM"), `:297` (compact "CPU {}%  FPS {}  MEM {}MB  {}"), `:282-283` ("{}kbps", "--kbps")
  - `src/tui/widgets/header.rs:69` ("frame {:06}")
  - `src/tui/widgets/settings.rs:113-147` (PREVIEW_ROWS: "SCENE ACTIVE", "connected", "warning", "info", "muted text", "selected row")
  - `src/tui/widgets/logs.rs:439-447` (level_label)
  - `src/tui/widgets/splash.rs:129, 212, 299-300`
- **Impact:** mixed-language UI in uk, against CLAUDE.md's rule that every user-facing message goes through `rust_i18n::t!`.
- **Recommendation:**
  1. Add keys under `tui.stats.*`, `tui.panels.live_bar.*` (with placeholders for compact_metrics), `tui.panels.settings.preview_*` and `tui.logs.level_*`. Mirror them in `contrib/locales/uk.yml`; acronyms may keep the same value. en output stays byte-identical.
  2. Where `{:<7}` or `{:<5}` padding is applied to a now-translated label, pad by display columns with `chrome::text::pad_end` (L03-21).
  3. Splash brand words either get keys or are allowlisted with a comment in en.yml.
  4. The header frame counter is handled in L03-27.
- **Technique:** Replace Magic Literal with Lookup. **Targets:** the locale files and the listed widgets. **Effort:** M. **Risk:** low in en.
- **Depends on:** L03-21 (for padding). **Verify:** `cargo test --test tui_widget_rendering`.
- **Flagged by:** frontend-ui-engineering, code-review-and-quality. **Verdict:** ADJUSTED (live_bar evidence corrected to format strings at 135/142/297 plus the kbps literals; dependency added).

### L03-13: settings preview title uses `theme.label`, not `display_label()`

- **Severity:** medium. **Category:** ux-tui.
- **Locations:** `src/tui/widgets/settings.rs:155`; `src/tui/theme.rs:305-311`.
- **Evidence:** `t!("tui.panels.settings.preview", theme = theme.label)`. The list rows use `display_label`.
- **Recommendation:**
  1. Test: render settings with MONO active and assert the preview title contains `MONO.display_label()`.
  2. Change the call to `theme.display_label()`.
  3. Optionally narrow `Theme.label` visibility.
- **Technique:** Encapsulate Field. **Targets:** `src/tui/widgets/settings.rs`, `src/tui/theme.rs`. **Effort:** S. **Risk:** none in en.
- **Depends on:** none. **Verify:** `cargo test --test tui_widget_rendering settings`.
- **Flagged by:** frontend-ui-engineering, code-review. **Verdict:** CONFIRMED.

### L03-14: palette result leaks Unicode in ASCII mode

- **Severity:** medium. **Category:** ux-tui.
- **Locations:** `src/tui/widgets/command_palette.rs:44-66` (text rendered raw); `src/tui/daemon.rs:28, 523`; `locales/en.yml:271` (help_line contains `—`), `:281` (volume_set contains `→`); `tests/tui_widget_rendering.rs:1601-1660` (simplified test never sets last_result).
- **Recommendation:**
  1. Failing test: `advanced_ui=false`, set the last result to the en `volume_set` text, advance ticks until the reveal completes, render the palette and assert `is_ascii()` on the buffer text.
  2. Add `volume_set_ascii` and `help_line_ascii` keys (en and uk), and select them in daemon.rs with `phrase` on the model's appearance.
  3. Extend the simplified-UI test with stats, which_key, scene_profile and a last_result.
- **Technique:** bug fix plus test. **Targets:** `src/tui/daemon.rs`, `locales/en.yml`, `contrib/locales/uk.yml`, `tests/tui_widget_rendering.rs`. **Effort:** S. **Risk:** low.
- **Depends on:** none. The reviewer listed L03-11, but `chrome::phrase` already exists, so the dependency is unnecessary. **Verify:** `cargo test --test tui_widget_rendering simplified_ui`.
- **Flagged by:** frontend-ui-engineering, rust-linux-apps. **Verdict:** ADJUSTED (dependency removed).

### L03-15: focus shown only by colour in ASCII mode

- **Severity:** medium. **Category:** ux-tui / accessibility.
- **Locations:** `src/tui/widgets/chrome.rs:135-141` (`ascii_aware` replaces the border set), `:202-220` (focus_frame Thick vs Rounded), `:419-428`.
- **Evidence:** in ASCII mode `block.border_set(ASCII_BORDER)` overrides the border type, so focused and unfocused panels draw identical `+-|` borders. Only the colour differs.
- **Recommendation:** visible change, ship it separately.
  1. Add `ASCII_BORDER_FOCUSED` (e.g. `#` corners, `=` horizontals).
  2. Add `ascii_aware_focus(block, ui, focused)` and use it in `panel_badged` and the audio strips.
  3. Test that focused and unfocused panels in ASCII mode differ in the top-left cell.
  4. Check existing `+`-corner assertions.
- **Targets:** `src/tui/widgets/chrome/frame.rs`. **Effort:** S. **Risk:** visible for ASCII users.
- **Depends on:** L03-03. **Verify:** `cargo test --test tui_widget_rendering`.
- **Flagged by:** frontend-ui-engineering, frontend-design. **Verdict:** CONFIRMED.

### L03-16: muted text below WCAG 4.5:1 on the panel surface in most themes

- **Severity:** medium. **Category:** ux-tui / accessibility.
- **Locations:** `src/tui/theme.rs:108-182` (palettes), `:317-322` (surface = lift(SURFACE_MIX=0.045)), `:390-417` (selection_style); `src/tui/widgets/chrome.rs:464-479` (placeholders in `theme.muted`).
- **Evidence:** the verifier recomputed nord as muted 0x616E88 on surface ≈ **2.16:1**, which matches the reviewer. The reviewer reports 24 of 28 themes below 4.5. Those other values were not re-verified.
- **Recommendation:** visible change, ship it separately.
  1. Add `contrast_ratio` in `src/tui/color.rs` and a characterisation test that prints per-theme ratios.
  2. Add a derived token `Theme::muted_text()` that blends muted toward fg until it reaches at least 4.5 against `surface()`. Keep muted unchanged where it already passes, and return muted as-is for non-RGB colours (mono).
  3. Use it in `placeholder*` and the panel hint span. Leave decorative muted (ticks, borders) alone.
  4. Treat the selection tint the same way, keeping the existing "visible but not shouting" tests.
  5. Turn the characterisation test into an assertion.
- **Targets:** `src/tui/theme.rs` (later `theme/tokens.rs`), `src/tui/color.rs`, `src/tui/widgets/chrome/label.rs`. **Effort:** M. **Risk:** visible colour shift.
- **Depends on:** none (L03-22 is optional). **Verify:** `cargo test --lib tui::theme`, `cargo test --test tui_widget_rendering`.
- **Flagged by:** frontend-design, frontend-ui-engineering. **Verdict:** ADJUSTED (one ratio independently verified; the rest attributed to the reviewer).

### L03-17: Long Parameter Lists in presentation helpers

- **Severity:** medium. **Category:** code-smell. **Smells:** Long Parameter List; Flag Argument.
- **Locations:** `src/tui/widgets/chrome.rs:349-358` (panel, 6 params), `:374-382` (panel_badged, 7); `src/tui/widgets/live_bar.rs:221-229` (meter, 7); `src/tui/widgets/stats.rs:220-228` (drop_line, 7); `src/tui/widgets/splash.rs:63-70` (6); `src/tui/widgets/stats.rs:81-88` (FPS passed as the "count" badge).
- **Recommendation:**
  1. Add `PanelTitle<'a> { icon, label, count: Option<usize>, badge: Option<&'a str>, hint }` and `panel(title, focused, ui)`. Keep the old functions as wrappers until migration finishes.
  2. Moving stats to `count: None` is a separate visible change.
  3. Add `live_bar::MeterSpec`.
  4. drop_line goes through L03-07, splash through L03-04.
- **Technique:** Introduce Parameter Object. **Effort:** M. **Risk:** low.
- **Depends on:** L03-03, L03-04, L03-07. **Verify:** `cargo test --test tui_widget_rendering`.
- **Flagged by:** refactoring-guru, code-complete, clean-code-guard. **Verdict:** CONFIRMED.

### L03-18: which_key and mouse re-derive geometry that layout and chrome already decided

- **Severity:** medium. **Category:** boundary. **Smells:** Inappropriate Intimacy; duplicated knowledge (1-cell border).
- **Locations:** `src/tui/widgets/which_key.rs:118-128` (`crate::tui::layout::PALETTE_ROW_HEIGHT` inline path at :125); `src/tui/layout.rs:48` (pub const); `src/tui/mouse.rs:130-139` (`inner()` hard-codes 1 cell), `:154`; `src/tui/render.rs:137` (`width.saturating_sub(2)`).
- **Recommendation:**
  1. Change the signature to `which_key::render(f, frame_area, anchor: Rect, model)`, compute `y = anchor.y.saturating_sub(height)`, pass `areas.palette` from render.rs, and make `PALETTE_ROW_HEIGHT` private (the layout test at :255 lives in the same module).
  2. Panel renderers return their inner `Rect` from `chrome::frame` and store it in Hitboxes, so mouse.rs stops calling `inner()`.
  3. Keep the `clicks_map_to_the_rows_ratatui_actually_drew` test.
- This crosses into the input lane, so coordinate there.
- **Technique:** Parameterize; Move Field. **Effort:** M. **Risk:** low.
- **Depends on:** none. **Verify:** `cargo test --test tui_widget_rendering which_key clicks_map`, `cargo test --lib tui::mouse`.
- **Flagged by:** refactoring-guru, rust-linux-apps. **Verdict:** CONFIRMED.

### L03-19: `layout::compute` takes `&Frame` but only reads `area()`

- **Severity:** low. **Smell:** excess dependency.
- **Locations:** `src/tui/layout.rs:83-84`, tests at `180-194`; `src/tui/render.rs:35`.
- **Recommendation:**
  1. Change the signature to `compute(area: Rect, show_stats: bool)`.
  2. render.rs calls `compute(f.area(), …)`.
  3. Tests use `Rect::new(0,0,w,h)` and drop the TestBackend.
- **Technique:** Replace Parameter with Value. **Effort:** S. **Risk:** none.
- **Verify:** `cargo test --lib tui::layout`, `cargo test --test tui_widget_rendering`.
- **Flagged by:** refactoring-guru, code-complete. **Verdict:** CONFIRMED.

### L03-20: `connection::render` is dead in production

- **Severity:** low. **Category:** dead-code.
- **Locations:** `src/tui/widgets/connection.rs:63-103`; callers only in `tests/tui_widget_rendering.rs:543, 559, 575`; production uses only `render_unavailable` (`src/tui/render.rs:38`).
- **Recommendation:** ask the maintainer first. If approved:
  1. Delete the function and its three tests.
  2. Delete the `tui.connection.*` keys it alone uses, in en and uk. Grep each key before removing it; `title_unavailable` stays.
- **Effort:** S. **Risk:** none if it is not planned for re-enabling.
- **Verify:** `cargo test --all-targets`, `grep -rn 'tui.connection.' src locales contrib`.
- **Flagged by:** code-review-and-quality, clean-code-guard. **Verdict:** CONFIRMED.

### L03-21: `which_key::fit_to_columns` duplicates `truncate_to_cells`; both truncate by char

- **Severity:** low. **Category:** duplication.
- **Locations:** `src/tui/widgets/which_key.rs:39-52`; `src/tui/widgets/chrome.rs:553-577`.
- **Recommendation:**
  1. Add `chrome::text::pad_end(text, cols)` (truncate, then right-pad to cols) and replace `fit_to_columns` with it, keeping the doc rationale.
  2. Optional, separate change: grapheme iteration via `unicode-segmentation`, declared as a direct dependency. Tests: family emoji and flag.
- **Technique:** Extract Function. **Effort:** S. **Risk:** low.
- **Depends on:** L03-03. **Verify:** `cargo test --test tui_widget_rendering which_key`.
- **Flagged by:** refactoring-guru, rust-linux-apps. **Verdict:** CONFIRMED.

### L03-22: theme.rs mixes catalog, config parsing, i18n and tokens, and borrows blend from anim

- **Severity:** low. **Category:** god-file / dependency direction. **Smell:** Divergent Change.
- **Locations:** `src/tui/theme.rs:1-419` (production), `anim::blend` calls at `:343, 349, 373, 404`; `src/tui/anim.rs:62`.
- **Recommendation:**
  1. Create `src/tui/color.rs` and move `blend` there. anim keeps `pub use crate::tui::color::blend;`.
  2. Create `src/tui/theme/{mod,catalog,custom,tokens}.rs` per §4.2, with re-exports keeping `crate::tui::theme::{Theme, ALL, at}` stable.
  3. Move the tests with their items.
- **Technique:** Extract Module. **Effort:** M. **Risk:** low.
- **Depends on:** L03-01. **Verify:** `cargo test --lib tui::theme`, `cargo test --test tui_widget_rendering`.
- **Flagged by:** refactoring-guru, frontend-design. **Verdict:** CONFIRMED.

### L03-23: silent fallbacks in theme lookup

- **Severity:** low. **Category:** error-handling.
- **Locations:** `src/tui/theme.rs:248-256` (by_id falls back to CLAUDE), `:313-315` (`index` → `unwrap_or(0)`); `src/tui/model.rs:1036`; tests `theme.rs:471`, `model.rs:2171`.
- **Recommendation:**
  1. Change `index(self) -> Option<usize>`. model.rs:1036 becomes `.unwrap_or(0)` and the tests become `Some(i)`. Behaviour is unchanged.
  2. Separate change, coordinated with config: warn on an unknown `ui.theme` through tracing plus an i18n key.
- **Technique:** Replace Sentinel with Option. **Effort:** S. **Risk:** none for step 1.
- **Verify:** `cargo test --lib tui::theme`, `cargo test --lib tui::model`.
- **Flagged by:** clean-code-guard, code-review-and-quality. **Verdict:** ADJUSTED (test call sites listed; the verify command is split, because `cargo test` takes one filter).

### L03-24: flag arguments

- **Severity:** low. **Smells:** Flag Argument; Speculative Generality.
- **Locations:** `src/tui/widgets/chrome.rs:151-189` (`heading_inner(bold)`, `heading_unbolded` with its single caller `settings.rs:171`, whose comment admits the difference is accidental), `:481-488` (`status_dot(active, fancy)`); `src/tui/widgets/splash.rs:132-137, 157-159` (`rich` means show_icons in one function and advanced_ui in another); `src/tui/widgets/live_bar.rs:36` (`include_badges`).
- **Recommendation:**
  1. Get a maintainer decision on the settings heading weight (normalising is visible), then delete `heading_unbolded` and the `bold` parameter.
  2. Change to `status_dot(active, ui)`.
  3. Rename the splash parameters to `icons` and `unicode`, then replace them with `Appearance` after L03-04.
  4. Optionally add `live_bar` `BadgeMode`.
- **Effort:** S. **Risk:** low.
- **Depends on:** L03-04 (splash only). **Verify:** `cargo test --test tui_widget_rendering`.
- **Flagged by:** clean-code-guard, refactoring-guru. **Verdict:** CONFIRMED.

### L03-25: two overlapping ASCII fallbacks applied to the same text

- **Severity:** low. **Category:** duplication of knowledge.
- **Locations:** `src/tui/widgets/scene_profile.rs:264-279, 372-386` (`typographic(phrase(key, key_ascii))`), `:192-221`; `src/tui/widgets/chrome.rs:113-130`; `locales/en.yml:115-121`.
- **Recommendation:**
  1. Document the rule in en.yml and on `typographic`: any non-ASCII except `…` and `—` requires an `_ascii` sibling, and `typographic` applies only to keys without one.
  2. Remove the redundant `typographic` wrapping at 267-274 and 377-383. This is a no-op change, because the `_ascii` values are ASCII. Confirm in en.yml before removing.
  3. Add a locale-lint test over `locales/en.yml`, with an allowlist for brand art.
- **Effort:** S. **Risk:** low.
- **Depends on:** none. **Verify:** `cargo test --test tui_widget_rendering scene_profile`.
- **Flagged by:** clean-code-guard, frontend-ui-engineering. **Verdict:** ADJUSTED (L03-11 dependency dropped; it is independent).

### L03-26: comment rot

- **Severity:** low. **Smells:** Comments (history instead of why); Naming.
- **Locations:** `src/tui/widgets/chrome.rs:78` (cites `locales/en.yml:112-117`; the rule now sits at ~115-121), history paragraphs throughout the chrome docs; `src/tui/widgets/live_bar.rs:284-285` (orphan doc lines on memory_scale); `src/tui/widgets/settings.rs:13-19` (module doc glued to the fn doc); `self_badge`.
- **Recommendation:**
  1. Trim history narration to why-statements.
  2. Cite the YAML section by name, not by line.
  3. Delete live_bar.rs:284-285.
  4. Move settings.rs:13-16 to `//!`.
  5. Rename `self_badge` to `filter_badge_span`.
- **Effort:** S. **Risk:** none.
- **Verify:** `cargo doc --no-deps`, clippy.
- **Flagged by:** clean-code-guard, code-perfection. **Verdict:** CONFIRMED.

### L03-27: off-token or misleading visuals

- **Severity:** low. **Category:** ux-tui. **Smell:** inconsistent design tokens.
- **Locations:**
  - `src/tui/widgets/settings.rs:144-146`: solid highlight in the preview vs the real blended `selection_style`.
  - `src/tui/widgets/splash.rs:331-338`: `fg(theme.bg)` on a pill instead of `on_color`.
  - `src/tui/theme.rs:360-362`: magic neutrals 0x141218 and 0xF6F3EE.
  - `src/tui/widgets/live_bar.rs:50`: the heading is always the danger→warning gradient, even when idle.
  - `src/tui/widgets/header.rs:68-71`: a ticking `frame {:06}` counter.
- **Recommendation:** all visible changes; get design sign-off and ship each separately.
  1. The preview uses `selection_style(true)`.
  2. Splash uses `on_color(color)`.
  3. Name the neutrals `ON_COLOR_DARK` and `ON_COLOR_LIGHT`. This step alone is a pure refactor.
  4. Idle heading uses accent/accent_alt.
  5. Remove the frame counter or move it behind a debug flag.
- **Effort:** S. **Risk:** visible only.
- **Verify:** `cargo test --test tui_widget_rendering`.
- **Flagged by:** frontend-design, frontend-ui-engineering. **Verdict:** CONFIRMED.

### L03-28: widget imports the systemd service module

- **Severity:** low. **Category:** boundary.
- **Locations:** `src/tui/widgets/connection.rs:11, 43`; `src/service/systemd_user_service.rs:14`; also `src/cli/client_commands.rs:17`, `src/cli/router.rs:464`.
- **Recommendation:**
  1. Create `src/service/hints.rs` with the const, and re-export it from `systemd_user_service`.
  2. connection.rs imports `service::hints`.
  3. Add a guard: `src/tui` must not `use service::systemd_user_service`.
- **Effort:** S. **Risk:** none.
- **Verify:** `cargo test --test architecture_boundaries`, `cargo test --test tui_widget_rendering`.
- **Flagged by:** code-review-and-quality. **Verdict:** CONFIRMED.

### L03-29: 2736-line widget test monolith with state gaps

- **Severity:** low. **Category:** test-smell.
- **Locations:** `tests/tui_widget_rendering.rs` (2736 lines), `:1405-1423` (palette checks only success text), `:1601-1660` (simplified test omits stats, which_key, scene_profile and last_result).
- **Recommendation:**
  1. Convert to `tests/tui_widget_rendering/main.rs` with per-widget modules. The cargo target name stays the same, and the inline `mod support { … }` convention is kept.
  2. Add tests for: palette error colour (after L03-02), an ASCII last_result (L03-14), the extended global ASCII test, logs Warn/Error badges, and the settings preview label.
- **Effort:** M. **Risk:** none.
- **Verify:** `cargo test --test tui_widget_rendering`.
- **Flagged by:** code-review-and-quality, rust-linux-apps. **Verdict:** CONFIRMED.

## 6. Strengths to preserve

- `chrome::frame` returns `Option<Rect>`, so panels bail out on a collapsed interior. Degenerate-area tests cover this.
- Widgets hold no scroll state. Lists return Ratatui's settled offset, and render.rs stores it in Hitboxes, so clicks map to what was actually drawn.
- `name_list::NameListPanel` uses const specs and fn-pointer selectors. profiles.rs and collections.rs are about 20-line configurations.
- The derived tokens (surface, surface_hi, track, on_color, gradient, selection_style) restyle custom themes consistently. Tests check that selection tints are visible and fainter when unfocused.
- The mono theme keeps `Color::Reset`, and every token degrades gracefully when there are no RGB channels.
- Truncation is cell-width aware, the reasons are documented, and u16 overflow-safe `share` has a regression test.
- Audio strip geometry is a pure function shared by render and mouse, with thorough windowing and hit-test tests.
- The logs `ResourceIndex` keeps a sorted-longest-first invariant, and a test pins it.
- Empty and degraded states are explicit: no audio inputs, too narrow, all scenes hidden plus the undo key, waiting for metrics, no completions.
- Layout constants are named, documented and pinned by boundary-width tests.
- TestBackend rendering tests include icons-off/Unicode-on cross-switch tests.
- The `theme!` macro removed about 500 lines without losing type safety.

## 7. Refuted findings appendix

None of the 29 findings was refuted. Corrections applied during verification:

- **Prior-refactor assessment:** b011b90 and c516762 *did* touch the widget layer (logs.rs, chrome.rs, audio, and others). The original claim that they did not was wrong.
- **L03-02:** the interim shim must keep prefix classification so existing error colours do not regress.
- **L03-04 and §4.2:** `From<&TuiModel> for Appearance` lives in model.rs, to keep dependencies pointing inward.
- **L03-06:** mul_to_db parity was proven and the reuse made optional.
- **L03-11:** the guard regex must match the multiline `symbol(\n "tui.` form.
- **L03-12:** live_bar evidence corrected.
- **L03-14 and L03-25:** the unnecessary L03-11 dependencies were dropped.
- **L03-16:** one ratio verified; the rest attributed to the reviewer.
- **L03-23:** verify commands split.
