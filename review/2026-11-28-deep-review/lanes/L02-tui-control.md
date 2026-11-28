# L02 – TUI control layer: deep review (verified)

- **Lane:** L02-tui-control
- **Date:** 2026-11-28
- **Repo:** `/home/worxbend/Projects/obsctl-rs` (crate `obsctl-rs`, lib `obsctl_rs`, bin `obsctl`, Rust edition 2024)
- **Scope:** `src/tui/actions.rs`, `src/tui/input.rs`, `src/tui/keymap.rs`, `src/tui/completion.rs`, `src/tui/mouse.rs`, `src/tui/daemon.rs`, `src/tui/app.rs`, `src/tui/spinner.rs`, `src/tui/anim.rs`, `src/tui/mod.rs`. Read for context only: `src/tui/render.rs`, `src/tui/session.rs`, `src/tui/event_applier.rs`, `src/tui/model.rs` (705-711), `src/tui/widgets/connection.rs`, `src/ipc/protocol.rs`, `src/ipc/unix_client.rs`, `src/server/command_args.rs`, `src/server/command_executor.rs`, `src/cli/router.rs`, `src/cli/client_commands.rs`, `src/domain/parser.rs`, `tests/architecture_boundaries.rs`, `tests/dependency_boundaries.rs`, `tests/tui_widget_rendering.rs`.
- **Method:** reviewer pass + adversarial verifier pass. The verifier re-opened every cited line range, re-ran greps, checked commit stats, and refuted or adjusted claims. No code edited, no cargo run (lane rule).

### Size of files in scope (production vs test)

| File | Total | `#[cfg(test)]` starts at | Production lines |
|---|---|---|---|
| `src/tui/actions.rs` | 1327 | 710 | ~709 |
| `src/tui/input.rs` | 1066 | 438 | ~437 |
| `src/tui/mouse.rs` | 736 | 414 | ~413 |
| `src/tui/daemon.rs` | 754 | 538 | ~537 |
| `src/tui/app.rs` | 554 | 495 | ~494 |
| `src/tui/completion.rs` | 435 | 132 | ~131 |
| `src/tui/keymap.rs` | 401 | 279 | ~278 |
| `src/tui/spinner.rs` | 289 | 153 | ~152 |
| `src/tui/anim.rs` | 230 | 132 | ~131 |
| `src/tui/mod.rs` | 17 | – | 17 |

No single file is a 1000+ line production god file; the problem is **role files that aggregate every feature** (actions, input, mouse, daemon) plus cyclic module coupling.

### Skills applied

| Skill | How it was applied |
|---|---|
| `refactoring-guru` | Every finding names a catalog smell and a technique; moves ordered before behaviour changes; stop conditions per step. |
| `code-perfection` | Smell gate: Long Method, Switch Statements, Shotgun Surgery, Primitive Obsession, Dead Code, Inappropriate Intimacy, Boolean Blindness, fake async. |
| `clean-code-guard` (review mode) | SRP per module, DIP for completion source, fake/always-None returns, dead code, swallowed errors (the `let _` in `TerminalGuard::drop` and the debouncer are deliberate best effort and accepted). |
| `code-complete` | Routine size, parameter count, nested key-routing conditionals, trust-boundary validation stays in one gateway module. |
| `code-review-and-quality` | Five axes; judged whether the prior refactors reduced complexity or only relocated it. |
| `code-review` | Evidence-only, failure-scenario-backed findings; read-only. |
| `rust-systems-contracts` | Task ownership (`JoinHandle`/`AbortHandle`), stringly `Result<_, String>` errors, typed protocol structs vs hand JSON, `pub use` transition paths for items used by integration tests. |
| `rust-linux-apps` | Ratatui terminal rules: no blocking work in the event loop, bounded queues, terminal restore on panic, async results correlated with the active session, atomic rename vs lost update. |
| `frontend-ui-engineering` | Transferable parts only: mode/state placement, keyboard/mouse parity, connected/disconnected/empty/error states. |

Did not apply: `frontend-design`, `frontend-dev-guidelines` (React/MUI/CSS specific; no web UI here), `security-best-practices` (Python/JS/Go only), `architecture-review` (needs the Ontoly CLI/MCP, absent), `performance-engineering` (load/soak tooling; no SLO target in this lane — only the event-loop blocking finding is performance-related), `workflow-authoring` (no workflow script in scope), `security-and-hardening` (no new trust boundary in scope beyond target-name validation, which is already centralized in `domain::names::checked_name`). The verifier did not load extra skills; it re-checked the reviewer's skill-driven claims against code.

---

## 2. Summary

Counts after verification: **high 2, medium 11, low 12** (25 surviving: 15 CONFIRMED, 9 ADJUSTED, 1 verifier-added). Refuted: 0 whole findings; one sub-claim of L02-23 refuted.

1. **[high] L02-01** Control layer is sliced by technical role. Each scene-profile feature commit touched 10-11 TUI files (`e9b9b16`, `0d43db1`). Shotgun Surgery + Divergent Change. Fix: keep the input -> action -> update -> gateway pipeline, split each layer per feature.
2. **[high] L02-02** The event loop awaits daemon round-trips inline (`app.rs:357-367` -> `actions.rs:213`). One slow command freezes keys, redraw, pushed state and Ctrl-C for up to 30 s (`IPC_RESPONSE_TIMEOUT`, `ipc/unix_client.rs:127`).
3. **[medium] L02-03** `R` / `<leader>oc` while connected spawns a second session forwarder and never cancels the first. Result: duplicated log/event delivery and a leaked task + socket per press. (Downgraded from high: the stale-error flip is transient, because `event_applier.rs:25` sets `connected_to_daemon = true` on the next state push.)
4. **[medium] L02-04** Module cycles: `input <-> keymap` (TuiAction lives in `input.rs`), `app <-> actions` (`spawn_session_forwarder`), `model <-> completion`, and the controller depends on the renderer (`render::half_page`).
5. **[medium] L02-05** `dispatch()` is a 238-line, ~56-arm match over a flat 56-variant `TuiAction`.
6. **[medium] L02-06** `tui/daemon.rs` (537 prod lines) mixes palette interpretation, wire mapping, validation, reply presentation and a scene-profile use case. Errors are already-localized `String`s.
7. **[medium] L02-07 / L02-08** Duplicated scene-profile knowledge: `MAX_HIDDEN_SCENES_PER_PROFILE` is defined twice. The TUI parses replies by string key although `SaveSceneProfileResult` / `SetSceneProfileResult` exist, and its test fixtures are hand-written JSON (CLAUDE.md forbids hand-written fixtures).
8. **[medium] L02-10 / L02-11** Input mode is derived three times with different precedence. On the disconnected screen, keys still reach an invisible palette, an invisible which-key, and dashboard commands (`r` sends ReloadConfig to a daemon known to be absent and overwrites the error line).
9. **[medium] L02-12** The TUI rewrites the config file itself, synchronously on the async loop, outside the daemon's `config_file` mutex. Read-modify-write can lose a scene profile the daemon saved in between.
10. **[low x12]** Dead code (`AnimClock::spinner`, `ActionOutcome::maybe_status`, an unreachable `ipc_rx` `None` arm), mixed-concern helper files (anim, spinner), duplicated Esc/right-click semantics, `&str` which-key keys, completion re-encoding the parser grammar, `app.rs` split, test placement, missing architecture guards, over-public `tui` modules.

---

## 3. Prior refactor assessment

Commits checked with `git show --stat`: `d10cb6f`, `b011b90`, `2e30b98`, `e9b9b16`, `0d43db1` (plus the commit list in the task: `c516762`, `5ba49a8`, `96a1236`, `26c7d26`, `64156bb`, `1d71ff0`).

**Real boundaries (keep, do not redo):**
- `d10cb6f` "split the event loop into deciding, sending, and drawing". `app.rs` -1108/+, `actions.rs` +672, `daemon.rs` +272, `render.rs` +106. This was a real seam. `dispatch()` is synchronous and socket-free and returns `DaemonWork` data. The classification test needs no daemon (`actions.rs:226-233`, test `every_action_is_classified_without_a_daemon` ~804-916). `render()` is a pure frame composer that returns `Hitboxes`.
- `b011b90`: `keymap.rs` +376 made the which-key data-driven, so one table serves both `resolve` and the menu (`keymap.rs:1-7`). Completion reads `parser::argument_kind` instead of a private alias list.
- `Flow`, `ActionOutcome` and `PaletteOutcome` enums replaced boolean/string control flow (`app.rs:282-306`, `actions.rs:44-59`, `daemon.rs:31-45`).
- `2e30b98`: in `mouse.rs`, offsets are read back from Ratatui (`ListOffsets`, `mouse.rs:58-77`) instead of hand-porting `get_items_bounds`.
- `TuiOptions::from_config` no longer does I/O (`app.rs:58-85`). `CommandPayload` constructors are used instead of hand-built envelopes (`daemon.rs:87-92`).

**What only moved code:**
- The splits were by technical role (keys / mouse / decide / send / draw), not by feature or bounded context. Two later features each touched 10-11 TUI files: `e9b9b16` (actions +315, input +228, mouse +71, daemon +73, keymap +33, completion +31, render +46, model +890, widgets) and `0d43db1` (actions +373, daemon +476, input +101, mouse +119, keymap +20, model +607, ...). The role files have grown back into feature aggregators.
- Shared types were left in consumer files: `TuiAction` in `input.rs`, `Hitboxes` in `mouse.rs`, `half_page` in `render.rs` (used by `actions.rs`), `spawn_session_forwarder` in `app.rs` (used by `actions.rs`). These create module cycles.
- `daemon.rs` is named after the server, but it is the client-side gateway plus presentation plus a use case.
- The decide/perform seam is structural only: the event loop still awaits the perform half inline (L02-02).
- No architecture guard was added for the new internal layers (L02-24).

---

## 4. Proposed module split for this scope

### 4.1 Before

```
src/tui/
  mod.rs          (all modules `pub mod`)
  app.rs          options + TerminalGuard + splash + event loop + forwarder + debouncer
  actions.rs      ActionCtx, ActionOutcome, Dispatched, DaemonWork(+run), handle_action, dispatch (all features), scene_profile_action, persist_theme_choice, adjust_focused_volume
  input.rs        TuiAction, SceneProfileAction, MAX_COUNT, handle_key + palette/scene_profile/settings/pending/main keys, motion_key, count_digit
  keymap.rs       Pending, which-key tables, menu, resolve
  mouse.rs        HitView, Hitboxes, ListOffsets, geometry helpers, handle_mouse + per-view handlers
  daemon.rs       palette dispatch, Command->payload, validation, ReplyStyle, reply parsing, scene-profile save/activate/clear, set_volume
  session.rs      TuiEventSession, send_command
  completion.rs   compute(input, &TuiModel)
  render.rs       render + half_page
  anim.rs         AnimClock (+dead spinner), pulse_at, blend, gradient_line, sparkline*
  spinner.rs      BroadcastState spinners + block font
```

