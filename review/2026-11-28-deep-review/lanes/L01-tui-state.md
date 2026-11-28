# Lane L01: TUI state (deep review, verified)

## 1. Header

| Field | Value |
|---|---|
| Lane | L01-tui-state |
| Scope | `src/tui/model.rs` (2948 lines: 1703 production + 1245 test, `#[cfg(test)]` at line 1704), `src/tui/event_applier.rs` (136), `src/tui/session.rs` (34), `src/tui/series.rs` (72), `src/tui/render.rs` (142) |
| Date | 2026-11-28 |
| Repo state | `main` at `89a1e92` (v0.9.1), clean tree |
| Mode | Read-only. The verifier re-opened every cited line range and checked it with grep. No cargo run (lane rule). |

Skills the reviewer applied:
- `refactoring-guru`: smell names, the smallest behavior-preserving technique, one boundary per step, stop condition.
- `code-perfection`: smell gate (Large Class, Data Clumps, Feature Envy, Shotgun Surgery, Primitive Obsession, Flag Argument, Dead Code, Middle Man).
- `clean-code-guard` (review mode): SRP, DRY of knowledge, dead code, fake encapsulation.
- `code-complete`: routine size, naming, data types, magic numbers, error variants.
- `code-review-and-quality`: five axes, "relocates vs reduces complexity", dead-code hygiene (ask before deleting), change sizing.
- `code-review`: evidence discipline; behavior defects kept apart from refactors.
- `rust-systems-contracts`: borrow plan for disjoint field borrows, pub-field contracts, re-export transition.
- `rust-linux-apps`: Ratatui guidance (keep state and policy testable outside the UI; input and mode precedence).
- `frontend-ui-engineering`: state placement, container/presentation split, component-size red flag.

Skills that did not apply:
- `frontend-dev-guidelines`: React/MUI/TanStack only. Only the "one feature directory per domain with a public index" idea carries over, to `model/` and `model/scene_profile/`.
- `frontend-design`: visual direction. This lane covers no look-and-feel.
- `security-and-hardening`, `security-best-practices`: no trust boundary in this scope beyond JSON decoding in `event_applier`, and that path is judged correct. `security-best-practices` has no Rust references.
- `performance-engineering`: there is no load or SLO task. Only one perf-adjacent finding exists (L01-18, sampling).
- `architecture-review`: needs the Ontoly CLI/MCP, which is absent. Dependency claims come from grep of `use` lines.
- `workflow-authoring`, `planning-and-task-breakdown`: these govern the orchestration and the final plan, not this lane's evidence. The migration order in section 4 follows the planning rule of dependency-ordered, verifiable slices.

## 2. Summary

Findings: 25 confirmed or adjusted (3 high, 10 medium, 12 low). 0 refuted.

- **High (3).** `TuiModel` is a god type: 30 fields covering 11 concerns, with a ~1058-line impl block at `model.rs:645-1702` (L01-01). `model.rs` is a 2948-line god file holding 14 public types (L01-02). The scene-profile editor workflow (~540 lines, 25 `scene_profile_*` methods) lives on the aggregate instead of on `SceneProfileEditor` (L01-03).
- **Dependency direction is inverted inside the TUI (L01-06, medium).** The state module imports `tui::input::MAX_COUNT`, `tui::keymap::Pending` and `tui::widgets::logs::ResourceIndex`, and it calls `crate::tui::completion::compute(&input, self)` through an inline path that the `use`-only guards cannot see. Every one of those modules imports `tui::model` back.
- **Domain knowledge is duplicated across layers and the copies disagree (L01-04, L01-05, medium).** `same_scene_profile_name` exists twice, word for word: `tui/model.rs:369-376` and `server/command_executor.rs:984-989`. The TUI picker counts hidden *entries*; the daemon counts hidden *scenes*. With `hidden: ["Main", "main"]`, the picker shows "2 hidden" and the daemon's save reply says `hidden: 1`.
- **Two real UX defects (behavior changes; each needs its own commit).**
  - L01-17: on the disconnected screen, `:` opens a palette that `render.rs` never draws, because it returns at line 50 before line 70.
  - L01-18: metric sparklines take a sample on every state broadcast, not on each stats poll, so a burst of scene, mute or volume events flattens their history.
- **Encapsulation exists only in comments (L01-07, L01-11, L01-14, L01-16, L01-25; medium/low).**
  - `connected_to_daemon` is a `pub bool` written at 6 sites in 3 files.
  - `scene_profile` and every `SceneProfileEditor` field are `pub`, even though the doc says every write goes through methods.
  - `CommandPaletteState` fields are `pub`.
  - The public `clamp_cursors` is really "re-derive caches + clamp cursors + re-clamp the editor".
- **Data clumps on the aggregate (L01-08..L01-13, low/medium):** stream metrics (5 series + baseline), log pane, key sequence, appearance + theme picker, status line, audio meters. `frame_time_history` is write-only, and `server_status` is never read (L01-15).
- **Strengths to keep:** a private snapshot with re-derived caches, clamped `PanelCursors`, named transitions, a safety-first delete flow, saturating frame math, and an `event_applier` that reports undecodable payloads. `series.rs` is a model extraction done right.

## 3. Prior refactor assessment

Verified with `git show --stat`:

| Commit | Effect on lane files | Verdict |
|---|---|---|
| `d10cb6f` refactor(tui): split the event loop into deciding, sending, and drawing | `model.rs` +282. Created `render.rs`; `actions.rs` and `daemon.rs` came out of `app.rs` | Real boundary for app.rs (decide/send/draw). For the model, it **moved** theme-picker transitions, palette editing, `cancel`/`clear_pending`, `nav_*` dispatch and the snapshot write paths **into** `TuiModel`. That was good for invariants (one named transition per change). But it concentrated logic in the god type: complexity moved, it did not shrink. |
| `b011b90` split oversized modules | `model.rs` +138; its commit message says `model.rs` was 2874 lines | Nothing was split out of the model. `ResourceIndex` landed in `widgets/logs.rs` but is cached inside the model. That is the origin of the model -> widget dependency. |
| `c516762` remove duplicated logic | `model.rs` +16/-? | No structural change to the model. |
| `414dbf3` give the metric histories a type that owns their window | created `series.rs` | Genuine extraction: one type, one job, tested. Keep it. |
| `e9b9b16` add named scene profiles | added the editor | Grew ~540 lines of editor logic inside `TuiModel`, which is now its largest single concern. |
| `5ba49a8`, `2e30b98`, `96a1236`, `26c7d26`, `64156bb`, `1d71ff0` | none of the five lane files | Not relevant to this lane. |

Net: the earlier rounds fixed correctness and invariants (private snapshot, clamped cursors, re-derived caches, `edit_palette` re-deriving completions). Keep all of that. None of them produced sub-state types, a `model/` directory, or an inward dependency direction. Everything proposed below is new; none of it repeats done work.

## 4. Proposed module split

### Before

```
src/tui/
  model.rs            2948 (1703 prod) — 14 pub types + TuiModel + 1245-line test mod
  event_applier.rs     136
  session.rs            34 (IPC client adapter)
  series.rs             72
  render.rs            142 (imports mouse::{HitView, Hitboxes, ListOffsets}; owns half_page)
  widgets/logs.rs      ResourceIndex/ResourceKind (cached by model)
  keymap.rs            Pending (stored by model)
  input.rs             MAX_COUNT (used by model)
  completion.rs        compute(&str, &TuiModel) (called by model)
```

### After

```
src/tui/
  model/
    mod.rs              TuiModel aggregate: sub-state fields + cross-slice coordination only
                        (apply/set/update/clear_snapshot, nav_up/down/top/bottom dispatch by view,
                        cancel, edit_palette, open_palette, mode()). `pub use` re-exports of every
                        moved type. Transitional one-line delegators. Target <= 300 prod lines.
    focus.rs            FocusPanel, PanelCursors, View
    navigation.rs       Navigation { focus, cursors }: panel_len, panel_cursor, set_panel_cursor,
                        move_*_by, move_to_top/bottom, focused_*, reclamp
    obs_mirror.rs       ObsMirror read model: snapshot + visible_scenes + resource_index caches;
                        set/clear/update with private rederive(); all snapshot accessors
    resource_index.rs   ResourceIndex + ResourceKind (from widgets/logs.rs)
    meters.rs           MeterReading, PEAK_* consts, AudioMeters
    metrics.rs          FrameCounters, StreamMetrics (RollingSeries stays in tui/series.rs)
    logs.rs             TuiLogEntry (+ warning/error ctors), LogPane
    palette.rs          CommandPaletteState
    text_field.rs       TextField
    keys.rs             KeySequence, Pending (from keymap.rs), MAX_COUNT (from input.rs)
    appearance.rs       Appearance { theme, show_icons, advanced_ui, palette_prefix }
    theme_picker.rs     ThemePicker { cursor, origin }
    status_line.rs      StatusLine { text, since_tick }
    daemon_link.rs      DaemonLink (connected flag) — named so it is not confused with tui/session.rs
    mode.rs             UiMode + TuiModel::mode()
    scene_profile/
      mod.rs            SceneProfileStage, SceneProfileEditor (private fields) + transitions, save_step()
      catalog.rs        SceneCatalog<'a> parameter object
      rows.rs           SceneProfileRow, SceneProfileRowKind, rows()
      cycle.rs          SceneProfileCycle, next_scene_profile()
      naming.rs         SceneProfileNameError, name collision check
      tests.rs          editor tests against SceneProfileEditor + SceneCatalog
  hitboxes.rs           HitView, Hitboxes, ListOffsets (from mouse.rs) + half_page (from render.rs)
  infra/
    mod.rs
    session.rs          TuiEventSession, send_command (from tui/session.rs)
  event_applier.rs      only wire -> model translator (gains log_entry(LogEvent))
  render.rs             frame composition only
  series.rs             unchanged
  test_support.rs       #[cfg(test)] shared builders
src/domain/scene_profiles.rs  + same_profile_name, count_scenes_hidden, stale_entries
src/domain/volume.rs          + DEFAULT_PERCENT, stepped_percent
tests/architecture_boundaries.rs  + tui_model_does_not_import_view_or_controller_modules
```

Verifier corrections to the reviewer's split:
1. The guard must **not** forbid `tui::completion`. The model legitimately calls the pure completion function. To break the cycle, `completion.rs` must stop importing `TuiModel`, not the other way round (see L01-06).
2. The reviewer named it `model/session.rs`. Renamed to `model/daemon_link.rs`, so it is not confused with the IPC `tui/session.rs` (moving to `tui/infra/session.rs`).
3. The guard must handle grouped imports (`use crate::{tui::{input::MAX_COUNT, ..}}`, the exact shape at `model.rs:5-17`) and relative `use super::` imports inside `src/tui/model/`. The current helpers `extract_imports`/`normalize_import`/`imports_crate_nested_module` (`tests/architecture_boundaries.rs:204-263`) normalise grouped `crate::` imports. A `super::` form would slip past. Either resolve `super::` against the file path or forbid `super::super::` in `src/tui/model/`.
4. `tui::theme` and `tui::anim` stay allowed: they are value types the model stores.