### 4.2 After (target)

```
src/tui/
  mod.rs                       module list; transition shims (see 4.4)
  action.rs                    TuiAction (grouped sub-enums) + SceneProfileAction — pure data
  hitboxes.rs                  Hitboxes, HitView, ListOffsets, Index impls, contains, content_rect, index_at_row, index_at_content_row, half_page, log_rows
  mode.rs                      InputMode + input_mode(&TuiModel) (or model/mode.rs if L01 makes model a directory)
  keymap.rs                    Pending, which-key tables (key: char), menu, resolve
  completion.rs                compute(input, &CompletionSource) — no TuiModel import
  input/
    mod.rs                     handle_key: global Ctrl-C pass + match input_mode(); escape_action()
    keys/palette.rs            palette_key
    keys/scene_profile.rs      scene_profile_key, sp(), picker_motion()
    keys/pending.rs            pending_key
    keys/settings.rs           settings_key
    keys/dashboard.rs          main_key, audio_panel_key()
    keys/motion.rs             motion_key, count_digit, MAX_COUNT
    keys/disconnected.rs       (behaviour PR, L02-11)
    mouse/mod.rs               handle_mouse (dispatch on HitView)
    mouse/scene_profile.rs     scene_profile_mouse
    mouse/settings.rs          settings_mouse
    mouse/dashboard.rs         main_mouse, logs_mouse, palette_mouse, panel_mouse, index_at
  update/
    mod.rs                     ActionOutcome, Dispatched, DispatchEnv, handle_action, run_action, dispatch (one arm per group)
    effects.rs                 DaemonWork + execute (later spawned, L02-02); optional DaemonPort trait
    palette.rs                 palette arms incl. PaletteSubmit
    navigation.rs              focus, nav, log scroll, SelectIndex/ActivateIndex, activate_focused
    audio.rs                   ToggleMute, VolumeUp/Down, volume_delta, adjust_focused_volume (-> ())
    appearance.rs              toggle(model, AppearanceToggle)
    settings.rs                Open/Close/Select/Apply theme
    scene_profile.rs           Open/Close/CycleNext, scene_profile_action, selected_scene_profile_name, new_scene_profile_row_status, save_scene_profile
  gateway/                     client-side infrastructure (replaces daemon.rs + session.rs)
    mod.rs
    session.rs                 TuiEventSession, send_command, SessionHandle, spawn_session_forwarder
    requests.rs                command_to_payload, sanitize_target_arg, checked_target, checked_volume, RequestError
    replies.rs                 ReplyStyle, reply_payload, summarize_json (only t! for daemon replies)
    palette.rs                 PaletteOutcome, dispatch_palette_command, help_line
    scene_profiles.rs          SceneProfileReply (typed + lenient), SaveFollowUp, save_follow_up, save_and_maybe_activate, activate, clear, send_set_scene_profile, send_save_scene_profile
    theme_persistence.rs       persist_theme_choice (sync, run via spawn_blocking)
  app/
    mod.rs                     pub async fn run; pub use options::TuiOptions
    options.rs                 TuiOptions, from_config, Default
    terminal.rs                TerminalGuard (+ panic hook, behaviour commit)
    splash.rs                  run_splash, SPLASH_DURATION, SPLASH_FRAME_INTERVAL
    event_loop.rs              LoopChannels, start_session, report_connect_failure, Flow, run_loop, handle_terminal_event, draw
    tasks.rs                   spawn_volume_debouncer
  anim.rs                      AnimClock (no spinner), PULSE_PERIOD_TICKS, pulse_at
  spinner.rs                   BroadcastState, active_states, frame, splash_frame
  widgets/primitives/          (shared with widgets lane) block_font.rs, gradient.rs, sparkline.rs
```

Out of `src/tui` but required: `src/domain/scene_profiles.rs` (+`MAX_HIDDEN_SCENES_PER_PROFILE`), `src/domain/parser.rs` (+`quote_token`, `split_palette_prefix`), optional `src/client/requests.rs` (L02-14), `tests/architecture_boundaries.rs` (L02-24).

### 4.3 Responsibility and dependency direction

- `action.rs`: vocabulary only. Imports `model::FocusPanel`, `keymap::Pending`. Nothing else.
- `input/**`, `keymap.rs`: map terminal events to actions. May import `action`, `keymap`, `hitboxes`, `mode`, `model` (read). Must **not** import `update`, `gateway`, `app`.
- `update/**`: apply actions to the model; classify daemon work. May import `action`, `model`, `hitboxes` (read), and `gateway` types needed by `DaemonWork` (`ReplyStyle`) and in `effects.rs` the gateway functions. Optional DDD hardening: define `trait DaemonPort` in `update/effects.rs`, implemented in `gateway`, so `update` does not depend on infrastructure and effects can be tested with a fake. Must not import `crossterm` or `ratatui::Frame`.
- `gateway/**`: IPC client infrastructure. Imports `ipc::{protocol, unix_client}`, `domain`. Must not import `widgets`, `input`, `update`, `app`.
- `hitboxes.rs`: geometry of the last frame. Imports `model::{FocusPanel, TuiModel, View}` and `widgets::audio::{visible_strips, strip_index_at}`. This is a one-way edge to widget geometry functions. Widgets must not import `hitboxes`; only `render.rs` builds `Hitboxes`.
- `app/**`: composition root. Imports everything above. Inside `tui`, nothing imports `app`. `cli/router.rs:346,353` imports `tui::app::{TuiOptions, run}`, which stays valid through `app/mod.rs`.
- No module imports `obs::client`/`obs::connection`/`tokio_tungstenite`. The thin-client rule is preserved.

### 4.4 Transition shims (keep until `tests/tui_widget_rendering.rs` is migrated)

Paths used by integration tests: `tui::input::TuiAction` (tests line 9, 2508), `tui::input::SceneProfileAction` (2508), `tui::keymap::Pending` (10), `tui::mouse::{HitView, Hitboxes, ListOffsets, handle_mouse}` (2067, 2509, 2562), `tui::spinner::{block_word, frame, BroadcastState}` (324, 401-405, 494, 521).

- `src/tui/input/mod.rs`: `pub use crate::tui::action::{TuiAction, SceneProfileAction};`
- `src/tui/mod.rs`: `pub mod mouse { pub use super::hitboxes::{HitView, Hitboxes, ListOffsets}; pub use super::input::mouse::handle_mouse; }`. Alternatively keep `src/tui/mouse.rs` as a 3-line re-export file.
- `src/tui/spinner.rs`: `pub use crate::tui::widgets::primitives::block_font::{block_word, block_width, BLOCK_HEIGHT};`

### 4.5 Move table

| Item | From | To | Finding |
|---|---|---|---|
| `TuiAction`, `SceneProfileAction` | `input.rs:12-143` | `action.rs` | L02-04 |
| `MAX_COUNT`, `motion_key`, `count_digit` | `input.rs:8-10, 317-333, 428-436` | `input/keys/motion.rs` | L02-10 |
| `palette_key` | `input.rs:170-191` | `input/keys/palette.rs` | L02-10 |
| `scene_profile_key` | `input.rs:200-288` | `input/keys/scene_profile.rs` | L02-10 |
| `settings_key` | `input.rs:290-306` | `input/keys/settings.rs` | L02-10 |
| `pending_key` | `input.rs:338-345` | `input/keys/pending.rs` | L02-10 |
| `main_key` | `input.rs:347-426` | `input/keys/dashboard.rs` | L02-10 |
| `handle_key` | `input.rs:145-168` | `input/mod.rs` | L02-10 |
| `HitView`, `Hitboxes`, `ListOffsets`, both `Index` impls, `panel_at`, `contains`, `inner`, `index_at_row`, `index_at_content_row` | `mouse.rs:23-187` | `hitboxes.rs` (`inner` renamed `content_rect`) | L02-09 |
| `half_page` | `render.rs:120-142` | `hitboxes.rs` | L02-09 |
| `handle_mouse` | `mouse.rs:189-206` | `input/mouse/mod.rs` | L02-10 |
| `scene_profile_mouse` | `mouse.rs:208-283` | `input/mouse/scene_profile.rs` | L02-10 |
| `settings_mouse` | `mouse.rs:285-318` | `input/mouse/settings.rs` | L02-10 |
| `main_mouse`, `logs_mouse`, `palette_mouse`, `panel_mouse`, `index_at`, `WHEEL_ROWS` | `mouse.rs:20-21, 143-162, 320-412` | `input/mouse/dashboard.rs` (`WHEEL_ROWS` to `input/mouse/mod.rs`) | L02-10 |
| `ActionCtx`, `ActionOutcome`, `Dispatched`, `handle_action`, `run_action`, `done`, `daemon`, `dispatch` | `actions.rs:35-89, 192-471` | `update/mod.rs` | L02-05 |
| `DaemonWork` + `run` | `actions.rs:90-190` | `update/effects.rs` | L02-05/L02-02 |
| palette arms | `actions.rs:252-293` | `update/palette.rs` | L02-05 |
| focus/nav/log/select arms, `activate_focused` | `actions.rs:295-383, 645-667` | `update/navigation.rs` | L02-05 |
| mute/volume arms, `volume_delta`, `adjust_focused_volume`, `VOLUME_STEP` | `actions.rs:32, 384-393, 669-672, 692-708` | `update/audio.rs` | L02-05/L02-17 |
| `ToggleIcons`, `ToggleAdvancedUi` arms | `actions.rs:396-413` | `update/appearance.rs` | L02-05 |
| settings arms | `actions.rs:414-426` | `update/settings.rs` | L02-05 |
| scene-profile arms, `scene_profile_action`, `selected_scene_profile_name`, `new_scene_profile_row_status`, `save_scene_profile` | `actions.rs:443-639` | `update/scene_profile.rs` | L02-05 |
| `persist_theme_choice` | `actions.rs:674-690` | `gateway/theme_persistence.rs` | L02-12 |
| `TuiEventSession`, `send_command` | `session.rs:1-34` | `gateway/session.rs` | L02-06 |
| `spawn_session_forwarder` | `app.rs:436-455` | `gateway/session.rs` | L02-03/L02-04 |
| `help_line`, `PaletteOutcome`, `dispatch_palette_command` | `daemon.rs:21-85` | `gateway/palette.rs` | L02-06 |
| `command_to_payload`, `sanitize_target_arg`, `checked_target`, `checked_volume` | `daemon.rs:94-146, 243-260` | `gateway/requests.rs` | L02-06 |
| `ReplyStyle`, `reply_payload`, `summarize_json` | `daemon.rs:148-228, 527-536` | `gateway/replies.rs` | L02-06 |
| `send_simple_with_target`, `send_set_volume` | `daemon.rs:230-241, 510-525` | `gateway/requests.rs` (they validate then call replies) | L02-06 |
| `MAX_HIDDEN_SCENES_PER_PROFILE` | `daemon.rs:262-268` + `server/command_args.rs:66` | `domain/scene_profiles.rs` | L02-07 |
| `send_save_scene_profile`, `SceneProfileReply`, `SaveFollowUp`, `save_follow_up`, `save_and_maybe_activate_scene_profile`, `activate_scene_profile`, `clear_scene_profile`, `send_set_scene_profile`, `scene_profile_reply` | `daemon.rs:270-508` | `gateway/scene_profiles.rs` | L02-06/L02-08 |
| `TuiOptions` + impls | `app.rs:43-100` | `app/options.rs` | L02-22 |
| `TerminalGuard` | `app.rs:102-144` | `app/terminal.rs` | L02-22 |
| `run_splash`, `SPLASH_*` | `app.rs:39-41, 167-211` | `app/splash.rs` | L02-22 |
| `LoopChannels`, `start_session`, `report_connect_failure`, `Flow`, `run_loop`, `handle_terminal_event`, `draw` | `app.rs:213-434` | `app/event_loop.rs` | L02-22 |
| `spawn_volume_debouncer` | `app.rs:457-493` | `app/tasks.rs` | L02-22 |
| `blend` | `anim.rs:59-72` | `theme.rs` (or `theme/color.rs`) | L02-15 |
| `gradient_line` | `anim.rs:74-93` | `widgets/primitives/gradient.rs` | L02-15 |
| `ramp_line`, `sparkline`, `sparkline_ascii` | `anim.rs:95-130` | `widgets/primitives/sparkline.rs` | L02-15 |
| `BLOCK_HEIGHT`, `GLYPH_WIDTH`, `glyph`, `block_width`, `block_word` | `spinner.rs:103-151` | `widgets/primitives/block_font.rs` | L02-16 |
| `quote_argument` | `completion.rs:105-120` | `domain/parser.rs` as `quote_token` | L02-21 |

### 4.6 Migration order (each step must pass `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-targets --all-features`)

1. Tiny independent fixes: L02-07 (shared const), L02-17 (always-None return), L02-15 step 1 (delete `AnimClock::spinner`), L02-22 step "unreachable None arm".
2. L02-24 rules (a)/(b): guards that already pass on `main`.
3. L02-04: `action.rs`, forwarder move to `session.rs`, `CompletionSource`.
4. L02-09: `hitboxes.rs`.
5. L02-22: `app/` directory split (pure moves).
6. L02-05: regroup `TuiAction`, then the `update/` split. Then L02-23 (DispatchEnv) and L02-13 (model setters, per field).
7. L02-10: `mode.rs` + `input/` split, then L02-18, L02-19.
8. L02-06: `gateway/` split; L02-08 typed replies; L02-21 parser helpers; L02-15/L02-16 primitives moves (coordinate with widgets lane).
9. L02-24 rule (c) for the new layers; L02-25 visibility narrowing.
10. Behaviour PRs, each with its own regression test: L02-03 (session handle), L02-02 (non-blocking effects), L02-11 (disconnected keys), L02-12 step 1 then step 2 (IPC contract change as one unit), L02-22 panic hook, L02-14 (cross-lane).

---

## 5. Findings

### L02-01 — TUI control layer is sliced by technical role; every feature is Shotgun Surgery across 6-11 files
- **Severity:** high · **Category:** ddd-misplacement · **Effort:** L · **Risk:** low (pure moves; visibility only)
- **Smell:** Shotgun Surgery; Divergent Change.
- **Locations:** `src/tui/input.rs:108-143, 200-288`; `src/tui/actions.rs:111-123, 157-187, 443-469, 476-639`; `src/tui/mouse.rs:208-283`; `src/tui/daemon.rs:262-508`; `src/tui/keymap.rs:115-129, 141-151`; `src/tui/completion.rs:82-84`.
- **Evidence:** The scene-profile feature is spread across 6+ files:
  - `input.rs`: `SceneProfileAction` and `scene_profile_key`.
  - `actions.rs`: `DaemonWork::SceneProfileSave/Activate/Clear`, `scene_profile_action`, `save_scene_profile`, `new_scene_profile_row_status`.
  - `mouse.rs`: `scene_profile_mouse`.
  - `daemon.rs`: `SceneProfileReply`, `SaveFollowUp`, `save_and_maybe_activate_scene_profile`, activate and clear.
  - `keymap.rs`: leader `P`/`N` and find `P`.
  - `completion.rs`: `ArgumentKind::SceneProfile`.

  `git show --stat e9b9b16` touches 10 TUI files and `0d43db1` touches 11. The palette (`palette_key`, `actions.rs:252-293`, `palette_mouse`, `dispatch_palette_command`, completion) and settings (`settings_key`, `actions.rs:414-426`, `persist_theme_choice`, `settings_mouse`) follow the same pattern.
- **Impact:** Each new modal edits the same 5 role files. Review needs unrelated context, and merge conflicts concentrate in those files.
- **Recommendation:**
  1. Keep the layered pipeline (input -> action -> update -> gateway). Its dependency direction is clean.
  2. Inside each layer, split one file per feature, using L01 model-slice names: `palette`, `scene_profile`, `settings`, `navigation`/`audio`/`dashboard`, `connection`.
  3. Execute L02-04 -> L02-05 -> L02-10 -> L02-06 in that order. Each is a pure move with `pub use` shims (section 4.4).
- **Technique:** Move Function / Extract Module per feature.
- **Target paths:** `src/tui/update/`, `src/tui/input/`, `src/tui/gateway/`.
- **Depends on:** L02-04, L02-05, L02-06, L02-10.
- **Verification:** `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`; `cargo test --test architecture_boundaries --test dependency_boundaries`; clippy `-D warnings`. Acceptance: the next scene-profile change touches only `*/scene_profile*.rs` plus model/widget files (`git diff --stat`).
- **Skills:** refactoring-guru, code-perfection, code-review-and-quality.
- **Verifier:** CONFIRMED. Commit stats and file locations match.

### L02-02 — Event loop awaits daemon round-trips inline; input, redraw and IPC intake freeze for up to 30 s
- **Severity:** high · **Category:** performance/responsiveness · **Effort:** M · **Risk:** medium (ordering semantics change)
- **Smell:** Blocking call in the UI loop (hidden dependency on IPC latency).
- **Locations:** `src/tui/app.rs:325-370` (select), `389-423` (`handle_terminal_event`); `src/tui/actions.rs:127-189, 208-215`; `src/ipc/unix_client.rs:127-144`.
- **Evidence:**
  - The `events.next()` arm awaits `handle_terminal_event(...)` (`app.rs:357-367`).
  - That awaits `handle_action` -> `run_action` -> `DaemonWork::run` (`actions.rs:213`).
  - `run` awaits `send_command`, bounded only by `IPC_RESPONSE_TIMEOUT = 30 s` (`unix_client.rs:127`).
  - While it waits, the ticker (`app.rs:327`), `ipc_rx` (332) and `status_rx` (349) arms are not polled.
  - A scene-profile save is two sequential round trips (`daemon.rs:451-458`).
  - Raw mode turns Ctrl-C into a key event, which is not processed until the await returns.
  - The volume path already avoids this with a debouncer task (`app.rs:457-493`).
- **Impact:** A slow OBS request or a hung daemon freezes the TUI. The forwarder blocks once 64 messages are queued (`app.rs:237`).
- **Recommendation (behaviour change, own PR after the structural moves):**
  1. Add `enum EffectResult { Status(String), Quit, OpenSettings, Reconnected(TuiEventSession), RetryFailed(String) }` in `src/tui/update/effects.rs`.
  2. Change `DaemonWork::run(self, &mut TuiModel, ctx)` into `async fn execute(self, env: EffectEnv) -> EffectResult`. `EffectEnv` owns `PathBuf` socket/config paths. It takes no `&mut TuiModel`.
  3. In `run_action`, replace `work.run(model, ctx).await` with `tokio::spawn` of `execute` that sends to `effect_tx`.
  4. Add an `effect_rx` arm to `run_loop` that applies the result: `Status` -> `set_last_result`, `OpenSettings` -> `open_theme_picker`, `Reconnected` -> SessionHandle replace (L02-03) + `mark_connected`, `Quit` -> `Flow::Quit(0)`.
  5. Merge `status_rx` into `effect_rx`: the debouncer sends `EffectResult::Status`.
  6. Keep `dispatch` synchronous and unchanged so the classification tests stay valid.
  7. Document that replies may now arrive out of order, and that the status line shows the last reply to arrive.
- **Technique:** Separate orchestration from effect execution (Command pattern + channel).
- **Target paths:** `src/tui/update/effects.rs`, `src/tui/app/event_loop.rs`.
- **Depends on:** L02-03 (RetryConnect must be serialized through SessionHandle).
- **Verification:** New tokio test with a `UnixListener` in a `tempfile` dir that accepts and never answers. Assert that a key action dispatched after the slow command is applied within one tick. `cargo test --lib tui::`; `cargo test --test server_integration`.
- **Skills:** rust-linux-apps, code-review-and-quality.
- **Verifier:** CONFIRMED. Line numbers adjusted slightly (select arm 357-367).

### L02-03 — RetryConnect while connected spawns a second session forwarder; the old one is never cancelled
- **Severity:** medium (was high) · **Category:** concurrency · **Effort:** M · **Risk:** low
- **Smell:** Untracked task / resource ownership not modelled.
- **Locations:** `src/tui/actions.rs:136-143`; `src/tui/app.rs:248-254, 332-347, 436-455`; `src/tui/input.rs:385`; `src/tui/keymap.rs:199-203`; `src/tui/event_applier.rs:25`.
- **Evidence:**
  - `R` (`input.rs:385`) and `<leader>oc` (`keymap.rs:199-203`) map to `RetryConnect` unconditionally, including while `connected_to_daemon` is true.
  - `DaemonWork::RetryConnect` calls `TuiEventSession::connect` + `spawn_session_forwarder`. That function `tokio::spawn`s and discards the handle (`app.rs:440`).
  - The old forwarder keeps sending into the same `ipc_tx`, so each subscription delivers the initial snapshot and every `events`/`logs` push. Log lines are duplicated.
  - When either forwarder ends with `Err`, the ipc arm sets `connected_to_daemon = false` (`app.rs:336`).