Dependency rule after the split (inward): `widgets`, `render`, `input`, `mouse`, `actions`, `app` -> `model` -> `domain`, `obs::state`, `tui::{theme, anim, series, completion}`. `model` never depends on presentation, controllers, `infra`, tokio or crossterm.

### Responsibility per file

| File | Owns | Must not |
|---|---|---|
| `model/mod.rs` | aggregate, coordination across slices | hold per-concern logic |
| `model/obs_mirror.rs` | server read model + derived caches | know about cursors or UI |
| `model/navigation.rs` | dashboard focus and cursor clamping | store snapshot data |
| `model/scene_profile/*` | editor state machine | read `TuiModel`; takes a `SceneCatalog` |
| `model/keys.rs` | half-typed key sequence | resolve key bindings (stays in `keymap.rs`) |
| `event_applier.rs` | IPC DTO -> model translation (anti-corruption layer) | business rules |
| `render.rs` | drawing order and hitbox assembly | navigation policy |
| `hitboxes.rs` | frame layout result + paging over it | drawing |
| `infra/session.rs` | IPC client subscription and one-shot commands | model mutation |

### Move table

| Item | From | To | Finding |
|---|---|---|---|
| whole file | `src/tui/model.rs` | `src/tui/model/mod.rs` (`git mv`) | L01-02 |
| `FocusPanel`, `View`, `PanelCursors` | `model.rs:21-96, 469-486` | `model/focus.rs` | L01-02 |
| `TextField` | `model.rs:164-197` | `model/text_field.rs` | L01-02 |
| `CommandPaletteState` | `model.rs:534-618` | `model/palette.rs` | L01-02, L01-25 |
| `TuiLogEntry` + `warning` | `model.rs:526-532, 620-632` | `model/logs.rs` | L01-02, L01-09 |
| `impl From<LogEvent> for TuiLogEntry` | `model.rs:634-643` | private `fn log_entry` in `event_applier.rs` | L01-19 |
| `MeterReading`, `PEAK_PROGRAM_FALLOFF`, `PEAK_HOLD_FALLOFF` | `model.rs:98-124` | `model/meters.rs` | L01-02, L01-13 |
| `FrameCounters` | `model.rs:126-162` | `model/metrics.rs` | L01-02, L01-08 |
| `SceneProfileStage/NameError/Editor/Row/RowKind/Cycle` | `model.rs:199-365` | `model/scene_profile/{mod,naming,rows,cycle}.rs` | L01-02, L01-03 |
| `same_scene_profile_name` (two copies) | `model.rs:367-376`, `server/command_executor.rs:978-989` | `domain/scene_profiles.rs::same_profile_name` | L01-04 |
| `scenes_hidden_by` body | `server/command_executor.rs:965-976` | `domain/scene_profiles.rs::count_scenes_hidden` | L01-05 |
| `ResourceIndex`, `ResourceKind` | `widgets/logs.rs:111-119, 203-262` | `model/resource_index.rs` | L01-06 |
| `Pending` (+`is_active`) | `keymap.rs:13-33` | `model/keys.rs` (re-export in keymap.rs) | L01-06, L01-10 |
| `MAX_COUNT` | `input.rs:10` | `model/keys.rs` (re-export in input.rs) | L01-06, L01-10 |
| snapshot + caches + accessors | `model.rs:380-389, 462-466, 804-938, 1070-1077, 1174-1186` | `model/obs_mirror.rs` | L01-14 |
| metrics fields + `record_metric_sample` + `stream_frame_drops` | `model.rs:419-429, 728-751, 906-918` | `model/metrics.rs` | L01-08 |
| `logs`, `log_scroll`, `push_log`, scroll fns | `model.rs:391, 452, 646, 772-802` | `model/logs.rs::LogPane` | L01-09 |
| `pending`, `pending_count`, `count`, `push_count`, `clear_pending` | `model.rs:444-449, 657-682` | `model/keys.rs::KeySequence` | L01-10 |
| `theme`, `show_icons`, `advanced_ui`, `palette_prefix`, `symbol`, `rich_ui` | `model.rs:411-418, 450-451, 648-655, 720-726` | `model/appearance.rs` | L01-11 |
| `settings_cursor`, `theme_preview_origin`, picker transitions | `model.rs:437-443, 1026-1068` | `model/theme_picker.rs` | L01-11 |
| `last_result`, `last_result_tick`, reveal | `model.rs:393-396, 753-770` | `model/status_line.rs` | L01-12 |
| `meters` map + `record_meter_level` + `meter` | `model.rs:405-410, 1103-1123` | `model/meters.rs::AudioMeters` | L01-13 |
| `connected_to_daemon` | `model.rs:397` | `model/daemon_link.rs` | L01-07 |
| `HitView`, `Hitboxes`, `ListOffsets` | `mouse.rs:20-129` | `tui/hitboxes.rs` (re-export in mouse.rs) | L01-22 |
| `half_page` | `render.rs:120-142` | `tui/hitboxes.rs` as `Hitboxes::half_page` | L01-22 |
| `TuiEventSession`, `send_command` | `tui/session.rs:1-34` | `tui/infra/session.rs` | L01-23 |
| volume default + step clamp | `model.rs:1128-1133` | `domain/volume.rs::stepped_percent` | L01-21 |

### Migration order

One commit per step. Each step must pass `cargo fmt --check && cargo clippy --all-targets --all-features -- -D warnings && cargo test --all-targets --all-features`.

1. L01-02 step 1: `git mv` to `model/mod.rs`.
2. L01-15: dead code (after owner OK).
3. L01-04: domain `same_profile_name`.
4. L01-02 step 2: leaf value types into their own files.
5. L01-06: move `ResourceIndex`/`Pending`/`MAX_COUNT`, decouple completion, add the guard.
6. L01-14: `ObsMirror`.
7. Independent, any order: L01-08, L01-09, L01-10, L01-11, L01-12, L01-13, L01-07, L01-25.
8. L01-05 refactor half.
9. L01-03: scene-profile editor.
10. L01-16, then L01-20, L01-21.
11. L01-17 refactor half (`UiMode`).
12. L01-19, L01-22, L01-23, L01-24.
13. Behavior fixes last, each in its own flagged commit with a new test: L01-05 TUI count, L01-17 precedence, L01-18 sampling, L01-13 pruning, L01-19 redraw hint, L01-08 `frame_time_history` deletion.

## 5. Findings

Ordered by severity: high, then medium, then low.

---

### L01-01: TuiModel is a god type (30 fields, ~75 methods, 11 concerns)

- **Severity:** high | **Category:** god-type | **Smell:** Large Class + Divergent Change
- **Locations:** `src/tui/model.rs:378-467` (struct), `488-524` (Default), `645-1702` (impl)
- **Evidence:** The `pub struct TuiModel` fields cover:
  - mirrored server state: `snapshot`, `cached_visible_scenes`, `cached_resource_index`, and a dead `server_status`
  - IPC link: `connected_to_daemon`
  - status line: `last_result`, `last_result_tick`
  - log pane: `logs`, `log_scroll`
  - command line: `command_palette`, `palette_prefix`
  - dashboard navigation: `focus`, `cursors`
  - meters: `meters`
  - stream telemetry: 5 `RollingSeries` + `stream_frame_baseline`
  - preferences: `theme`, `show_icons`, `advanced_ui`
  - theme picker: `view`, `settings_cursor`, `theme_preview_origin`
  - vim input: `pending`, `pending_count`
  - animation: `anim`, `scene_flash`
  - modal editor: `scene_profile`

  The impl block runs ~1058 lines. 25 methods carry the `scene_profile_` prefix. Consumers: actions, input, mouse, render, app, completion, event_applier, every widget, `tests/tui_widget_rendering.rs`, `tests/tui_session.rs`.
- **Impact:** Every TUI feature edits one type. Invariants are enforced by comments. Parallel work conflicts.
- **Recommendation:** This is the umbrella finding. Implement it through L01-02, L01-06, L01-14, L01-08..L01-13, L01-07, L01-25, L01-03, in the order of section 4.
  1. End state: `TuiModel` holds only sub-state fields: `obs: ObsMirror`, `nav: Navigation`, `meters: AudioMeters`, `metrics: StreamMetrics`, `logs: LogPane`, `palette: CommandPaletteState`, `keys: KeySequence`, `appearance: Appearance`, `theme_picker: Option<ThemePicker>`, `status: StatusLine`, `daemon: DaemonLink`, `anim: AnimClock`, `scene_flash: Option<(String, u64)>`, `scene_profile: Option<SceneProfileEditor>`.
  2. Coordination methods that stay on `TuiModel`: `apply_snapshot`, `set_snapshot`, `update_snapshot`, `clear_snapshot`, `nav_up/down/top/bottom`, `cancel`, `edit_palette`, `open_palette`, `mode()`.
  3. During the transition, keep every existing `pub` method as a one-line delegator so widgets and `tests/*.rs` keep compiling.
  4. Remove the delegators per sub-state in a separate mechanical commit, or keep them if the churn outweighs the value.
- **Technique:** Extract Class per sub-state; thin aggregate.
- **Target paths:** `src/tui/model/mod.rs`
- **Effort:** L | **Risk:** field-path ripple into `tests/tui_widget_rendering.rs` (`model.pending = Pending::Leader` at 1728, 1744, 1772, 1789, 1806, 1822; `model.logs = vec![..]` at 99; `model.logs.clear()` at 1267, 1278; `model.settings_cursor = last` at 1683; `model.connected_to_daemon = ..` at 103, 110, 458). Keep the delegators, or rewrite the field writes mechanically. No assertion may change.
- **Depends on:** L01-02
- **Verification:** after each step: `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`; `cargo test --test tui_session`; `cargo clippy --all-targets --all-features -- -D warnings`. Final check: the production part of `src/tui/model/mod.rs` is <= 300 lines.
- **Skills:** refactoring-guru, code-perfection, clean-code-guard, frontend-ui-engineering
- **Verifier:** CONFIRMED.

---

### L01-02: model.rs is a 2948-line god file (1703 prod + 1245 tests, 14 pub types)

- **Severity:** high | **Category:** god-file | **Smell:** Large Class (file level); one 1245-line test module
- **Locations:** `src/tui/model.rs:1-1703`, `1704-2948`
- **Evidence:** One file holds these production types: `FocusPanel` (21-88), `View` (91-96), `MeterReading` + `PEAK_*` (98-124), `FrameCounters` (126-162), `TextField` (164-197), `SceneProfileStage` (199-208), `SceneProfileNameError` (210-235), `SceneProfileEditor` (237-299), `SceneProfileRow`/`RowKind` (301-351), `SceneProfileCycle` (353-365), `same_scene_profile_name` (367-376), `TuiModel` (378-467), `PanelCursors` (469-486), `TuiLogEntry` (526-532, 620-643), `CommandPaletteState` (534-618). The test module at 1704 holds about 70 tests.
- **Impact:** The file is far over the ~1000-line inspection signal. It invites merge conflicts, and unrelated tests share helpers and one namespace.
- **Recommendation:**
  1. Pure move, no code change: `git mv src/tui/model.rs src/tui/model/mod.rs`; build.
  2. Move the leaf types one commit at a time. Re-export each with `pub use` from `model/mod.rs` so every `crate::tui::model::X` path keeps working:
     - (a) `FocusPanel`, `PanelCursors`, `View` -> `model/focus.rs`
     - (b) `TextField` -> `model/text_field.rs`
     - (c) `CommandPaletteState` -> `model/palette.rs`
     - (d) `TuiLogEntry` -> `model/logs.rs`
     - (e) `MeterReading` + both `PEAK_*` consts -> `model/meters.rs`
     - (f) `FrameCounters` -> `model/metrics.rs`
     - (g) `SceneProfileStage/NameError/Editor/Row/RowKind/Cycle` -> `model/scene_profile/mod.rs`
  3. Move each type's tests with it: `focus_panel_*` (1710, 1722, 1857), `palette_line_editing_*` (1826, 1847).
  4. Tests that build `TuiModel { snapshot: .., }` from private fields (1876-1898, 2032-2048) stay in `model/mod.rs` until L01-14 replaces them.
- **Technique:** Extract Module (directory module first, then one type per file).
- **Target paths:** `src/tui/model/{mod,focus,text_field,palette,logs,meters,metrics}.rs`, `src/tui/model/scene_profile/mod.rs`
- **Effort:** M | **Risk:** low. The re-exports keep paths stable.
- **Depends on:** none
- **Verification:** `cargo build`; `cargo test --lib tui::model`; `cargo test --test tui_widget_rendering`. `cargo test --lib tui::model -- --list | wc -l` must return the same count before and after.
- **Skills:** refactoring-guru, code-review-and-quality
- **Verifier:** CONFIRMED. Type line ranges were re-checked; each range includes the type's doc comment.

---

### L01-03: The scene-profile editor workflow (~540 lines, 25 `scene_profile_*` methods) lives on TuiModel

- **Severity:** high | **Category:** god-type | **Smell:** Large Class + Feature Envy
- **Locations:** `src/tui/model.rs:1160-1701` (methods), `199-376` (types), `src/tui/actions.rs:619-638` (`save_scene_profile`)
- **Evidence:**
  - Methods include: `all_scenes` (1174), `scene_profiles` (1179), `active_scene_profile` (1184), `next_scene_profile` (1201), `scene_profile_names` (1224), `open_scene_profiles` (1240), `close_scene_profiles` (1258), `scene_profile_rows` (1265-1326), `selected_scene_profile` (1330), `scene_profile_pending_delete/request_delete/confirm_delete/cancel_delete` (1340-1379), `scene_list_known` (1388), `scenes_matching` (1404), `scene_profile_stale_hidden` (1430), `scene_profile_row_count` (1452), `scene_profile_cursor` (1463), `scene_profile_cursor_to` (1475), `scene_profile_set_cursor/nav_up/nav_down` (1494-1512), `scene_profile_confirm_picker` (1514-1566), `begin_naming` (1570), `commit_name` (1582), `cancel_name` (1617), `edit_name` (1630), `toggle_hidden` (1640-1686), `back` (1689).
  - Each one re-borrows `self.scene_profile.as_ref()/as_mut()` several times, e.g. `toggle_hidden` at 1641-1685: one check borrow, one cursor borrow, one mutable borrow, then a re-clamp.
  - The only outside state they need is four snapshot facts: all scenes, scene profiles, the active profile name, and the current scene.
- **Impact:** This is the largest cohesive block in the model. Editor rules cannot be unit-tested without a full `TuiModel`.
- **Recommendation:**
  1. Create `src/tui/model/scene_profile/catalog.rs`: `pub struct SceneCatalog<'a> { pub scenes: &'a [SceneState], pub profiles: &'a [SceneProfileState], pub active: Option<&'a str>, pub current_scene: Option<&'a str> }` with `scene_list_known()`, `scenes_matching(&[String])` and `selected(picker_cursor)`.
  2. In `src/tui/model/scene_profile/mod.rs`, move each transition onto `impl SceneProfileEditor` as `fn x(&mut self, cat: &SceneCatalog)`: `cursor_to`, `nav_up/down`, `set_cursor`, `confirm_picker`, `begin_naming`, `commit_name`, `cancel_name`, `edit_name`, `toggle_hidden`, `back`, `request_delete/confirm_delete/cancel_delete`, `stale_hidden`, `row_count`, `cursor`. Add `SceneProfileEditor::open(cat) -> Self`.
  3. Move `scene_profile_rows` + `SceneProfileRow/RowKind` to `scene_profile/rows.rs` as `fn rows(&self, cat) -> Vec<SceneProfileRow>`.
  4. Move `SceneProfileCycle` + `next_scene_profile` to `scene_profile/cycle.rs` as `fn next_scene_profile(cat) -> SceneProfileCycle`.
  5. Move `SceneProfileNameError` + the collision check (1593-1603) to `scene_profile/naming.rs`, using the domain `same_profile_name` (L01-04).
  6. Keep `TuiModel::scene_profile_*` as one-line delegators. Build the catalog from the `obs` field directly (`SceneCatalog::from(&self.obs)`), not from `&self`, so the disjoint `&mut self.scene_profile` borrow compiles.
  7. The `save_step()` API and the change to `actions.rs:619-638` belong to **L01-16**.
  8. Move the editor tests (`scene_profile_model` fixture at 2324 and the tests from 2355 to the end of the module) into `scene_profile/tests.rs`, rewritten against `SceneProfileEditor` + `SceneCatalog`. Keep 2 aggregate-level tests (snapshot re-clamp, see `clamp_cursors` at 1086-1091) in `model/mod.rs`.
- **Behavior pins (must stay identical):**
  - `pending_delete` is cleared on every cursor move (1485).
  - `clamp_cursors` re-clamps the open editor on every snapshot (1089-1091).
  - `confirm_picker` returns early when the selected row vanished.
  - Stale rows are suppressed while the scene list is unknown (1434-1436).
- **Technique:** Extract Class + Introduce Parameter Object (`SceneCatalog`) + Move Method.
- **Target paths:** `src/tui/model/scene_profile/{mod,catalog,rows,cycle,naming,tests}.rs`
- **Effort:** L | **Risk:** medium. Move the existing tests first and change only their call paths.
- **Depends on:** L01-02, L01-14, L01-04
- **Verification:** `cargo test --lib tui::model`; `cargo test --lib tui::actions`; `cargo test --lib tui::mouse`; `cargo test --lib tui::input`; `cargo test --test tui_widget_rendering`.
- **Skills:** refactoring-guru, code-complete, code-perfection, frontend-ui-engineering
- **Verifier:** ADJUSTED.
  - Step 7 cross-reference corrected (it said L01-17; the save API is L01-16).
  - The `actions.rs` range was corrected to 619-638.
  - Added the L01-04 dependency, because naming.rs uses the domain function.

---

### L01-04: `same_scene_profile_name` is duplicated word for word in the TUI model and the server executor

- **Severity:** medium | **Category:** duplication | **Smell:** Duplicate Code (one domain rule in two layers)
- **Locations:** `src/tui/model.rs:367-376`; `src/server/command_executor.rs:978-989`
- **Evidence:** Both bodies are `match (normalized_name(a), normalized_name(b)) { (Ok(a), Ok(b)) => a == b, _ => false }`. `domain::scene_profiles` already imports `normalized_name` (line 23), and its module doc (1-19) says it is the single owner of this question.
- **Impact:** A change to name matching must be made twice. The TUI collision check (`model.rs:1597-1603`) and the daemon save (`command_executor.rs:638, 642, 678, 718`) can silently diverge.
- **Recommendation:**
  1. Add `pub fn same_profile_name(a: &str, b: &str) -> bool` to `src/domain/scene_profiles.rs`. It still imports nothing outside `domain`.
  2. Replace both private fns with `use crate::domain::scene_profiles::same_profile_name;`. Rename the call sites, or keep a local `use .. as same_scene_profile_name` to shrink the diff.
  3. Move the doc comment from `command_executor.rs:978-983` onto the domain fn.
  4. Add unit tests: names differing in case match; surrounding whitespace matches; two unusable names -> false.
- **Technique:** Move Function to domain.
- **Target paths:** `src/domain/scene_profiles.rs`, `src/tui/model.rs`, `src/server/command_executor.rs`
- **Effort:** S | **Risk:** none (identical bodies).
- **Depends on:** none
- **Verification:** `cargo test --lib domain::scene_profiles`; `cargo test --lib tui::model`; `cargo test --lib server::command_executor`; `cargo test --test dependency_boundaries`; `cargo test --test architecture_boundaries`.
- **Skills:** clean-code-guard, refactoring-guru
- **Verifier:** CONFIRMED.

---

### L01-05: The picker's "N hidden" count and the daemon's save count use different rules

- **Severity:** medium | **Category:** duplication / correctness | **Smell:** Duplicated knowledge with divergent algorithms
- **Locations:** `src/tui/model.rs:1404-1416` (`scenes_matching`), `1430-1448` (`scene_profile_stale_hidden`), `1288` (row uses it); `src/server/command_executor.rs:965-976` (`scenes_hidden_by`); `src/domain/scene_profiles.rs` (`SceneVisibility::resolve`, test `the_same_scene_named_twice_counts_once` at 161)
- **Evidence:**
  - The TUI counts the *entries* of `profile.hidden` that match any scene.
  - The server counts the *scenes* hidden by `SceneVisibility::resolve(.., Named(hidden))`.
  - Config validation (`config/schema.rs` around 230 and 300) checks each entry but does not reject the same scene listed twice in different case.
  - So `hidden: ["Main", "main"]` with scene `Main` shows "2 hidden" in the picker, while the daemon's `SaveSceneProfileResult.hidden` is 1.
  - `scene_profile_stale_hidden` is a third copy of the "does any scene match this name" loop.