- **Verifier adjustment:** The disconnected flip is **transient**: `event_applier.rs:25` sets `connected_to_daemon = true` on the next `state` push from the live session. Pressing R while disconnected is safe, because the old forwarder already exited on its error. The real defects are duplicated delivery and one leaked task + socket per press while connected. Severity lowered to medium.
- **Recommendation (bug-fix PR with regression test):**
  1. Create `src/tui/gateway/session.rs` with `struct SessionHandle { abort: Option<tokio::task::AbortHandle>, generation: u64 }` and `fn replace(&mut self, session: TuiEventSession, tx: Sender<(u64, Result<ServerMessage, String>)>)`. It aborts the old task, increments `generation`, then spawns the new forwarder tagging each message with the generation.
  2. Own `SessionHandle` in `LoopChannels` (`app.rs:215-225`).
  3. In the ipc arm, drop messages whose generation is not the current one.
  4. Move `spawn_session_forwarder` (`app.rs:436-455`) into `gateway/session.rs` (also fixes the `actions <-> app` cycle, L02-04).
  5. Optional, separate commit: make `R` a no-op with a status line while connected.
- **Technique:** Extract Class (SessionHandle owns the task).
- **Target paths:** `src/tui/gateway/session.rs`, `src/tui/app/event_loop.rs`.
- **Verification:** Tokio test with an `IpcServer` (from `src/ipc/unix_server.rs`) bound in a tempdir: RetryConnect twice, publish one log, assert `model.logs` grows by exactly 1. `cargo test --lib tui::`; `cargo test --test server_integration`.
- **Skills:** rust-systems-contracts, rust-linux-apps.
- **Verifier:** ADJUSTED. Severity high -> medium; impact corrected; added `event_applier.rs:25`.

### L02-04 — Action vocabulary lives in input.rs and creates module cycles
- **Severity:** medium · **Category:** boundary-violation · **Effort:** S · **Risk:** low (visibility only)
- **Smell:** Inappropriate Intimacy; misplaced type.
- **Locations:** `src/tui/input.rs:12-143`; `src/tui/keymap.rs:9`; `src/tui/actions.rs:16-29`; `src/tui/app.rs:436-455`; `src/tui/mouse.rs:15-18`; `src/tui/completion.rs:1, 25`; `src/tui/model.rs:705-711`; `src/tui/render.rs:13, 120-142`.
- **Evidence:**
  - `TuiAction` and `SceneProfileAction` are declared in `input.rs`. They are consumed by `keymap.rs:9`, `mouse.rs:16` and `actions.rs:23`. `input.rs:3-6` imports `keymap`, which makes the cycle `input <-> keymap`.
  - `actions.rs:17` imports `app::spawn_session_forwarder` while `app.rs:26` imports `actions`: cycle.
  - `model.rs:708` calls `crate::tui::completion::compute(&input, self)` while `completion.rs:1` imports `TuiModel`: cycle.
  - `actions.rs:26` imports `render::half_page`, and `render.rs:13` imports `mouse::{HitView, Hitboxes, ListOffsets}`. The controller depends on the renderer.
- **Impact:** Layers cannot be tested or guarded in isolation. L01's model split drags completion along.
- **Recommendation:**
  1. Create `src/tui/action.rs` and move `TuiAction` and `SceneProfileAction` there. Add `pub use crate::tui::action::{TuiAction, SceneProfileAction};` in `input.rs` (tests use `tui::input::TuiAction` at `tests/tui_widget_rendering.rs:9, 2508`). Re-point `keymap.rs`, `mouse.rs`, `actions.rs` to `tui::action`. `MAX_COUNT` stays in input (later `input/keys/motion.rs`).
  2. Move `spawn_session_forwarder` from `app.rs` to `src/tui/session.rs` (later `gateway/session.rs`).
  3. Move `half_page` into `hitboxes.rs` (L02-09).
  4. Change `completion::compute(input, model: &TuiModel)` to `compute(input, source: &impl CompletionPool)`. Define `pub trait CompletionPool { fn scenes(&self) -> &[SceneState]; fn profiles(&self) -> &[String]; fn scene_profile_names(&self) -> Vec<String>; fn scene_collections(&self) -> &[String]; fn audio_inputs(&self) -> &[AudioState]; }` in `completion.rs` and implement it for `TuiModel` in `model.rs` (DIP: the abstraction lives with its client). The return types must match the current model accessor signatures; check them before writing.
- **Technique:** Extract Module; Move Function; Dependency Inversion.
- **Target paths:** `src/tui/action.rs`, `src/tui/session.rs`, `src/tui/completion.rs`.
- **Verification:** `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`. Extend `tests/architecture_boundaries.rs` (L02-24 c): `src/tui/completion.rs` must not import `tui::model`; `input*`/`keymap.rs`/`mouse*` must not import `tui::actions`/`tui::update`/`tui::app`.
- **Skills:** refactoring-guru, clean-code-guard.
- **Verifier:** ADJUSTED. Added the `render.rs:13` edge and test line 9. Replaced the `CompletionSource` struct (which would allocate a `Vec` copy per keystroke) with a trait.

### L02-05 — dispatch() is a 238-line Switch Statement over a flat 56-variant enum
- **Severity:** medium · **Category:** code-smell · **Effort:** M · **Risk:** medium (touches tests constructing `TuiAction`)
- **Smell:** Long Method; Switch Statements; Large Class (enum); Duplicate Code (toggle arms, focus arms).
- **Locations:** `src/tui/actions.rs:234-471` (dispatch), `476-593` (scene_profile_action), `296-335` (10 focus arms), `396-413` (two toggles), `433-440` (8 `simple(...)` rows); `src/tui/input.rs:13-106`.
- **Evidence:**
  - `TuiAction` has 56 variants (verifier count).
  - Ten focus arms differ only in target: four `model.focus = FocusPanel::X` and six `model.focus = model.focus.left()/right()/up()/down()/next()/prev()`.
  - `ToggleIcons` (396-404) and `ToggleAdvancedUi` (405-413) have the same shape with a different bool and i18n key pair.
  - Exhaustiveness is deliberate (doc at 226-233) and must be kept.
- **Recommendation:**
  1. In `action.rs`, group the variants: `TuiAction::{Quit, Pending(PendingAction{Set(Pending), Clear, PushCount(u32)}), Palette(PaletteAction), Focus(FocusTarget), Nav(NavAction), Audio(AudioAction), Settings(SettingsAction), Appearance(AppearanceToggle), Daemon(DaemonCommand), RetryConnect, SceneProfile(SceneProfileAction), OpenSceneProfiles, CloseSceneProfiles, SceneProfileCycleNext}`.
     - `FocusTarget::{Panel(FocusPanel), Move(Direction)}` with `Direction::{Left, Right, Up, Down, Next, Prev}`.
     - `AppearanceToggle::{Icons, AdvancedUi}`.
     - `DaemonCommand::{ReloadConfig, DumpConfig, ValidateConfig, ObsStatus, ServerStatus, ToggleStream, ToggleRecord, ReconnectObs}` with `const fn server_command(self) -> (ServerCommand, ReplyStyle)`.
     - Every constructor must stay usable in `const` context, because `keymap::entry`/`seeded` are `const fn`.
  2. Keep `handle_action`'s `keeps_pending` rule: it becomes `matches!(action, TuiAction::Pending(PendingAction::Set(_) | PendingAction::PushCount(_)))`.
  3. Create `src/tui/update/{mod.rs, palette.rs, navigation.rs, audio.rs, appearance.rs, settings.rs, scene_profile.rs}`. The top-level `dispatch` gets one arm per group, delegating to `palette::dispatch(a, model)` and so on. No wildcard arms anywhere.
  4. Move `scene_profile_action`, `selected_scene_profile_name`, `new_scene_profile_row_status` and `save_scene_profile` to `update/scene_profile.rs`.
  5. Collapse the toggles into `appearance::toggle(model, AppearanceToggle)`, with an i18n key pair per variant.
  6. In the same commit, update the keymap tables, `input`, `mouse`, the test `every_action_is_classified_without_a_daemon` (`actions.rs` ~804-916) and the `tests/tui_widget_rendering.rs` call sites.
- **Technique:** Replace flat enum with grouped sub-enums (precedent: `SceneProfileAction`); Extract Function per group; Parameterize Function.
- **Target paths:** `src/tui/action.rs`, `src/tui/update/*.rs`.
- **Depends on:** L02-04.
- **Verification:** `cargo test --lib tui::` (the classification test must still list every variant); `cargo test --test tui_widget_rendering`; clippy `-D warnings`; `grep -n "_ =>" src/tui/update/` must show no new wildcard on `TuiAction` groups.
- **Skills:** refactoring-guru, code-perfection, code-complete.
- **Verifier:** ADJUSTED. Variant count corrected (56); added the `keeps_pending` and `const fn` constraints.

### L02-06 — tui/daemon.rs mixes gateway, validation, wire mapping, reply presentation and a use case
- **Severity:** medium · **Category:** god-file · **Effort:** M · **Risk:** low if i18n keys are preserved
- **Smell:** Divergent Change; Large Module; Uncommunicative Name (`daemon` is the client side).
- **Locations:** `src/tui/daemon.rs:21-85` (palette), `94-146, 230-260` (mapping + validation), `148-228, 527-536` (replies), `262-508` (scene-profile use case), `510-525` (volume).
- **Evidence:**
  - 537 production lines with five reasons to change.
  - All errors are `Result<_, String>` that are already localized (`checked_target` 245-248, `checked_volume` 254-259, `command_to_payload` 143-145).
  - `ReplyStyle::describe_success` is a `#[cfg(test)]` method inside the production impl (192-195).
- **Impact:** Any wording, wire, validation or policy change edits one file. Callers cannot branch on error kind (e.g. timeout vs rejected target).
- **Recommendation:**
  1. Create `src/tui/gateway/mod.rs` and move `session.rs` there as `gateway/session.rs`.
  2. `gateway/requests.rs`: `command_to_payload`, `sanitize_target_arg`, `checked_target`, `checked_volume`, `send_simple_with_target`, `send_set_volume`. Introduce `enum RequestError { InvalidTarget(String), VolumeOutOfRange, TooManyHiddenScenes { max: usize }, InvalidSceneName(String), NotADaemonCommand }` with one `fn message(&self) -> String` that maps to the **exact existing keys**: `tui.daemon.invalid_target`, `tui.daemon.volume_out_of_range`, `tui.daemon.too_many_hidden_scenes`, `tui.daemon.invalid_scene_name`, `tui.daemon.not_a_daemon_command`. The existing wrapping must be preserved byte for byte, e.g. the palette path wraps errors in `tui.daemon.reply_error`.
  3. `gateway/replies.rs`: `ReplyStyle`, `reply_payload`, `summarize_json`, and `RequestError::message` (the presenter).
  4. `gateway/palette.rs`: `help_line`, `PaletteOutcome`, `dispatch_palette_command`.
  5. `gateway/scene_profiles.rs`: everything in `daemon.rs:262-508`.
  6. Delete the `#[cfg(test)] describe_success`. Tests call `describe_success_with(.., &t!("tui.daemon.ok"))`.
  7. Re-point imports in `actions.rs`/`update` and `app.rs`, then delete `daemon.rs` and `session.rs`. No integration test imports `tui::daemon` or `tui::session` (verified by grep).