- **Impact:** Users see two numbers for one profile. This contradicts the domain module's "Nothing else may decide whether a scene is hidden" (`scene_profiles.rs:13-14`).
- **Recommendation:**
  1. Refactor commit (no behavior change). In `src/domain/scene_profiles.rs`, add pure `&str` fns:
     - `pub fn count_scenes_hidden<'a>(scene_names: impl IntoIterator<Item = &'a str>, hidden: &[String]) -> usize`, whose body is `scenes_hidden_by` without the snapshot type and without the empty-list branch;
     - `pub fn stale_entries<'a>(hidden: impl IntoIterator<Item = &'a str>, scene_names: &[&str]) -> Vec<&'a str>`.

     Server `scenes_hidden_by` keeps its `snapshot.scenes.is_empty() -> hidden.len()` branch and calls `count_scenes_hidden`. TUI `scene_profile_stale_hidden` calls `stale_entries`.
  2. Behavior commit (separate, flagged): switch TUI `scenes_matching` to `count_scenes_hidden`, keeping its "scene list unknown -> `hidden.len()`" branch. Add a TUI test with `hidden: ["Main", "main"]` that asserts `hidden_count == 1`.
- **Technique:** Move Function + Substitute Algorithm.
- **Target paths:** `src/domain/scene_profiles.rs`, `src/tui/model.rs`, `src/server/command_executor.rs`
- **Effort:** S | **Risk:** the TUI count change is visible; ship it alone with its test.
- **Depends on:** L01-04
- **Verification:** `cargo test --lib domain::scene_profiles`; `cargo test --lib tui::model the_picker_counts_only_the_hidden_names_obs_still_has_a_scene_for`; `cargo test --test server_integration` (scene-profile save tests).
- **Skills:** clean-code-guard, doubt-driven-development, code-review
- **Verifier:** CONFIRMED. The case-duplicate path was confirmed by reading the validation loops.

---

### L01-06: The state module depends on view and controller modules (cycles model <-> widgets::logs, input, keymap, completion)

- **Severity:** medium | **Category:** boundary-violation | **Smell:** Inappropriate Intimacy / wrong dependency direction
- **Locations:** `src/tui/model.rs:5-17` (imports), `705-711` (`edit_palette` with an inline `crate::tui::completion::compute`), `1077` (resource index rebuild); `src/tui/widgets/logs.rs:111-119` (`ResourceKind`), `203-262` (`ResourceIndex`); `src/tui/completion.rs:1, 25, 55-90`; `src/tui/keymap.rs:13-33`; `src/tui/input.rs:3-10`
- **Evidence:**
  - `model.rs` imports `tui::input::MAX_COUNT` (line 11), `tui::keymap::Pending` (12) and `tui::widgets::logs::ResourceIndex` (15).
  - It calls `crate::tui::completion::compute(&input, self)` at 708 by an inline path, which slips past the `use`-only guards (a CLAUDE.md caveat).
  - Back-edges: `input.rs:5` imports `model::{..}`, `widgets/logs.rs` imports `TuiModel`, and `completion.rs:1` has `use super::model::TuiModel`.
  - `completion::complete_argument` reads only `model.profiles()`, `model.scene_profile_names()`, `model.scene_collections()` and the scene/audio lists.
  - `keymap.rs` imports only `tui::input::TuiAction`. Moving `Pending` out of it creates no new cycle.
- **Impact:** State cannot be compiled or tested without widgets and key handling, and module ownership is unclear.
- **Recommendation:**
  1. Move `ResourceIndex` (+`from_snapshot`, `entries`) and `ResourceKind` from `widgets/logs.rs` to `src/tui/model/resource_index.rs`. Keep them `pub(crate)`. `widgets/logs.rs` keeps `resource_style`/`exact_resource_kind` and imports the types from the model. Move tests that only build a `ResourceIndex`.
  2. Move `pub enum Pending` + `is_active` to `src/tui/model/keys.rs`. Put `pub use crate::tui::model::keys::Pending;` in `keymap.rs`.
  3. Move `pub const MAX_COUNT` from `input.rs:10` to `model/keys.rs`. Put `pub use crate::tui::model::keys::MAX_COUNT;` in `input.rs`.
  4. Decouple completion. Define `pub struct CompletionPool<'a> { scenes: &'a [SceneState], audio_inputs: &'a [AudioState], profiles: &'a [String], scene_profiles: Vec<String>, scene_collections: &'a [String] }` in `completion.rs`, which then imports only `obs::state` and `domain::parser`. Change it to `compute(input: &str, pool: &CompletionPool)`. `TuiModel::edit_palette` builds the pool and calls `compute` through a `use` import. `completion.rs` must no longer import `tui::model`.
  5. Add the guard `tui_model_does_not_import_view_or_controller_modules` to `tests/architecture_boundaries.rs`. Files under `src/tui/model/` must not import `tui::widgets`, `tui::input`, `tui::keymap`, `tui::mouse`, `tui::render`, `tui::actions`, `tui::app`, `tui::daemon`, `tui::session`, `tui::infra`, `ipc::unix_client`, `tokio` or `crossterm`. `tui::completion`, `tui::theme`, `tui::anim` and `tui::series` stay allowed. Reuse `extract_imports`/`normalize_import`/`imports_crate_nested_module` (204-263). Add a self-test, like `thin_client_guard_catches_grouped_obs_client_imports` (22-41), that feeds the grouped form `use crate::{tui::{input::MAX_COUNT}}`. Treat `super::` imports in `src/tui/model/**` as violations, or resolve them.
- **Technique:** Move Class; Change Function Declaration; add an architecture guard.
- **Target paths:** `src/tui/model/resource_index.rs`, `src/tui/model/keys.rs`, `src/tui/completion.rs`, `tests/architecture_boundaries.rs`
- **Effort:** M | **Risk:** low. Completion tests (`completion.rs:140-160`) change only in setup.
- **Depends on:** L01-02
- **Verification:** `cargo test --test architecture_boundaries`; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`. `grep -rnE 'tui::(widgets|input|keymap|mouse|render|actions|app|daemon|session)' src/tui/model` must return nothing, and `grep -n 'model' src/tui/completion.rs` must return nothing.
- **Skills:** rust-systems-contracts, clean-code-guard, frontend-ui-engineering
- **Verifier:** ADJUSTED.
  - Severity lowered from high to medium: intra-crate module cycles compile and cause no runtime defect; this is a design boundary.
  - The fix direction for completion was made explicit (completion stops depending on the model; `tui::completion` is not forbidden).
  - Guard rules for grouped imports and `super::` were added.
  - The `widgets/logs.rs` line ranges were corrected.

---

### L01-07: The daemon-connection state is a `pub bool` written from six places in three files

- **Severity:** medium | **Category:** code-smell | **Smell:** Shotgun Surgery + Primitive Obsession + Duplicate Code
- **Locations:** `src/tui/model.rs:397`; `src/tui/app.rs:250, 271-279, 336-344`; `src/tui/actions.rs:138`; `src/tui/event_applier.rs:25`
- **Evidence:**
  - `pub connected_to_daemon: bool` is set `true` at app.rs:250, actions.rs:138 and event_applier.rs:25, and set `false` at app.rs:271, 336 and 343.
  - `report_connect_failure` (app.rs:270-280) hand-builds `TuiLogEntry { level: Error, target: None, timestamp: now }`. `TuiLogEntry::warning` (model.rs:624-631) is the only constructor, and it uses `target: Some("obsctl_rs::tui")`.
  - `clear_snapshot` (849-852) has no production caller; its only caller is `tests/tui_widget_rendering.rs:572`.
- **Impact:** Connection semantics are scattered. Adding a "reconnecting" state, or clearing state on loss, means editing 6 sites.
- **Recommendation:**
  1. Add `src/tui/model/daemon_link.rs` with `pub struct DaemonLink { connected: bool }`.
  2. Add the `TuiModel` methods `mark_daemon_connected(&mut self)`, `mark_daemon_lost(&mut self, reason: Option<String>)` and `daemon_connected(&self) -> bool`. With `Some(reason)`, `mark_daemon_lost` calls `set_last_result(reason)`. Logging stays with the caller, because the two loss sites differ: app.rs:336 sets status only, app.rs:271 sets status and logs.
  3. Replace the six writes, and replace every read (`render.rs:37`, widgets, tests) with `daemon_connected()`.
  4. Add `TuiLogEntry::error(message)` with **`target: None`**, to stay byte-identical with app.rs:274-279, and use it in `report_connect_failure`.
  5. Do not call `clear_snapshot` on loss in this change. That is a behavior change; record it as an owner decision.
  6. For tests that assign the field (`tests/tui_widget_rendering.rs:103, 110, 458`), use the new methods.
- **Technique:** Encapsulate Field + Extract Class with named transitions.
- **Target paths:** `src/tui/model/daemon_link.rs`, `src/tui/model/logs.rs`, `src/tui/app.rs`, `src/tui/actions.rs`, `src/tui/event_applier.rs`
- **Effort:** S | **Risk:** low.
- **Depends on:** L01-02
- **Verification:** `cargo test --test tui_session`; `cargo test --lib tui::event_applier`; `cargo test --test tui_widget_rendering`; `grep -rn 'connected_to_daemon' src tests` must return nothing.
- **Skills:** code-complete, clean-code-guard, refactoring-guru
- **Verifier:** ADJUSTED.
  - The reviewer's "17 reads" was not verified; it now says "every read".
  - The claim "stale snapshot keeps driving `streaming()`" was softened. After loss, `render.rs:35` still calls `layout::compute(f, model.streaming())` before the disconnected branch, but the dashboard is not drawn. Only the layout input is stale.
  - `mark_daemon_lost` no longer bundles logging, because the two loss paths differ.

---

### L01-08: Stream telemetry is a data clump on TuiModel; `frame_time_history` is write-only

- **Severity:** medium | **Category:** code-smell | **Smell:** Data Clumps + Dead Code
- **Locations:** `src/tui/model.rs:126-162`, `419-429`, `728-751`, `906-918`
- **Evidence:**
  - `cpu_history`, `memory_history`, `bitrate_history`, `fps_history`, `frame_time_history` and `stream_frame_baseline` change together in `record_metric_sample` (728-751) and are read by `stream_frame_drops` (913-918).
  - `frame_time_history` is pushed at 734-735. Its only reader is the test assertion at 2121; a grep of src/ and tests/ finds no widget that uses it.
- **Impact:** Metrics logic is tangled into the aggregate, and dead state is sampled on every snapshot.
- **Recommendation:**
  1. In `src/tui/model/metrics.rs`, define `pub struct StreamMetrics { pub cpu: RollingSeries, pub memory: RollingSeries, pub bitrate: RollingSeries, pub fps: RollingSeries, frame_time: RollingSeries, baseline: Option<FrameCounters> }`. `RollingSeries` stays in `src/tui/series.rs`.
  2. Move the body of `record_metric_sample` to `StreamMetrics::record(&mut self, stats: Option<ObsStats>, bitrate: Option<f64>, streaming: bool)`. `TuiModel::record_metric_sample` delegates with values read from the snapshot.
  3. Add `StreamMetrics::frame_drops(&self, stats: &ObsStats, streaming: bool) -> Option<FrameCounters>`.
  4. Widgets (`widgets/live_bar.rs`, `widgets/stats.rs`) read `model.metrics.cpu` etc., or delegating getters.
  5. Separate commit, after owner approval: delete `frame_time_history` and the 2121 assertion, labelled as dead-code removal.
  6. Move the tests `stream_frame_baseline_*` (2051, 2075), `stream_frame_drops_*` (2095), `not_streaming_never_*` (2108), `frame_and_fps_history_*` (2116) and `metric_history_is_bounded` (2127).
- **Technique:** Extract Class; Remove Dead Code.
- **Target paths:** `src/tui/model/metrics.rs`
- **Effort:** S | **Risk:** low.
- **Depends on:** L01-02
- **Verification:** `cargo test --lib tui::model`; `cargo test --lib tui::widgets`; `cargo test --test tui_widget_rendering`.
- **Skills:** refactoring-guru, code-perfection
- **Verifier:** CONFIRMED.

---

### L01-11: Appearance preferences and theme-picker state are loose fields; the constructor takes a bool pair

- **Severity:** medium | **Category:** code-smell | **Smell:** Data Clumps + Flag Argument + Switch Statements on `View`
- **Locations:** `src/tui/model.rs:411-418, 437-443, 450-451` (fields), `648-655` (`with_appearance`), `720-726` (`symbol`/`rich_ui`), `998-1068` (`nav_*` + picker transitions); `src/tui/app.rs:233-235`
- **Evidence:**
  - `with_appearance(theme: Theme, show_icons: bool, advanced_ui: bool)` takes two adjacent bools; there are 16 call sites across src/ and tests/.
  - `palette_prefix` is assigned after construction at app.rs:235, which is a second construction path.
  - The invariant "`theme_preview_origin` is Some exactly while the picker is open" lives only in a comment (1026-1033).
  - Each of `nav_up/down/top/bottom` repeats `match self.view`.
  - `settings_cursor` is written directly at `mouse.rs:670, 681` (tests) and `tests/tui_widget_rendering.rs:1683`, and read at `mouse.rs:310` and `widgets/settings.rs:87`.
- **Impact:** The bools are easy to swap, and the picker invariant is not enforced by the type system.
- **Recommendation:**
  1. Create `src/tui/model/appearance.rs` with `#[derive(Clone, Copy, Debug)] pub struct Appearance { pub theme: Theme, pub show_icons: bool, pub advanced_ui: bool, pub palette_prefix: char }` and `rich_ui()`, `symbol()`.
  2. Add `TuiModel::new(appearance: Appearance)`. `start_session` builds it from `TuiOptions`, which removes the write at app.rs:235. Keep `with_appearance` as a deprecated delegator until its 16 callers migrate, then delete it.
  3. Keep the `model.symbol()`/`model.rich_ui()` delegators. For the ~90 `model.theme` reads, either keep a `theme` field on `TuiModel` or migrate them in one mechanical commit.
  4. Create `src/tui/model/theme_picker.rs` with `pub struct ThemePicker { cursor: usize, origin: Theme }`, stored as `theme_picker: Option<ThemePicker>`, which is `Some` exactly while `view == View::Settings`. Keep `View` as a data-free enum, which avoids changing its `PartialEq` users at `render.rs:22`, `render.rs:134-139` and `input.rs:164, 713, 741, 763, 800`. Methods: `open(current: Theme) -> Self`, `preview(&mut self, index, theme: &mut Theme)`, `cancel(self, theme: &mut Theme)`, `apply(self) -> Theme`.
  5. Add a `settings_cursor()` getter, and use it at the read sites and in tests.
  6. `nav_*` keep their single `match self.view` but call `ThemePicker` methods.
  7. Move the tests `opening_the_theme_picker_*` (2163), `cancelling_the_theme_picker_*` (2178), `applying_the_theme_picker_*` (2193) and `vertical_motions_follow_the_screen_that_is_up` (2210).
- **Technique:** Introduce Parameter Object; Extract Class.
- **Target paths:** `src/tui/model/appearance.rs`, `src/tui/model/theme_picker.rs`, `src/tui/app.rs`
- **Effort:** M | **Risk:** low with an `Option<ThemePicker>`. A data-carrying `View` would touch 7+ sites, so it is not recommended.
- **Depends on:** L01-02
- **Verification:** `cargo test --lib tui::model`; `cargo test --lib tui::mouse`; `cargo test --lib tui::app`; `cargo test --lib tui::widgets`; `cargo test --test tui_widget_rendering`.
- **Skills:** clean-code-guard, refactoring-guru, code-complete
- **Verifier:** ADJUSTED.
  - Chose `Option<ThemePicker>` over a data-carrying `View`, to avoid churn.
  - Corrected the `View` usage sites.
  - Keep `with_appearance` as a transitional delegator.

---

### L01-14: Mirrored server state, derived caches and ~20 trivial accessors are mixed with UI state; `clamp_cursors` is a misnamed public re-derive

- **Severity:** medium | **Category:** ddd-misplacement | **Smell:** Middle Man + misleading name + Large Class
- **Locations:** `src/tui/model.rs:380-389, 462-466` (fields), `804-938` (accessors and write paths), `1070-1092` (`clamp_cursors`), `1174-1186`
- **Evidence:**
  - `pub fn clamp_cursors` (1071) rebuilds both caches, clamps the panel cursors and re-clamps the editor: three jobs under a cursor name.
  - It has no production caller outside model.rs.
  - Tests call it redundantly right after `set_snapshot`: `completion.rs:147`, `widgets/logs.rs:471`, `mouse.rs:465, 518`, `tests/tui_widget_rendering.rs:104, 1885`. They also call it after `update_snapshot` (`tests/tui_widget_rendering.rs:1103`), and both of those methods already call it.
  - Model tests bypass the write path by building `TuiModel { snapshot: Some(..), .. }` from struct literals (1876-1898). `model_with_stats` (2032-2043) never re-derives, and `set_stats` (2045-2048) writes `model.snapshot.as_mut()` directly.
- **Impact:** The server-owned read model and client view state share one type, and the cache invariant depends on callers knowing to call a cursor function.
- **Recommendation:**
  1. Create `src/tui/model/obs_mirror.rs` with `pub struct ObsMirror { snapshot: Option<ObsSnapshot>, visible_scenes: Vec<SceneState>, resource_index: ResourceIndex }`. Give it `set`, `clear` and `update(edit)`, each calling a private `rederive()`, plus every read accessor: `snapshot`, `scenes`, `audio_inputs`, `profiles`, `current_profile`, `scene_collections`, `current_scene_collection`, `stats`, `streaming`, `recording`, `stream_bitrate_kbps`, `stream_duration_ms`, `record_duration_ms`, `current_scene`, `obs_connected`, `all_scenes`, `scene_profiles`, `active_scene_profile`, `resource_index`.
  2. `TuiModel::set/clear/update_snapshot` call `self.obs.x(..)` and then a private `fn reclamp_cursors(&mut self)`, which clamps the panel cursors and re-clamps the editor.
  3. Delete the public `clamp_cursors`. Remove the 7 redundant test calls; they follow `set_snapshot` or `update_snapshot`, so this is test-only cleanup with no assertion changes.
  4. Replace the struct-literal test constructors (1876-1898, 2032-2043) with `TuiModel::default()` + `set_snapshot`. Replace `set_stats` with `update_snapshot(|s| s.stats = Some(stats))` + `record_metric_sample()`.
  5. Keep the `TuiModel` delegators for the accessors widgets use, or expose `model.obs()` and migrate widgets in a separate mechanical commit.
- **Technique:** Extract Class (read model) + Rename/Hide Method.
- **Target paths:** `src/tui/model/obs_mirror.rs`, `src/tui/model/mod.rs`
- **Effort:** M | **Risk:** low once every call site has been audited (they are listed above).
- **Depends on:** L01-02, L01-06
- **Verification:** `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`; `cargo test --test tui_session`. `grep -rn 'clamp_cursors' src tests` must return nothing.
- **Skills:** refactoring-guru, clean-code-guard, frontend-ui-engineering
- **Verifier:** ADJUSTED.
  - Call sites follow `set_snapshot` **or `update_snapshot`**; the reviewer said only `set_snapshot`.
  - Added the `model_with_stats`/`set_stats` bypasses and their replacement.

---

### L01-16: Scene-profile editor encapsulation exists only in comments; actions read editor internals to build the save request

- **Severity:** medium | **Category:** code-smell | **Smell:** Inappropriate Intimacy + Feature Envy
- **Locations:** `src/tui/model.rs:454-461` (doc on `pub scene_profile`), `244-271` (all fields `pub`); `src/tui/actions.rs:619-638`; `src/tui/input.rs:154-156, 212, 1007`; `src/tui/widgets/scene_profile.rs:191`
- **Evidence:**
  - The doc says "Every field of it is written through the `scene_profile_*` methods", yet the field and every `SceneProfileEditor` field are `pub`.
  - `input.rs:1007` (test) writes `pending_delete` directly.
  - `actions.rs:622-638` reads `editor.name.value`, `editor.hidden` and `editor.editing`, decides "blank name -> begin naming", and builds `DaemonWork::SceneProfileSave`. That is editor logic living in the dispatcher.
- **Impact:** Invariants can be bypassed from any module, and save rules live outside the editor.
- **Recommendation:**
  1. Make the `SceneProfileEditor` fields private. Add read getters `stage()`, `pending_delete()`, `name()`, `hides()` (exists), `picker_cursor()`, `scene_cursor()` for `widgets/scene_profile.rs` and `input.rs:212`.
  2. Replace `pub scene_profile` with a private field + `pub fn scene_profile(&self) -> Option<&SceneProfileEditor>`. Update `input.rs:154` and `render.rs:105`.
  3. Add `pub enum SaveStep { NeedsName, Ready { name: String, hidden: Vec<String>, editing: Option<String> } }` and `SceneProfileEditor::save_step(&self) -> SaveStep` (blank = `name.value.trim().is_empty()`). `actions.rs::save_scene_profile` maps `NeedsName` -> `scene_profile_begin_naming()`, and `Ready` -> `DaemonWork::SceneProfileSave` + `close_scene_profiles()`.
  4. Rewrite the input.rs:1007 test to arm the delete through `scene_profile_request_delete()` on a model whose cursor sits on a profile row, or add `#[cfg(test)] pub(crate) fn arm_delete_for_test`.