- **Technique:** Extract Module x5; Replace Error String with Error Type.
- **Target paths:** `src/tui/gateway/{mod,session,requests,replies,palette,scene_profiles}.rs`.
- **Depends on:** none for the moves. L02-03 adds `SessionHandle` into the same `session.rs`.
- **Verification:** `cargo test --lib tui::` (daemon tests move with their functions); `cargo test --test server_integration`; `grep -c 't!(' src/tui/gateway/requests.rs src/tui/gateway/session.rs` returns 0.
- **Skills:** refactoring-guru, rust-systems-contracts, clean-code-guard.
- **Verifier:** ADJUSTED. Dependency on L02-03 removed (the moves are independent); `InvalidSceneName` added to the enum; `send_*` placement made explicit.

### L02-07 — MAX_HIDDEN_SCENES_PER_PROFILE duplicated between TUI and server
- **Severity:** medium · **Category:** duplication · **Effort:** S · **Risk:** none
- **Smell:** Duplicate Code (duplicated knowledge).
- **Locations:** `src/tui/daemon.rs:262-268, 291-297`; `src/server/command_args.rs:66, 81-83, 167, 241-251`; `src/domain/scene_profiles.rs`.
- **Evidence:** `daemon.rs:268 const MAX_HIDDEN_SCENES_PER_PROFILE: usize = 128;`. Its doc says it "Mirrors the cap the daemon enforces in `server::command_executor`", but the authority is actually `server/command_args.rs:66 pub(super) const MAX_HIDDEN_SCENES_PER_PROFILE: usize = 128;`. Nothing ties the two together.
- **Impact:** If the server cap is raised, the TUI still rejects valid profiles with `tui.daemon.too_many_hidden_scenes`.
- **Recommendation:**
  1. Add `pub const MAX_HIDDEN_SCENES_PER_PROFILE: usize = 128;` to `src/domain/scene_profiles.rs`. This is a domain rule; domain imports no ipc/obs, so it complies with `dependency_boundaries`.
  2. `server/command_args.rs`: delete the local const and add `use crate::domain::scene_profiles::MAX_HIDDEN_SCENES_PER_PROFILE;`. Its test import at 167 then resolves via `super::`; keep it compiling by re-exporting with `pub(super) use`, or import from domain in the test.
  3. `tui/daemon.rs` (later `gateway/scene_profiles.rs`): same import; delete the const and the stale "mirrors command_executor" comment.
- **Technique:** Move Field (to the domain).
- **Verification:** `cargo test --lib server::command_args`; `cargo test --lib tui::`; `grep -rn "MAX_HIDDEN_SCENES_PER_PROFILE: usize" src` returns exactly 1 line.
- **Skills:** clean-code-guard.
- **Verifier:** CONFIRMED. Noted that the doc comment names the wrong server module.

### L02-08 — Scene-profile replies are re-parsed by string key; test fixtures are hand-written JSON
- **Severity:** medium · **Category:** api-contract · **Effort:** S · **Risk:** none if the lenient fallback is kept
- **Smell:** Primitive Obsession (stringly JSON access); Duplicate Code (wire shape known twice); hand-written protocol fixture.
- **Locations:** `src/tui/daemon.rs:349-362` (`parse`), `622-630, 653-657, 690-698, 740-746` (fixtures); `src/ipc/protocol.rs:591-611`; `src/server/command_executor.rs:566, 685-693`.
- **Evidence:**
  - `SceneProfileReply::parse` reads `field("hidden")`, `"created"`, `"active"`, `"warnings"` by string key.
  - The server serializes `SaveSceneProfileResult { message, hidden, listed, created, renamed, active, warnings }` and `SetSceneProfileResult { message, hidden, listed, warnings }`, both `Serialize + Deserialize`.
  - The fixtures are `json!({...})` literals. `created_save_reply()` (622-630) even omits `listed` and `active`, so it is not the shape the server sends, despite its doc claiming "The exact payload ... cmd_save_scene_profile answers".
- **Impact:** Renaming a field in `ipc::protocol` compiles cleanly and silently zeroes the TUI's counts.
- **Recommendation:**
  1. In `gateway/scene_profiles.rs`, add `impl From<SetSceneProfileResult> for SceneProfileReply` and `impl From<SaveSceneProfileResult> for SceneProfileReply`.
  2. `SceneProfileReply::from_set(v: Option<&Value>)` = `v.and_then(|v| serde_json::from_value::<SetSceneProfileResult>(v.clone()).ok()).map(Into::into).unwrap_or_else(|| Self::parse(v))`. Do the same for save. Keep `parse` as the lenient fallback, so the documented behaviour (343-348) is preserved.
  3. Call `from_set` in `send_set_scene_profile` and `from_save` in `send_save_scene_profile` (today both go through `scene_profile_reply`; split it per command).
  4. Rewrite the fixtures as `serde_json::to_value(SaveSceneProfileResult { .. }).unwrap()` so the compiler enforces the shape. Keep one explicit partial-JSON test for the lenient path (`a_reply_without_the_expected_fields_still_produces_a_line`).
  5. Optional: add a `tests/server_integration.rs` case that saves a profile through the daemon against the fake OBS server and asserts `SaveSceneProfileResult` deserializes from the real reply.
- **Technique:** Replace hand parsing with typed deserialization; fixtures from the real type.
- **Target paths:** `src/tui/gateway/scene_profiles.rs` (or `daemon.rs` if done before L02-06).
- **Verification:** `cargo test --lib tui::`; `cargo test --test server_integration`; manual check: rename a field locally and confirm a test fails.
- **Skills:** rust-systems-contracts, code-review-and-quality.
- **Verifier:** ADJUSTED. Line numbers corrected; added the incomplete-fixture evidence; removed the hard dependency on L02-06.

### L02-09 — Frame geometry type and the one-cell border rule are scattered across mouse, render and actions
- **Severity:** medium · **Category:** duplication · **Effort:** S · **Risk:** none
- **Smell:** Duplicate Code; Magic Number (border 2); Feature Envy (controller reads render geometry).
- **Locations:** `src/tui/mouse.rs:23-140, 164-187`; `src/tui/render.rs:120-142`; `src/tui/actions.rs:26, 354-371`; `src/tui/app.rs:317-318, 425-434`.
- **Evidence:** The border rule is written 4 times: `mouse.rs:133-140 inner()`, `render.rs:130-132 rows_in`, `render.rs:137 hits[FocusPanel::Audio].width.saturating_sub(2)`, `actions.rs:368 ctx.hits.logs.height.saturating_sub(2)`. `Hitboxes`/`HitView`/`ListOffsets` live in `mouse.rs`, are produced by `render.rs`, and are read by `actions.rs` and `app.rs`.
- **Recommendation:**
  1. Create `src/tui/hitboxes.rs` and move `HitView`, `Hitboxes`, `ListOffsets`, both `Index` impls, `Hitboxes::panel_at`, `contains`, `inner` (renamed `content_rect`, `pub(crate)`), `index_at_row` and `index_at_content_row` from `mouse.rs`, plus `half_page` from `render.rs`.
  2. Add `impl Hitboxes { pub(crate) fn log_rows(&self) -> usize { usize::from(content_rect(self.logs).height) } }` and use it in the `LogScrollUp` arm.
  3. In `half_page`, replace `rows_in` and the audio `width.saturating_sub(2)` with `content_rect(..)`.
  4. Shim: keep `tui::mouse::{HitView, Hitboxes, ListOffsets}` re-exported (tests 2067, 2509, 2562).
  5. Keep `scene_profile_list` as a content rect (no border; doc at `mouse.rs:49-51`).
- **Technique:** Extract Module.
- **Target paths:** `src/tui/hitboxes.rs`.
- **Depends on:** L02-04 (`half_page` move).
- **Verification:** `cargo test --lib tui::mouse`; `cargo test --lib tui::actions`; `cargo test --test tui_widget_rendering`; `grep -n 'saturating_sub(2)' src/tui/{mouse,render,actions}.rs` returns nothing.
- **Skills:** refactoring-guru, code-perfection.
- **Verifier:** CONFIRMED. Noted the `hitboxes -> widgets::audio` geometry edge (section 4.3).

### L02-10 — Input mode is derived three times with different precedence
- **Severity:** medium · **Category:** code-smell · **Effort:** M · **Risk:** medium (precedence must be copied exactly)
- **Smell:** Switch Statements (repeated type tests on mode flags); Boolean Blindness.
- **Locations:** `src/tui/input.rs:145-168`; `src/tui/mouse.rs:191-206, 320-338`; `src/tui/render.rs:19-118`.
- **Evidence:**
  - Keys: palette.active > scene_profile Some > pending.is_active > view==Settings > main.
  - Render: view==Settings > !connected_to_daemon (+ scene-profile overlay) > dashboard (+ palette, which-key, overlay).
  - Mouse: dispatches on render-produced `hits.view`, then re-checks `command_palette.active` and `pending` inside `main_mouse`.
  - The keyboard side has no Disconnected mode.
- **Recommendation:**
  1. Add `pub enum InputMode<'a> { Palette, SceneProfile(&'a SceneProfileEditor), Pending(Pending), Settings, Dashboard }` and `pub fn input_mode(model: &TuiModel) -> InputMode<'_>` in `src/tui/mode.rs`, or `src/tui/model/mode.rs` if L01 has made model a directory. Do not add it to the 2948-line `model.rs`. It encodes today's keyboard precedence exactly. Disconnected is not added yet (behaviour-preserving).
  2. `input/mod.rs`: `match input_mode(model)` delegating to `input/keys/{palette,scene_profile,pending,settings,dashboard}.rs` (move table 4.5). `motion_key` + `count_digit` + `MAX_COUNT` go to `input/keys/motion.rs`.
  3. Split mouse into `input/mouse/{mod.rs, scene_profile.rs, settings.rs, dashboard.rs}`. Keep `HitView`-based dispatch: mouse must follow what was drawn.
  4. Follow-up behaviour PR: L02-11.