- **Technique:** Encapsulate Field + Move Method.
- **Target paths:** `src/tui/model/scene_profile/mod.rs`, `src/tui/actions.rs`, `src/tui/input.rs`, `src/tui/render.rs`, `src/tui/widgets/scene_profile.rs`
- **Effort:** S | **Risk:** low; compile errors point at every site.
- **Depends on:** L01-03
- **Verification:** `cargo test --lib tui::actions`; `cargo test --lib tui::input`; `cargo test --lib tui::mouse`; `cargo test --test tui_widget_rendering`.
- **Skills:** clean-code-guard, code-perfection
- **Verifier:** CONFIRMED (the actions range is 619-638).

---

### L01-17: UI mode is implicit across five fields with different precedence orders; the disconnected screen hides an open palette

- **Severity:** medium | **Category:** ux-tui | **Smell:** Switch Statements (repeated precedence chains) + Primitive Obsession
- **Locations:** `src/tui/input.rs:145-167`; `src/tui/render.rs:20-56, 70-72, 103-118`; `src/tui/mouse.rs:191-206`
- **Evidence:**
  - The mode is spread over `view`, `scene_profile.is_some()`, `command_palette.active`, `pending.is_active()` and `connected_to_daemon`.
  - Keyboard precedence (`input.rs:145-167`): palette > editor > pending > settings > main. It never checks the connection.
  - Render precedence: settings (22) > disconnected (37-51) > dashboard. The editor is overlaid last.
  - `widgets::command_palette::render` (70) and `widgets::which_key::render` (72) are drawn only on the dashboard path.
  - `main_key` maps `:` and `/` to `OpenPalette` (`input.rs:368, 372`), and `actions.rs:252-255` opens it without a connection check.
  - Result: on the disconnected screen, `:` opens a palette that is never drawn, and keystrokes go into an invisible line. The leader which-key popup has the same problem.
- **Impact:** The "who owns input" and "what is drawn" rules live in three places and already disagree.
- **Recommendation:**
  1. Refactor commit (no behavior change): add `pub enum UiMode { Palette, SceneProfile, KeySequence, Settings, Disconnected, Dashboard }` and `TuiModel::mode(&self) -> UiMode` in `src/tui/model/mode.rs`, encoding today's keyboard order. `Disconnected` is reported only after `Settings`, matching `main_key`'s reach. Use it in `input::handle_key`. Render and mouse keep their order; add a doc comment that cross-references `mode()`.
  2. Behavior commit (separate, needs an owner decision): either block `:`, `/` and the leader in `main_key` while `!daemon_connected()`, or draw the palette and which-key on the disconnected screen. Add a `TestBackend` test: disconnected model + `:` -> assert the chosen behavior.
- **Technique:** Replace Conditional chains with a single derived query.
- **Target paths:** `src/tui/model/mode.rs`, `src/tui/input.rs`, `src/tui/render.rs`, `src/tui/mouse.rs`
- **Effort:** M | **Risk:** the precedence fix changes visible behavior and must not ride along with the refactor.
- **Depends on:** L01-11, L01-16, L01-07
- **Verification:** `cargo test --lib tui::input`; `cargo test --lib tui::mouse`; `cargo test --test tui_widget_rendering`; the new disconnected-palette test.
- **Skills:** frontend-ui-engineering, code-review, rust-linux-apps
- **Verifier:** ADJUSTED.
  - Render line numbers corrected: palette at 70 and which-key at 72, not 73/75.
  - The action-dispatch evidence was added.
  - Added the L01-07 dependency (`daemon_connected()`).

---

### L01-18: Metric histories are sampled on every state broadcast, not on each stats poll

- **Severity:** medium | **Category:** ux-tui | **Smell:** temporal coupling to the wrong event
- **Locations:** `src/tui/model.rs:828-845` (`apply_snapshot` -> `record_metric_sample` at 844), `728-751`; `src/tui/series.rs:15-18`; `src/server/state_store.rs:130-133` (`commit` broadcasts), `262-265`, `287-290` (`update_stats` also broadcasts)
- **Evidence:**
  - `apply_snapshot` takes a sample on every `Topic::State` message.
  - `StateStore::commit` broadcasts the full snapshot on every committed write (scene switch, mute, volume, profile edits), not only on `update_stats`.
  - The `RollingSeries::CAPACITY` doc assumes "the two-second stats poll interval ... a little over a minute of history".
  - So 32 volume events push 32 duplicate cpu/memory/fps/bitrate samples.
- **Impact:** Sparklines misrepresent time, and history length varies with unrelated activity.
- **Recommendation:** This is a behavior change; do it in its own commit after L01-08.
  1. In `TuiModel::apply_snapshot`, before `set_snapshot`, compute `let stats_changed = self.obs.stats() != snapshot.stats.as_ref() || self.obs.stream_bitrate_kbps() != snapshot.stream_bitrate_kbps;`.
  2. Call `record_metric_sample()` only when `stats_changed`, **but** always run the baseline latch/clear for the `streaming` transition. Split `StreamMetrics::record` into `sample(..)` and `track_stream(streaming, stats)`.
  3. `ObsStats` already derives `PartialEq` (`src/obs/state.rs:87`); no wire change.
  4. Test: two snapshots with identical stats but a different `current_scene` -> `cpu.samples().len() == 1`. A stream stop with unchanged stats still clears the baseline.
- **Technique:** Split Phase.
- **Target paths:** `src/tui/model/mod.rs`, `src/tui/model/metrics.rs`
- **Effort:** S | **Risk:** identical consecutive polls (idle OBS) would no longer add samples. If that matters, key off a stats sequence number instead. That changes `ObsSnapshot`, a wire contract, and must follow the public-contract rule (README IPC table, integration tests).
- **Depends on:** L01-08
- **Verification:** `cargo test --lib tui::model`; `cargo test --test tui_widget_rendering` (stats/live_bar tests).
- **Skills:** doubt-driven-development, performance-optimization, code-review
- **Verifier:** ADJUSTED.
  - `ObsStats` is already `PartialEq`, so no derive is needed.
  - Series doc lines corrected to 15-18.
  - Added the requirement to keep the baseline transition separate from sampling. The reviewer's version would have skipped the baseline clear when only `streaming` changed.

---

### L01-09: Log pane state is spread as raw fields on the aggregate

- **Severity:** low | **Category:** code-smell | **Smell:** Data Clumps + Feature Envy
- **Locations:** `src/tui/model.rs:391, 452, 646, 693-696, 772-802`
- **Evidence:**
  - `pub logs: Vec<TuiLogEntry>`, `pub log_scroll: usize` and `MAX_LOG_ENTRIES = 200` belong together.
  - `push_log`, `scroll_logs_up/down` and `log_view_start` touch only these two fields, and `cancel` resets `log_scroll`.
  - Direct uses: `tests/tui_widget_rendering.rs:99` (`= vec![..]`), `1267, 1278` (`.clear()`), `widgets/logs.rs:38`, `event_applier.rs:101, 118, 133` (tests).
- **Impact:** The bounded-buffer and sticky-scroll invariant can only be enforced if the fields are private.
- **Recommendation:**
  1. Create `src/tui/model/logs.rs` with `pub struct LogPane { entries: Vec<TuiLogEntry>, scroll: usize }` and `push`, `scroll_up(lines, visible)`, `scroll_down(lines)`, `view_start(visible)`, `follow_tail()`, `entries()`, `clear()`, `pub const MAX_ENTRIES: usize = 200`.
  2. `TuiModel` keeps the `push_log`/`scroll_logs_*`/`log_view_start` delegators and `pub const MAX_LOG_ENTRIES` (= `LogPane::MAX_ENTRIES`). `cancel` calls `self.logs.follow_tail()`.
  3. Reads become `model.logs.entries()`. Test writes become `push_log` loops or `.clear()`.
  4. Optional note: a `VecDeque` would avoid the O(n) `drain(0..1)`; it is negligible at 200 entries.
  5. Move the test `log_scrollback_is_bounded_and_returns_to_following` (1790).
- **Technique:** Extract Class.
- **Target paths:** `src/tui/model/logs.rs`
- **Effort:** S | **Risk:** low.
- **Depends on:** L01-02
- **Verification:** `cargo test --lib tui::model`; `cargo test --lib tui::widgets::logs`; `cargo test --lib tui::event_applier`; `cargo test --test tui_widget_rendering`; `cargo test --test tui_session`.
- **Skills:** refactoring-guru, code-complete
- **Verifier:** CONFIRMED.

---

### L01-10: Vim key-sequence state lives on the model while its types live in keymap/input

- **Severity:** low | **Category:** ddd-misplacement | **Smell:** Data Clumps + Inappropriate Intimacy
- **Locations:** `src/tui/model.rs:444-449, 657-682`; `src/tui/actions.rs:237-240`; `tests/tui_widget_rendering.rs:1728-1822`
- **Evidence:**
  - `pub pending: Pending` and `pub pending_count: Option<u32>`; `count` (659-661), `push_count` (664-671, uses `MAX_COUNT`), `clear_pending` (679-682).
  - `actions.rs:238` writes `model.pending = pending` directly.
  - Tests assign `model.pending` 6 times.
- **Impact:** Two fields that must change together can be written independently. This is the source of the model -> keymap/input edge.
- **Recommendation:**
  1. In `src/tui/model/keys.rs`, define `pub struct KeySequence { pub pending: Pending, count: Option<u32> }` with `count() -> usize`, `typed_count() -> Option<u32>`, `push_digit(u32)`, `clear()`, `is_active()`.
  2. `Pending` and `MAX_COUNT` are already here after L01-06.
  3. `TuiModel` keeps the `count()`/`push_count()`/`clear_pending()` delegators. `actions.rs:238` becomes `model.keys.pending = pending`, or `model.set_pending(pending)`.
  4. Find readers of `pending_count` with `grep -rn pending_count src tests` and switch them to `typed_count()`.
  5. Move the test `count_prefix_accumulates_digits_and_saturates` (1736).
- **Technique:** Extract Class; Move Class.
- **Target paths:** `src/tui/model/keys.rs`
- **Effort:** S | **Risk:** low.
- **Depends on:** L01-06
- **Verification:** `cargo test --lib tui::model`; `cargo test --lib tui::keymap`; `cargo test --lib tui::input`; `cargo test --test tui_widget_rendering`.
- **Skills:** refactoring-guru
- **Verifier:** CONFIRMED.

---

### L01-12: The status line is a two-field clump with a typewriter rule on the aggregate

- **Severity:** low | **Category:** code-smell | **Smell:** Data Clumps
- **Locations:** `src/tui/model.rs:393-396, 753-770`; `src/tui/widgets/command_palette.rs:44`; `src/tui/widgets/connection.rs:17`
- **Evidence:** `pub last_result` and `pub last_result_tick` are written together by `set_last_result`. Two widgets read `last_result` directly. A direct `model.last_result = ..` write would skip the tick.
- **Impact:** A direct write silently breaks the reveal animation.
- **Recommendation:**
  1. In `src/tui/model/status_line.rs`, define `pub struct StatusLine { text: Option<String>, since_tick: u64 }` with `set(text, now_tick)`, `text() -> Option<&str>`, `revealed(now_tick, chars_per_tick) -> Option<&str>`.
  2. `TuiModel::set_last_result`/`revealed_last_result` delegate with `self.anim.frame`. Add `last_result() -> Option<&str>`.
  3. Replace the 2 widget reads.
  4. Move the tests `revealed_last_result_*` (2299, 2305).
- **Technique:** Extract Class.
- **Target paths:** `src/tui/model/status_line.rs`
- **Effort:** S | **Risk:** low.
- **Depends on:** L01-02
- **Verification:** `cargo test --lib tui::model`; `cargo test --lib tui::widgets`; `cargo test --test tui_widget_rendering`.
- **Skills:** refactoring-guru
- **Verifier:** CONFIRMED.

---

### L01-13: Audio meter telemetry is stored on the aggregate; the map is never pruned

- **Severity:** low | **Category:** code-smell | **Smell:** Feature Envy + unbounded cache keyed by external names
- **Locations:** `src/tui/model.rs:98-124, 405-410, 1103-1123`; `src/tui/event_applier.rs:42-45`
- **Evidence:**
  - `meters: HashMap<String, MeterReading>` is filled by `record_meter_level` (clamp, NaN guard, decay) and read by `meter`.
  - Entries are inserted per input name from `InputVolumeMeters`.
  - Nothing removes them: no `retain`, no reset in `clamp_cursors`/`clear_snapshot`.
- **Impact:** A small leak per renamed or removed input over a long session, and the decay rule is mixed into the aggregate.
- **Recommendation:**
  1. Move `MeterReading`, both consts and `pub struct AudioMeters(HashMap<String, MeterReading>)` with `record(name, level)` and `get(name)` into `src/tui/model/meters.rs`. `TuiModel` delegates.
  2. Optional behavior change in a separate commit: during the re-derive, `meters.retain(|k, _| snapshot.audio_inputs.iter().any(|a| &a.name == k))`, with a test.
- **Technique:** Extract Class.
- **Target paths:** `src/tui/model/meters.rs`
- **Effort:** S | **Risk:** pruning would reset an input that is re-added; keep that change separate.
- **Depends on:** L01-02
- **Verification:** `cargo test --lib tui::model`; `cargo test --lib tui::widgets::audio`; `cargo test --test tui_widget_rendering`.
- **Skills:** refactoring-guru, rust-systems-contracts
- **Verifier:** CONFIRMED.

---

### L01-15: Dead and test-only code in the model

- **Severity:** low | **Category:** dead-code | **Smell:** Dead Code
- **Locations:** `src/tui/model.rs:8, 390, 492` (`server_status`); `425, 508, 734-735` (`frame_time_history`); `961-967` (`move_up`/`move_down`); `849-852` (`clear_snapshot`)
- **Evidence:**
  - `pub server_status: Option<ServerStatus>` is initialised to `None` and never read or written anywhere else in src/ or tests/ (grep; the other `server_status` hits are the unrelated `cmd_server_status`).
  - `move_up()`/`move_down()` are called only by model tests (2012-2016, 2154-2158).
  - `clear_snapshot` is called only by `tests/tui_widget_rendering.rs:572`.
- **Impact:** Noise in the public surface; `server_status` suggests a feature that does not exist.
- **Recommendation:** Ask the owner first, per dead-code hygiene.
  1. Delete the `server_status` field, its Default line (492), and `ServerStatus` from the import on line 8.
  2. Delete `move_up`/`move_down`; change the two tests to `move_up_by(1)`/`move_down_by(1)`.
  3. Keep `clear_snapshot`: it is the documented third write path and a candidate for the L01-07 follow-up.
  4. Handle `frame_time_history` under L01-08.
- **Technique:** Remove Dead Code.
- **Target paths:** `src/tui/model.rs` (or `model/mod.rs` after L01-02)
- **Effort:** S | **Risk:** none.
- **Depends on:** none
- **Verification:** `cargo build`; `cargo clippy --all-targets --all-features -- -D warnings`; `cargo test --lib tui::model`.
- **Skills:** clean-code-guard, code-review-and-quality
- **Verifier:** CONFIRMED.

---

### L01-19: Wire-to-model translation is split between event_applier and model (`From<LogEvent>` lives in the model)

- **Severity:** low | **Category:** boundary-violation | **Smell:** Inappropriate Intimacy (the state type knows an IPC DTO)
- **Locations:** `src/tui/model.rs:7, 634-643`; `src/tui/event_applier.rs:35-40, 52-56`
- **Evidence:**
  - `model.rs` imports `ipc::protocol::{LogEvent, LogLevel}`.
  - `impl From<LogEvent> for TuiLogEntry` is used only by `event_applier.rs:37` (`event.into()`).
  - Separately, `event_applier.rs:52-56` returns `true` (redraw) for OBS event variants it ignores on purpose.
- **Impact:** The model is coupled to IPC DTOs beyond the shared `LogLevel` enum, and ignored events cause redraws.
- **Recommendation:**
  1. Move the conversion into a private `fn log_entry(event: LogEvent) -> TuiLogEntry` in `event_applier.rs`. Drop `LogEvent` from the model imports and keep `LogLevel`.
  2. Optional, separate behavior commit: return `false` from the `Ok(_)` arm, because state changes arrive on `Topic::State` anyway. Add a test that an ignored event requests no redraw.
  3. Extend the L01-06 guard: `src/tui/model/**` may import only `LogLevel` from `ipc::protocol`.
- **Technique:** Move Function into the anti-corruption layer.
- **Target paths:** `src/tui/event_applier.rs`, `src/tui/model/logs.rs`, `tests/architecture_boundaries.rs`
- **Effort:** S | **Risk:** the redraw change is a minor behavior change; keep it separate.
- **Depends on:** L01-02
- **Verification:** `cargo test --lib tui::event_applier`; `cargo test --test tui_session`; `cargo test --test architecture_boundaries`.
- **Skills:** rust-systems-contracts, clean-code-guard
- **Verifier:** CONFIRMED.

---

### L01-20: Scene-profile transitions have latent misuse paths and a conflated error

- **Severity:** low | **Category:** error-handling | **Smell:** guards by convention; one error variant for two failure classes
- **Locations:** `src/tui/model.rs:1689-1701` (`scene_profile_back`), `1475-1490` (`cursor_to`), `1582-1591` (`commit_name`); `src/tui/actions.rs:572-582`
- **Evidence:**
  - `scene_profile_back` changes stage only on `Scenes`, but then always calls `scene_profile_cursor_to(picker_cursor)`. On `Naming`, `cursor_to` writes the picker row into `scene_cursor` (1487-1488).
  - `commit_name` returns `SceneProfileNameError::Unusable` for "editor closed" and "not on naming stage" (1583-1588) as well as for a bad name. The action shows `t!(error.message_key())` (actions.rs:579).
  - Callers send `Back` only on `Scenes` today, so the path is latent.
- **Impact:** A future binding change could corrupt the scene cursor or show "name blank" for a state error.
- **Recommendation:** In the extracted `SceneProfileEditor` (L01-03):
  1. `back()` returns early unless `stage == Scenes`, then sets `Picker` and re-clamps.
  2. `commit_name()` exists only on the editor, so the closed-editor case disappears by construction. When not on `Naming`, it returns `Ok(())` as a no-op.
  3. Add a test: `back()` on Naming leaves `scene_cursor` unchanged.
- **Technique:** Introduce Guard Clause; remove the conflated error path.
- **Target paths:** `src/tui/model/scene_profile/mod.rs`
- **Effort:** S | **Risk:** low (unreachable today).
- **Depends on:** L01-03
- **Verification:** `cargo test --lib tui::model`; `cargo test --lib tui::actions`.
- **Skills:** code-complete, doubt-driven-development
- **Verifier:** CONFIRMED.

---

### L01-21: The optimistic volume update bypasses the snapshot write path; volume arithmetic sits outside domain::volume

- **Severity:** low | **Category:** ddd-misplacement | **Smell:** Feature Envy + Magic Number
- **Locations:** `src/tui/model.rs:1128-1146`; `src/tui/actions.rs:669-707`
- **Evidence:**
  - `set_audio_volume_local` mutates `self.snapshot.as_mut()` directly (1140), although the field doc (381-388) says every write goes through set/update/clear.
  - `adjusted_focused_volume` uses `volume_percent.unwrap_or(50) as i16` and `(current + delta).clamp(0, 100) as u8`.
  - It calls `crate::domain::volume::percent_to_mul` by an inline path (1143).
- **Impact:** Two write paths for mirrored state, and volume policy spread across three modules.
- **Recommendation:**
  1. Add `pub const DEFAULT_PERCENT: u8 = 50;` and `pub fn stepped_percent(current: Option<u8>, delta: i16) -> u8` to `src/domain/volume.rs`, with tests (floor 0, ceiling 100, None -> 50 + delta).
  2. `adjusted_focused_volume` calls it.
  3. `set_audio_volume_local` becomes `self.update_snapshot(|s| if let Some(a) = s.audio_inputs.iter_mut().find(|a| a.name == name) { a.set_level(percent_to_mul(percent)) })`, using `use crate::domain::volume::percent_to_mul`.
- **Technique:** Move Function; route the write through the single write path.
- **Target paths:** `src/domain/volume.rs`, `src/tui/model/mod.rs`
- **Effort:** S | **Risk:** `update_snapshot` re-derives the caches on every keypress (a clone of the visible scenes + a `ResourceIndex` rebuild). That is fine at human key rates.
- **Depends on:** L01-14
- **Verification:** `cargo test --lib domain::volume`; `cargo test --lib tui::model adjusted_focused_volume`; `cargo test --lib tui::model set_audio_volume_local`; `cargo test --lib tui::actions`.
- **Skills:** code-complete, clean-code-guard
- **Verifier:** CONFIRMED.

---

### L01-22: Hitboxes/HitView/ListOffsets are defined in mouse.rs; the paging policy `half_page` is in render.rs and used by actions