- **Technique:** Replace Type Code with enum (derived state); Extract Module.
- **Target paths:** `src/tui/mode.rs`, `src/tui/input/mod.rs`, `src/tui/input/keys/`, `src/tui/input/mouse/`.
- **Depends on:** L02-04.
- **Verification:** `cargo test --lib tui::input`; `cargo test --lib tui::mouse`; `cargo test --test tui_widget_rendering`. Pinned precedence tests: `the_editor_answers_keys_before_a_pending_sequence_does`, `the_palette_still_wins_over_the_editor`, `settings_view_*`.
- **Skills:** refactoring-guru, frontend-ui-engineering, code-complete.
- **Verifier:** ADJUSTED. `InputMode` placed outside `model.rs` to avoid growing the L01 god file.

### L02-11 — Disconnected screen hides palette and which-key, but keys still route to them and to dashboard commands
- **Severity:** medium · **Category:** ux-tui · **Effort:** S · **Risk:** low
- **Smell:** Inconsistent mode model (keyboard vs render).
- **Locations:** `src/tui/render.rs:37-51`; `src/tui/input.rs:145-168, 347-426`; `src/tui/widgets/connection.rs:14-17, 49-52`; `src/tui/mouse.rs:195-198`; `locales/en.yml:106`.
- **Evidence:**
  - When `!connected_to_daemon`, render draws only `connection::render_unavailable` plus the scene-profile overlay. No palette, no which-key.
  - `handle_key` has no disconnected branch, so on that screen:
    - `:` opens an invisible palette.
    - `<Space>` arms an invisible which-key.
    - `r` sends `ReloadConfig` and Enter sends `SetScene` to a daemon known to be absent. The resulting IPC error overwrites `last_result`, which the unavailable screen shows as its explanation line (`connection.rs:17`).
  - The screen advertises "Press R to retry, q to quit." (`en.yml:106`).
  - Mouse maps only a left click to `RetryConnect` in that view.
- **Recommendation (behaviour PR after L02-10):**
  1. Add `InputMode::Disconnected`, chosen when `!model.connected_to_daemon && model.view != View::Settings && model.scene_profile.is_none()`. Check it **first**, before Palette. This mirrors render: Settings is drawn even when disconnected, and the scene-profile overlay is drawn on the disconnected screen and owns its keys.
  2. Add `input/keys/disconnected.rs`: `R` -> `RetryConnect`; `q`, `Ctrl-C` -> `Quit`; everything else `None`.
  3. On transition to disconnected (in `mark_disconnected`, L02-13), also `command_palette.close()` and `clear_pending()`, so a reconnect does not reveal stale modal state.
  4. Add unit tests in `disconnected.rs`. Add a `tests/tui_widget_rendering.rs` case: render disconnected, press `r`, assert the error line is unchanged.
- **Technique:** Extend derived mode; Extract Module.
- **Target paths:** `src/tui/input/keys/disconnected.rs`, `src/tui/mode.rs`.
- **Depends on:** L02-10.
- **Verification:** `cargo test --lib tui::input`; `cargo test --test tui_widget_rendering`.
- **Skills:** frontend-ui-engineering, rust-linux-apps.
- **Verifier:** ADJUSTED. The ambiguous precedence wording was replaced with an exact rule; added the advertised-keys evidence and modal cleanup.

### L02-12 — TUI rewrites the config file itself: blocking I/O on the async loop and a lost-update race with the daemon
- **Severity:** medium · **Category:** boundary-violation · **Effort:** M · **Risk:** step 2 is a public contract change
- **Smell:** Fake async (async fn with no await); Inappropriate Intimacy (presentation writes state the daemon owns).
- **Locations:** `src/tui/actions.rs:14, 154-156, 674-690`; `src/server/command_executor.rs:96, 113, 383, 469-483`.
- **Evidence:**
  - `persist_theme_choice` is `async fn` with no `.await`. It calls `loader::load_or_default` + `writer::write_atomic` synchronously on the runtime thread.
  - The daemon serializes its own config writes with `config_file: Mutex<()>` (`command_executor.rs:96`, locked at 383 and 483). The TUI process cannot take that lock.
  - So a TUI read-modify-write can overwrite a scene profile saved between the TUI's load and its write. Atomic rename prevents torn files, not lost updates.
- **Recommendation:**
  1. Step 1 (behaviour-preserving): move it to `src/tui/gateway/theme_persistence.rs` as sync `pub(crate) fn persist_theme_choice(path: Option<&Path>, id: &str) -> String`, and call it via `tokio::task::spawn_blocking` from the effect path. Convert the two `#[tokio::test]`s (`actions.rs:1309-1326`) to `#[test]`.
  2. Step 2 (contract change, one unit per CLAUDE.md, cross-lane with IPC/server): add IPC command `set_ui_theme` and change all of these together:
     - `ServerCommand` + `COMMANDS` row in `ipc::protocol`.
     - Executor arm under the `config_file` lock.
     - `PublicErrorCode` mapping if a new error appears.
     - README IPC Protocol table.
     - Integration test.
  3. The TUI sends `set_ui_theme` when connected, and falls back to the local write only when not connected.
- **Technique:** Move Function; later Replace Direct Access with Service Call.
- **Target paths:** `src/tui/gateway/theme_persistence.rs`.
- **Depends on:** L02-02 for the non-blocking path (step 1 can use `spawn_blocking` inside the current await without it).
- **Verification:** Step 1: moved tests pass (`cargo test --lib tui::`). Step 2: a `tests/server_integration.rs` case that saves a scene profile and sets the theme, then asserts both survive.
- **Skills:** rust-linux-apps, code-review-and-quality.
- **Verifier:** ADJUSTED. Lock line numbers corrected (383/483, not 390); dependency softened.

### L02-13 — Controllers mutate TuiModel public fields directly
- **Severity:** medium · **Category:** code-smell · **Effort:** M · **Risk:** many test edits; do one field per commit
- **Smell:** Inappropriate Intimacy; Data Class.
- **Locations:** `src/tui/actions.rs:138, 239, 297-334, 363, 380, 397, 406`; `src/tui/app.rs:235, 250, 271, 336, 343`; `src/tui/event_applier.rs:25`.
- **Evidence:**
  - `model.pending = pending` (actions 239).
  - Focus assigned directly 10 times (297-334), plus 363 and 380.
  - `model.show_icons = !model.show_icons` (397); `model.advanced_ui = ...` (406).
  - `model.connected_to_daemon = ...` is written in **6 places across 3 files**: actions 138; app 250, 271, 336, 343; event_applier 25.
  - `model.palette_prefix = ...` (app 235).
  - Other paths use methods (`open_palette`, `set_panel_cursor`, `nav_up`), so invariants hold only on some paths. The connect/disconnect transition (flag + status line + log) is duplicated between `report_connect_failure` (app 270-280) and the ipc arm (335-345).
- **Recommendation:**
  1. Add to the model (coordinate with L01): `focus_panel(FocusPanel)`, `move_focus(Direction)`, `set_pending(Pending)`, `toggle_icons() -> bool`, `toggle_advanced_ui() -> bool`, `mark_connected()`, `mark_disconnected(reason: Option<String>)`. `mark_disconnected` folds in `report_connect_failure` and the ipc arm.
  2. Replace the direct writes in actions/update, app and event_applier.
  3. Narrow field visibility: `pub(crate)` for fields widgets read, private for the rest. Tests that poke fields switch to setters or a test builder.
- **Technique:** Encapsulate Variable/Field.
- **Target paths:** `src/tui/model.rs` (or its L01 slices), `src/tui/update/`.
- **Depends on:** L02-05.
- **Verification:** `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`; `grep -nE 'model\.(focus|pending|connected_to_daemon|show_icons|advanced_ui) =' src/tui --include='*.rs' -r` returns only model-internal hits.
- **Skills:** refactoring-guru, clean-code-guard.
- **Verifier:** ADJUSTED. Write count corrected (6 in 3 files, adds `event_applier.rs:25`).

### L02-14 — Command-to-wire mapping duplicated between TUI and CLI
- **Severity:** low (was medium) · **Category:** duplication · **Effort:** M · **Risk:** CLI exit codes depend on error kind
- **Smell:** Duplicate Code (mapping table); Shotgun Surgery when adding a command.
- **Locations:** `src/tui/daemon.rs:94-146`; `src/cli/router.rs:525-625`; `src/cli/client_commands.rs:226-228`.
- **Evidence:**
  - TUI `command_to_payload` maps `domain::command::Command` -> `CommandPayload`.
  - CLI `proxy_payload` maps clap `Commands` -> `CommandPayload`.
  - Both enumerate the same `ServerCommand` set.
- **Verifier adjustment:** Validation is **already shared**: both wrap `domain::names::checked_name` (`client_commands.rs:227`, `daemon.rs:146-147`). Only the mapping table is duplicated, and the inputs are different types (clap vs domain). Adding a command already touches parser, protocol, README and CLI per CLAUDE.md, so the marginal cost is one more table. Severity lowered to low.
- **Recommendation (cross-lane with CLI/IPC lanes):**
  1. Create `src/client/requests.rs` (application layer for IPC clients; may import `domain` and `ipc::protocol`) with `pub fn payload_for(cmd: &domain::command::Command) -> Result<CommandPayload, RequestError>`.
  2. TUI `gateway/requests.rs` delegates to it.
  3. CLI: convert clap `Commands` into `domain::command::Command` for the proxied subset, then call `payload_for`. Map `RequestError` to `ObsctlError::CommandParseError(format!("target {e}"))` exactly as today, so exit codes and the `--json` envelope do not change.
  4. Add a guard: `src/client` must not import `tui` or `cli`.
- **Technique:** Extract Function into a shared application module.
- **Target paths:** `src/client/requests.rs`.
- **Depends on:** L02-06.
- **Verification:** `cargo test --test cli_integration`; `cargo test --lib cli::`; `cargo test --lib tui::`.
- **Skills:** refactoring-guru, rust-systems-contracts.
- **Verifier:** ADJUSTED. Severity medium -> low; router range corrected; noted the shared validation.