- **Severity:** low | **Category:** boundary-violation | **Smell:** misplaced type / Feature Envy
- **Locations:** `src/tui/render.rs:10-15, 74-91, 120-142`; `src/tui/mouse.rs:20-129`; `src/tui/actions.rs:26, 355-359`
- **Evidence:**
  - `render.rs` (the view) imports `mouse::{HitView, Hitboxes, ListOffsets}` to build its return value.
  - `half_page` (128-142) is navigation policy, consumed only by `actions.rs:355, 359`.
  - The Main branch spells out `settings_list: Rect::default()`, `scene_profile_list: Rect::default()`, `settings: 0` and `scene_profile: 0` where `..Hitboxes::default()`/`..ListOffsets::default()` would do.
- **Impact:** The dependency runs view -> controller, and the render module carries non-render policy.
- **Recommendation:**
  1. Create `src/tui/hitboxes.rs`. Move `HitView`, `Hitboxes` (+`Index<FocusPanel>`, `panel_at`, `contains`) and `ListOffsets` there from `mouse.rs`, and put `pub use crate::tui::hitboxes::{HitView, Hitboxes, ListOffsets};` in `mouse.rs`.
  2. Move `half_page` + `rows_in` into `impl Hitboxes { pub fn half_page(&self, model: &TuiModel) -> usize }`. `actions.rs` calls `ctx.hits.half_page(model)`.
  3. In `render.rs:74-91`, use the struct-update syntax for the zero fields. Note: `ratatui::layout::Rect` may then become unused in render.rs; remove the import if clippy says so.
  4. `mouse.rs` belongs to another lane; coordinate with it.
- **Technique:** Move Class + Move Function.
- **Target paths:** `src/tui/hitboxes.rs`, `src/tui/render.rs`, `src/tui/mouse.rs`, `src/tui/actions.rs`
- **Effort:** S | **Risk:** low.
- **Depends on:** none
- **Verification:** `cargo test --lib tui::mouse`; `cargo test --lib tui::actions`; `cargo test --test tui_widget_rendering`.
- **Skills:** frontend-ui-engineering, refactoring-guru
- **Verifier:** CONFIRMED (the `half_page` range is 120-142 including its doc).

---

### L01-23: The IPC session adapter sits in the TUI root next to presentation modules

- **Severity:** low | **Category:** ddd-misplacement | **Smell:** infrastructure mixed into the presentation namespace
- **Locations:** `src/tui/session.rs:1-34`; consumers `src/tui/app.rs`, `src/tui/actions.rs:136`, `src/tui/daemon.rs`
- **Evidence:** `session.rs` wraps `ipc::unix_client::IpcClient`: it subscribes to state/events/logs and sends one-shot commands via `send_command_within_timeout`. It is infrastructure, yet listed flat in `tui/mod.rs`.
- **Impact:** The TUI has no visible infra boundary, so a guard cannot express "model/widgets must not use the IPC client" by path prefix.
- **Recommendation:**
  1. Create `src/tui/infra/mod.rs` (`pub mod session;`) and `git mv src/tui/session.rs src/tui/infra/session.rs`.
  2. Keep `pub use infra::session;` in `tui/mod.rs` so the `crate::tui::session` path keeps working for `tests/tui_session.rs`.
  3. `daemon.rs` is a candidate to join it; it is another lane's scope, so coordinate.
  4. Extend the L01-06 guard: `src/tui/model/**` and `src/tui/widgets/**` must not import `tui::infra` or `ipc::unix_client`.
- **Technique:** Move Module.
- **Target paths:** `src/tui/infra/mod.rs`, `src/tui/infra/session.rs`
- **Effort:** S | **Risk:** low (path-only change).
- **Depends on:** L01-06
- **Verification:** `cargo build`; `cargo test --test tui_session`; `cargo test --test architecture_boundaries`.
- **Skills:** rust-linux-apps, frontend-ui-engineering
- **Verifier:** CONFIRMED.

---

### L01-24: Duplicated test fixtures across the model, actions, mouse and completion tests

- **Severity:** low | **Category:** test-smell | **Smell:** Duplicate Code (same names, different contents)
- **Locations:** `src/tui/model.rs:1868-1908, 2324-2346`; `src/tui/actions.rs:936-955`; `src/tui/mouse.rs:452-470`; `src/tui/completion.rs:140-165`
- **Evidence:**
  - `scene_profile_model()` exists at model.rs:2324 and at actions.rs:936 with different fixtures.
  - `model_with_scenes` takes a `Vec<SceneState>` at model.rs:1876 and a count at mouse.rs:459.
  - Scene and audio builders are repeated in three modules.
- **Impact:** One fixture is easy to mistake for another, and each new `SceneState`/`AudioState` field touches several places.
- **Recommendation:**
  1. Add `#[cfg(test)] pub(crate) mod test_support;` in `src/tui/mod.rs`.
  2. In `src/tui/test_support.rs`, add `scene(name)`, `hidden_scene(name)`, `audio(name, percent)`, `profile(name, hidden)` and `model_with(snapshot) -> TuiModel`. `model_with` goes through `set_snapshot`, so fixtures come from the real path, per the project rule.
  3. Rename the two `scene_profile_model` fixtures by intent: `model_with_active_profile_hiding_main` and `editor_open_on_profile_hiding_utility`.
- **Technique:** Extract Module (test-only).
- **Target paths:** `src/tui/test_support.rs`
- **Effort:** M | **Risk:** none to production.
- **Depends on:** L01-02, L01-14
- **Verification:** `cargo test --lib tui::`; the test count is unchanged.
- **Skills:** code-review-and-quality, refactoring-guru
- **Verifier:** CONFIRMED. Added the L01-14 dependency, because `model_with` replaces the struct-literal constructors.

---

### L01-25: CommandPaletteState fields are public while completions must stay in step through edit_palette

- **Severity:** low | **Category:** code-smell | **Smell:** Inappropriate Intimacy (invariant documented, not enforced)
- **Locations:** `src/tui/model.rs:534-618, 698-718`; `src/tui/actions.rs:252-291`; `src/tui/input.rs:816-817, 848-849, 956-957, 1059-1060`
- **Evidence:**
  - `pub active`, `pub input`, `pub completions` and `pub completion_idx`.
  - `edit_palette` (705-711) recomputes the completions.
  - `CommandPaletteState::open` (551) does not clear `completions`; it is correct only because it is always called through `edit_palette`.
  - `actions.rs` edits inside the closure (`model.edit_palette(|palette| palette.input.push(c))`) and calls `model.command_palette.close()` directly.
  - Tests write `active`/`input` directly.
- **Impact:** A future direct call to `open(..)` would leave a stale completion menu.
- **Recommendation:**
  1. Make the fields private. Add getters `is_active()`, `input()`, `completions()`, `selected()`.
  2. Replace the closure API with an edit enum: `pub enum PaletteEdit { Open { prefix: char, seed: String }, Push(char), Backspace, ClearToPrefix, DeleteWord }`, applied by `TuiModel::edit_palette(edit: PaletteEdit)`. The mutators on `CommandPaletteState` become private to `model/` (`pub(in crate::tui::model)`).
  3. Keep `close`, `cycle_next` and `cycle_prev` public; they need no recompute.
  4. Add `#[cfg(test)] pub(crate) fn with_input(prefix, s)` for the input.rs tests.
  5. Update `widgets/command_palette.rs` and the `mouse.rs` reads.
- **Technique:** Encapsulate Field; Replace closure with a command enum.
- **Target paths:** `src/tui/model/palette.rs`, `src/tui/model/mod.rs`, `src/tui/actions.rs`
- **Effort:** S | **Risk:** low.
- **Depends on:** L01-02
- **Verification:** `cargo test --lib tui::input`; `cargo test --lib tui::actions`; `cargo test --lib tui::mouse`; `cargo test --test tui_widget_rendering`.
- **Skills:** clean-code-guard, code-perfection
- **Verifier:** ADJUSTED. The reviewer's "make the editing ops `pub(super)`" cannot compile: `actions.rs` calls them inside the `edit_palette` closure it supplies. It was replaced with a `PaletteEdit` enum, which keeps the mutators private to `model/`.

## 6. Strengths to preserve

- **Invariants behind methods where it mattered most.**
  - `snapshot` and both caches are private, and every write goes through set/update/clear (`model.rs:380-389, 815-861`).
  - `PanelCursors` are private and clamped (469-486, 950-959).
  - `meters` are private behind the decay write path (405-410).
  - Keep these as the method surface of the extracted sub-structs.
- **Named transitions.** `open/cancel/apply/preview_theme_picker` (1034-1068), `CommandPaletteState::open/close`, and `edit_palette` re-deriving completions in one place (705-711). `cancel` vs `clear_pending` is deliberately split (684-696).
- **Typed outcomes instead of bools or literals.** `SceneProfileCycle` has three states. `SceneProfileNameError::message_key()` keeps i18n keys out of model logic (227-235).
- **Safety-first editor.**
  - Delete is armed, then confirmed.
  - The armed name is pinned against snapshot races.
  - A pending delete is cleared on any cursor move (1485).
  - Stale config entries are surfaced, not silently re-saved, and stale detection is suppressed while the scene list is unknown (1430-1448).
- **Defensive arithmetic.**
  - `FrameCounters::since` saturates across OBS restarts.
  - Meter levels sanitise NaN/inf.
  - `revealed_last_result` and `delete_word` respect char boundaries.
- **event_applier reports undecodable payloads.** They go to tracing and to the log pane, with tests (`event_applier.rs:28-33, 68-135`). It returns a redraw hint, so meter floods do not force per-event redraws.
- **series.rs** is the pattern to copy: one type, one job, documented capacity, tests.
- **render.rs** is a pure composition function that returns `Hitboxes`, draws the modal overlay last, and documents why the editor is also drawn on the disconnected screen.
- **A dense, behavior-named test suite** (~70 model tests, `TestBackend` widget tests) makes every proposed move verifiable.

## 7. Refuted findings appendix

None. Every reviewer finding was backed by code at or near the cited lines. Eight were adjusted (L01-03, L01-06, L01-07, L01-11, L01-14, L01-17, L01-18, L01-25 — see each finding's verifier line for what changed): one severity drop (L01-06 high -> medium), line corrections, and three recommendation fixes (L01-18 baseline handling, L01-25 visibility that would not compile, L01-11 `Option<ThemePicker>` instead of a data-carrying `View`).

## Not checked / risk

- No cargo run: the line counts and test names come from reading files, not from `--list`.
- Widget read counts (e.g. "~90 `model.theme`") are grep approximations. Implementers should rely on compiler errors, not on these counts.
- `mouse.rs`, `actions.rs`, `input.rs`, `completion.rs` and `daemon.rs` belong to other lanes. Coordinate the moves in L01-06, L01-22 and L01-23 with them to avoid conflicting splits.