### L02-15 — anim.rs mixes clock state, colour math, span builder and chart rendering; AnimClock::spinner is dead
- **Severity:** low · **Category:** code-smell · **Effort:** S · **Risk:** none
- **Smell:** Divergent Change (low cohesion); Dead Code.
- **Locations:** `src/tui/anim.rs:21-47, 55-57, 59-72, 74-93, 95-130`.
- **Evidence:**
  - `AnimClock` (model state, ticked at `app.rs:328`) sits beside `blend`, `gradient_line` and `sparkline`/`sparkline_ascii`/`ramp_line`.
  - `anim::` is used by `widgets/{live_bar,scenes,splash,stats,status,audio,chrome,header}.rs`, `theme.rs` and `model.rs`.
  - `AnimClock::spinner` (39-46) has no caller outside anim's own tests (`grep -rn '\.spinner(' src tests` returns nothing). `spinner.rs` uses `rattles`.
- **Recommendation:**
  1. Delete `AnimClock::spinner` and its tests.
  2. Move `blend` to `src/tui/theme.rs` (or `theme/color.rs` if the theme lane splits it). Keep `pub use crate::tui::theme::blend;` in anim until callers are re-pointed.
  3. Move `gradient_line` to `src/tui/widgets/primitives/gradient.rs`, and `ramp_line`/`sparkline`/`sparkline_ascii` to `src/tui/widgets/primitives/sparkline.rs`.
  4. `anim.rs` keeps `AnimClock`, `PULSE_PERIOD_TICKS`, `pulse_at`. Leave `frame` public: about 10 widget call sites read `model.anim.frame`. A getter is optional churn.
- **Technique:** Remove Dead Code; Move Function.
- **Target paths:** `src/tui/anim.rs`, `src/tui/theme.rs`, `src/tui/widgets/primitives/`.
- **Verification:** `cargo test --lib tui::anim`; `cargo test --test tui_widget_rendering`; clippy `-D warnings`.
- **Skills:** code-simplification, refactoring-guru.
- **Verifier:** ADJUSTED. Dropped the "make `frame` private" step as low value; caller list corrected.

### L02-16 — spinner.rs bundles broadcast-state spinners with an unrelated block font
- **Severity:** low · **Category:** code-smell · **Effort:** S · **Risk:** none
- **Smell:** Divergent Change; minor per-frame allocation.
- **Locations:** `src/tui/spinner.rs:25-101` (states/frames), `103-151` (font).
- **Evidence:**
  - The font (`glyph`, `block_width`, `block_word`) is used by `widgets/status.rs:88-115` and `layout.rs:298-303`.
  - `block_word` allocates `fill.to_string()` plus a `replace` String per glyph row per frame (line 147).
  - Integration tests use `tui::spinner::block_word` (324, 494, 521) and `spinner::{frame, BroadcastState}` (401-405).
- **Recommendation:**
  1. Move `BLOCK_HEIGHT`, `GLYPH_WIDTH`, `glyph`, `block_width`, `block_word` to `src/tui/widgets/primitives/block_font.rs`, with a `pub use` from `spinner.rs`.
  2. Optional: iterate glyph row chars and push `fill` directly instead of `replace`.
  3. Leave `BroadcastState`/`active_states`/`frame`/`splash_frame` in `spinner.rs`.
- **Technique:** Extract Module.
- **Target paths:** `src/tui/widgets/primitives/block_font.rs`.
- **Verification:** `cargo test --lib tui::spinner`; `cargo test --test tui_widget_rendering`.
- **Skills:** code-simplification.
- **Verifier:** CONFIRMED.

### L02-17 — adjust_focused_volume returns an Option<String> that is always None
- **Severity:** low · **Category:** dead-code · **Effort:** S · **Risk:** none
- **Smell:** Fallacious return / Speculative Generality; Dead Code.
- **Locations:** `src/tui/actions.rs:71-77, 388-393, 692-708`.
- **Evidence:** Both exits return `None`: the early `?` at 702 and the final `None` at 707. The only consumers wrap it in `ActionOutcome::maybe_status` (388-393), which has no other caller. `let _ = vol_tx.send(..)` (706) can only fail after the debouncer task has died.
- **Recommendation:**
  1. Change the signature to `fn adjust_focused_volume(model, vol_tx, delta)` returning `()`. Use `if let Some((name, pct)) = ... { ... }` instead of `?`.
  2. Rewrite the arms as `{ adjust_focused_volume(..); done() }`.
  3. Delete `ActionOutcome::maybe_status`.
  4. Optional, separate behaviour change: report "volume worker stopped" when `send` fails.
- **Technique:** Change Function Declaration; Remove Dead Code.
- **Target paths:** `src/tui/actions.rs` (later `src/tui/update/audio.rs`).
- **Verification:** `cargo test --lib tui::actions`; clippy `-D warnings`.
- **Skills:** clean-code-guard, code-simplification.
- **Verifier:** CONFIRMED.

### L02-18 — Key routing repeats wrappers, ctrl guards and Ctrl-C handling across modes
- **Severity:** low · **Category:** code-smell · **Effort:** S · **Risk:** the global Ctrl-C pass must not fire in the palette
- **Smell:** Duplicate Code; Conditional Complexity.
- **Locations:** `src/tui/input.rs:200-288, 204-206, 297, 354, 407-419, 231-236 vs 251-256`.
- **Evidence:**
  - `Some(TuiAction::SceneProfile(SceneProfileAction::X))` is written 21 times (verifier recount: 3 delete + 6 picker + 6 scenes + 6 naming).
  - Ctrl-C -> Quit is matched separately at 204-206, 297 and 354. In the palette it maps to `ClosePalette` (174).
  - Five arms in a row guard on `model.focus == FocusPanel::Audio` (407-419).
  - The j/k/Up/Down picker motions are duplicated between the Picker and Scenes stages.
- **Recommendation:**
  1. In `input/mod.rs`, add `fn global_key(key) -> Option<TuiAction>` for Ctrl-C -> Quit, applied after the palette check and before other modes.
  2. In `input/keys/scene_profile.rs`, add `const fn sp(a: SceneProfileAction) -> Option<TuiAction>` and `fn list_motion(code, ctrl) -> Option<SceneProfileAction>` shared by the Picker and Scenes stages.
  3. In `input/keys/dashboard.rs`, extract `fn audio_panel_key(code, ctrl, count) -> Option<TuiAction>`, called first when focus is Audio. It replaces the 5 guarded arms and must sit after the ctrl arms.
- **Technique:** Extract Function; Decompose Conditional.
- **Target paths:** `src/tui/input/mod.rs`, `src/tui/input/keys/scene_profile.rs`, `src/tui/input/keys/dashboard.rs`.
- **Depends on:** L02-10.
- **Verification:** `cargo test --lib tui::input`. Pinned by `ctrl_pane_navigation_takes_priority_over_audio_panel_keys`, `the_audio_matrix_swaps_the_navigation_axes`, `a_pending_delete_takes_every_key_until_it_is_answered`.
- **Skills:** code-perfection, code-complete.
- **Verifier:** CONFIRMED.

### L02-19 — Right-click "Esc" semantics re-implemented in mouse instead of reusing the key router
- **Severity:** low · **Category:** duplication · **Effort:** S · **Risk:** pending-delete differs deliberately
- **Smell:** Duplicate Code (meaning of Esc known twice).
- **Locations:** `src/tui/mouse.rs:226-236, 239-247, 291-294, 326-332`; `src/tui/input.rs:173, 220, 247, 264, 279, 298, 362`.
- **Evidence:**
  - Right-click maps to `CloseSceneProfiles` / `SceneProfile::Back` / `SceneProfile::NameCancel` (242-246), `CloseSettings` (293), `ClosePalette` / `ClearPending` (327-331).
  - The key router maps Esc to the same actions.
  - Nothing tests that the two agree.
- **Recommendation:**
  1. Add `pub(crate) fn escape_action(model: &TuiModel) -> Option<TuiAction>` in `input/mod.rs` = `handle_key(model, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))`.
  2. Call it from right-click in `scene_profile_mouse` (stage branch only), `settings_mouse` and `main_mouse`.
  3. Keep explicit: during pending delete, *any* mouse Down is `DeleteCancel` (230-236), not just right-click.
  4. Add a unit test asserting right-click == Esc for every `InputMode` except Disconnected (mouse dispatches on `HitView::Disconnected` before reaching here).
- **Technique:** Extract Function.
- **Target paths:** `src/tui/input/mod.rs`, `src/tui/input/mouse/`.
- **Depends on:** L02-10.
- **Verification:** `cargo test --lib tui::mouse`; `cargo test --lib tui::input`.
- **Skills:** refactoring-guru.
- **Verifier:** CONFIRMED. The verifier traced Esc through `handle_key` for each mode: results match the mouse mapping in every mode except pending-delete-any-click (kept) and Disconnected (unreachable).

### L02-20 — which-key tables use &str keys and a depth-1 group lookup
- **Severity:** low · **Category:** code-smell · **Effort:** S · **Risk:** none
- **Smell:** Primitive Obsession; duplicated data (prefix repeats key); hidden coupling (groups only resolvable from `LEADER_ROOT`).
- **Locations:** `src/tui/keymap.rs:50-56, 73-88, 98-139, 236-277`.
- **Evidence:**
  - `WhichKeyEntry.key: &'static str`, but every entry is one char.
  - Lookups use `e.key.starts_with(ch)` (246, 272).
  - `group("s", .., "<leader>s", ..)` duplicates the key inside the prefix.
  - `resolve` turns every Group into `SetPending(Pending::LeaderGroup(ch))` (274), and `menu(LeaderGroup)` searches only `LEADER_ROOT` (243-261). A nested group would therefore open the wrong menu.
- **Recommendation:**
  1. Cheapest, behaviour-preserving: add a test asserting no `KeyOutcome::Group` exists outside `LEADER_ROOT`, and that every key is exactly one char.
  2. Then change `key: char`, compare with `==`, and render via `to_string()` in `widgets/which_key.rs`.
  3. Derive the prefix as `format!("<leader>{key}")` at render time, or keep `prefix` but assert it equals `"<leader>" + key` in a test.
- **Technique:** Replace Primitive with Type; Introduce Assertion (test).
- **Target paths:** `src/tui/keymap.rs`, `src/tui/widgets/which_key.rs`.
- **Verification:** `cargo test --lib tui::keymap`; `cargo test --test tui_widget_rendering`.
- **Skills:** code-perfection.
- **Verifier:** ADJUSTED. The `Pending::Menu(&'static [..])` alternative was dropped as speculative; the test was put first.

### L02-21 — Completion re-encodes the parser's quoting and prefix grammar
- **Severity:** low · **Category:** duplication · **Effort:** S · **Risk:** none for the move
- **Smell:** Duplicate Code (the tokenizer's inverse lives in another module); inconsistent prefix stripping.
- **Locations:** `src/tui/completion.rs:5-10, 66-70, 105-120`; `src/domain/parser.rs:11, 354, 471-528`.
- **Evidence:**
  - `quote_argument` escapes `\` and `"` "the way the parser's tokenizer reads them", but `tokenize` is private to `domain::parser`.
  - `split_prefix` strips exactly one prefix char, while `parser::parse` uses `trim().trim_start_matches(PALETTE_PREFIXES)` (354). So `::sc` parses but completes to nothing, because the body `":sc"` matches no command.
- **Recommendation:**
  1. Add `pub fn quote_token(name: &str) -> Cow<'_, str>` next to `tokenize` in `src/domain/parser.rs`, with a round-trip test: `tokenize(quote_token(x)) == [x]` for names with spaces, quotes and backslashes. Use it from completion and delete `quote_argument`.
  2. Add `pub fn split_palette_prefix(input: &str) -> (&str, &str)` in the parser that keeps completion's current single-strip behaviour, and use it in completion. Decide single vs repeated strip for both in a separate behaviour PR.
- **Technique:** Move Function.
- **Target paths:** `src/domain/parser.rs`, `src/tui/completion.rs`.
- **Verification:** `cargo test --lib domain::parser`; `cargo test --lib tui::completion` (`every_offered_completion_parses` must stay green).
- **Skills:** clean-code-guard, refactoring-guru.
- **Verifier:** CONFIRMED.

### L02-22 — app.rs combines terminal ownership, options, splash, event loop and background tasks; unreachable arm; no panic hook
- **Severity:** low · **Category:** god-file · **Effort:** S · **Risk:** none for moves; the panic hook is a behaviour change
- **Smell:** Divergent Change (494 prod lines, five concerns); Dead Code (unreachable branch).
- **Locations:** `src/tui/app.rs:43-100, 102-144, 167-211, 213-434, 436-493`; `342-345`.
- **Evidence:**
  - `ipc_rx` `None` (342-345) is unreachable: `LoopChannels` holds `ipc_tx` for the whole loop (218, 258).
  - `grep -rn "panic::set_hook\|take_hook" src` returns nothing. `TerminalGuard::drop` restores the terminal on unwind, but the default hook prints the panic message *before* drop, while still on the alternate screen, so the message is lost.
- **Recommendation:**
  1. Convert to `src/tui/app/` per section 4.5: `mod.rs` keeps `pub async fn run` and `pub use options::TuiOptions` (used by `cli/router.rs:346,353`).
  2. Remove the unreachable side effect: `None => Flow::idle()`, or drop the arm with a comment explaining why the channel cannot close.
  3. Behaviour commit: in `terminal.rs`, install a panic hook in `TerminalGuard::acquire`. It restores the terminal (same steps as drop) and then calls the previous hook. Guard against double restore.
- **Technique:** Extract Module; Remove Dead Code.
- **Target paths:** `src/tui/app/{mod,options,terminal,splash,event_loop,tasks}.rs`.
- **Depends on:** none for the moves. `spawn_session_forwarder` goes to `session.rs` (L02-04/L02-03).
- **Verification:** `cargo test --lib tui::app`; `cargo build --release`. Manual: `obsctl tui` with and without a daemon. There is no PTY test, so this is not verified automatically.
- **Skills:** rust-linux-apps, refactoring-guru.
- **Verifier:** CONFIRMED. Dependency on L02-03 removed.

### L02-23 — Dispatch tests depend on a fake ActionCtx with unused channels; one model-only test is misplaced
- **Severity:** low · **Category:** test-smell · **Effort:** S · **Risk:** none
- **Smell:** Misplaced test; test fixture noise.
- **Locations:** `src/tui/actions.rs:722-748` (LocalCtx), `1081-1092`; `35-42, 234`.
- **Evidence:**
  - `moving_the_picker_cursor_disarms_a_pending_delete` (1083-1092) never calls `dispatch`; it tests model methods only.
  - `LocalCtx` builds `ipc_tx` and a socket path that `dispatch` never reads. `dispatch` uses only `ctx.hits` (`half_page`, logs height) and `ctx.vol_tx`.
- **Verifier refutation of a sub-claim:** `toggling_a_scene_changes_what_the_rows_report` (1267-1307) **does** call `dispatch` three times. It is a legitimate dispatch test and stays.
- **Recommendation:**
  1. Move `moving_the_picker_cursor_disarms_a_pending_delete` to the model's scene-profile tests (L01 slice or `model.rs` tests).
  2. Change `dispatch(action, model, ctx)` to `dispatch(action, model, env: &DispatchEnv<'_>)` with `pub(super) struct DispatchEnv<'a> { hits: &'a Hitboxes, vol_tx: &'a mpsc::UnboundedSender<(String, u8)> }`. Keep the socket/config/ipc_tx context only for effects.
  3. Simplify `LocalCtx` accordingly.
- **Technique:** Move test; Introduce Parameter Object.
- **Target paths:** `src/tui/update/mod.rs`.
- **Depends on:** L02-05.
- **Verification:** `cargo test --lib tui::` (total test count unchanged).
- **Skills:** code-review-and-quality.
- **Verifier:** ADJUSTED. The second test was removed from the "misplaced" list.

### L02-24 — No architecture guard protects TUI-internal layering or the transport rule beyond obs::client
- **Severity:** low · **Category:** build-tooling · **Effort:** S · **Risk:** the guards match `use` statements only
- **Smell:** Missing fitness function.
- **Locations:** `tests/architecture_boundaries.rs:6-50, 204-266`; `src/tui/session.rs:1-34`.
- **Evidence:**
  - The only TUI rule is `cli_and_tui_remain_thin_clients_without_obs_client_imports` (6-20).
  - `grep -rln "tungstenite|process::Command|tokio::process" src/tui` returns nothing, so the rule holds today. All transport goes through `ipc::unix_client` in `tui/session.rs`.
  - Nothing prevents importing `obs::connection`/`obs::auth`/`tokio_tungstenite`, spawning processes, or crossing the new internal layers.
  - Note: `tests/architecture_boundaries.rs` and `tests/dependency_boundaries.rs` duplicate the parser helpers (`strip_comments`, `extract_imports`, ...). Add new rules to the existing file and do not create a third copy.
- **Recommendation:**
  1. (a) Rule: `src/tui` and `src/cli` must not import `tokio_tungstenite`, `obs::connection`, `obs::auth`, `obs::protocol`.
  2. (b) Rule: production source of `src/tui` must not contain `std::process::Command` or `tokio::process`. Use a text search on `production_source`, because inline paths slip past import matching.
  3. (c) After each split step:
     - `src/tui/input/**`, `src/tui/keymap.rs`, `src/tui/action.rs` must not import `tui::update`, `tui::gateway`, `tui::app`.
     - `src/tui/update/**` must not import `crossterm` or `ratatui`.
     - `src/tui/widgets/**` must not import `tui::gateway`, `tui::update`, `tui::input`.
     - `src/tui/gateway/**` must not import `tui::widgets`, `tui::input`, `tui::update`, `tui::app`.
     - `src/tui/completion.rs` must not import `tui::model`.
  4. Add a matcher self-test for each new rule, modelled on `thin_client_guard_catches_grouped_obs_client_imports` (22-41).
- **Technique:** Add architecture fitness tests.
- **Target paths:** `tests/architecture_boundaries.rs`.
- **Verification:** `cargo test --test architecture_boundaries`. Rules a/b must pass on `main` now; add each c rule in the commit that creates the layer.
- **Skills:** code-review-and-quality, rust-systems-contracts.
- **Verifier:** CONFIRMED. Added the helper-duplication note and the inline-path text check.

### L02-25 — Every tui module is `pub mod`, exposing controller internals as library API (verifier-added)
- **Severity:** low · **Category:** api-surface · **Effort:** S · **Risk:** none (crate-internal users only)
- **Smell:** Indecent Exposure.
- **Locations:** `src/tui/mod.rs:1-17`.
- **Evidence:**
  - All 17 modules are `pub mod`.
  - Integration tests use only `tui::{input, keymap, layout, model, mouse, spinner, theme, widgets}` (grep of `tests/`).
  - `cli/router.rs:346,353` uses `tui::app` (crate-internal).
  - `actions`, `anim`, `completion`, `daemon`, `event_applier`, `render`, `series`, `session` are used by no test and no code outside `src/tui`. Most of their items are already `pub(super)`.
  - A public module path makes every planned rename (`daemon` -> `gateway`, `actions` -> `update`) look like an API break.
- **Recommendation:**
  1. Change `actions`, `completion`, `daemon`, `event_applier`, `render`, `session` to `pub(crate) mod` (verify `series` and `anim` with grep first; widgets use `anim`, which is fine under `pub(crate)`).
  2. Change `app` to `pub(crate) mod`. `cli` is in the same crate.
  3. New modules from this plan (`update`, `gateway`, `hitboxes`, `mode`, `action`) start as `pub(crate)`, except where an integration test needs them (re-export through the 4.4 shims).
- **Technique:** Encapsulate Module (reduce visibility).
- **Target paths:** `src/tui/mod.rs`.
- **Verification:** `cargo build`; `cargo test --all-targets`; clippy `-D warnings` (may surface `dead_code` on now-private items; delete them).
- **Skills:** rust-systems-contracts, clean-code-guard.
- **Verifier:** verifier-added; evidence from the `grep -rhoE "obsctl_rs::tui::[a-z_]+" tests` output.

---

## 6. Strengths to preserve

1. The hard thin-client rule holds: `src/tui` has no `tokio_tungstenite`, no process spawning, no `obs::client`. A failed connect shows the "daemon unavailable" screen instead of auto-starting the daemon (`app.rs:248-254, 267-280`).
2. `dispatch()` separates deciding from doing. It is synchronous and socket-free, the match is exhaustive, and a test lists every variant (`actions.rs:226-233`). Keep exhaustiveness through the split: no wildcard arms.
3. `ActionOutcome`, `PaletteOutcome` and `Flow` replaced string/tuple control flow. Do not regress to `(bool, Option<String>)` or magic strings.
4. Which-key resolution and the rendered menu come from one table, with a duplicate-key test (`keymap.rs:1-7`).
5. `TerminalGuard` is RAII and created before each setup step (`app.rs:102-144`).
6. Volume is optimistic and trailing-edge debounced on its own task (`app.rs:239-246, 457-493`). This is the template for L02-02.
7. Mouse hit-testing reads Ratatui's actual offsets (`ListOffsets`). Modal views swallow clicks (`mouse.rs:58-77, 200-205`).
8. Completion candidates are guaranteed to parse (`every_offered_completion_parses`). The argument kind comes from the parser's alias table.
9. Destructive scene-profile actions need confirmation; keyboard and mouse both treat anything but `y` as no (`input.rs:208-227`, `mouse.rs:226-237`).
10. User-facing strings go through `rust_i18n::t!`, including ASCII variants via `model.symbol` (`actions.rs:508-519`).
11. Tests are named for behaviour and pin key precedence pairs.

---

## 7. Refuted findings appendix

| ID | Title | Reason |
|---|---|---|
| L02-23 (sub-claim) | `toggling_a_scene_changes_what_the_rows_report` is a model-only test | Refuted: it calls `dispatch` three times (`actions.rs:1286-1300`). The rest of L02-23 stands (adjusted). |
| L02-03 (severity) | "stale forwarder error flips the UI to daemon-unavailable while a healthy session delivers" as a high-severity persistent state | Refuted as persistent: `event_applier.rs:25` restores `connected_to_daemon = true` on the next state push. Finding kept at medium for duplicated delivery and the task leak. |

No whole finding was refuted.
