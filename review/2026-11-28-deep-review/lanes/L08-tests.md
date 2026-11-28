# L08-tests: test tree, test support, and #[cfg(test)] modules

## 1. Header

- Lane: L08-tests
- Scope: `tests/*.rs`, `tests/support/*`, and the `#[cfg(test)]` modules inside the largest `src/` files (`tui/model.rs`, `ipc/protocol.rs`, `server/state_store.rs`, `server/command_executor.rs`, `config/schema.rs`, `ipc/socket_path.rs`, `tui/input.rs`, `support/fs.rs`).
- Date: 2026-11-28
- Repo state: `main` at `89a1e92` (clean).
- Mode: read-only review. No code edited. No cargo run. All claims re-checked by the verifier with `sed`, `grep`, and `diff` against the current tree.
- Skills applied:
  - `testing-strategies`: test placement, characterization before refactor, mocking matrix, flaky-test anti-patterns (hardcoded sleeps), mutation-style proof.
  - `refactoring-guru`: name the smell, pin behavior first (characterization / golden master), smallest technique, one ownership move per step, stop condition.
  - `clean-code-guard` (review mode): DRY of knowledge, fake success, false safety comments, test logic in production.
  - `code-perfection`: smell gate on fixture APIs (Long Parameter List, Flag Argument, Data Clump, Primitive Obsession, Duplicate Code). Its Scala/worxbend-style part does not apply (Rust repo).
  - `code-review-and-quality`: "does the refactor reduce complexity or only relocate it" applied to the prior rounds.
- Skills that did not apply to this lane: `frontend-dev-guidelines` (React/MUI stack only), `security-best-practices` (Python/JS/Go only), `performance-engineering` (no load/SLO work in scope), `architecture-review` (needs the Ontoly CLI, absent). Transferable parts used: the dependency-direction rules from `architecture` feed L08-10.

## 2. Summary

Severity counts after verification: high 8, medium 13, low 9. Refuted 0. Adjusted 9.

1. The test daemon is wired by hand 7 times in `tests/server_integration.rs` and diverges from `server::daemon::run` (no config seeding). Tests already carry a workaround for the divergence (L08-01, high).
2. Two god test files: `tests/server_integration.rs` (2759 lines, 8 features) and `tests/tui_widget_rendering.rs` (2736 lines, 17 widget sections plus misplaced mouse tests) (L08-02, L08-03, high).
3. The architecture guard scanner is copied byte for byte across two files (183 identical lines, proven by `diff`), plus a third naive guard inside `server_integration.rs` (L08-08, high).
4. The guard scanner has real blind spots (grouped sibling imports, aliases, `super::` paths, inline paths, non-`mod tests` cfg(test) items) and covers only 3 dependency edges while 3 inverted edges exist unguarded today (L08-09, L08-10, high).
5. No characterization exists for 7 of 23 IPC commands (`set_profile`, `set_scene_collection`, `unmute`, `toggle_mute`, `set_volume`, `reconnect_obs`, `shutdown_server`) and for 12 public `TuiModel` fns. Both are prerequisites for the production splits other lanes propose (L08-19, L08-20, high).
6. Sleep-based readiness and timing windows remain in IPC and server tests, against CLAUDE.md (L08-11, L08-12, medium).
7. Fake OBS answers any unknown request with success + `null`, and its fixture data is a mystery guest (L08-14, medium).
8. CLI tests use hand-written daemon payloads that already differ from the real reply (`listed` missing) (L08-16, medium).
9. An integration test calls `unsafe { std::env::set_var }` under a false "single-threaded" safety comment and duplicates a safe unit test (L08-18, medium).
10. Several tautological assertions cannot fail (L08-07, medium).

## 3. Prior refactor assessment

Verified with `git show --stat`:

- `b011b90` ("split oversized modules") touched tests only to follow production renames: `tests/tui_widget_rendering.rs` +81, `tests/server_integration.rs` 26 lines, `tests/obs_client_integration.rs` 14 lines. Neither god test file was split.
- `2e30b98` (Sonar smells) did the most test work:
  - Split `tests/support/fake_obs_server.rs` handler into `run_handshake` / `serve_requests` / `handle_incoming` / `build_response` (418 lines changed). It cut cognitive complexity but kept the 7-parameter `handle_connection` and the bounded request channel.
  - Applied the identical 48-line edit to both `tests/architecture_boundaries.rs` and `tests/dependency_boundaries.rs`. That is the Shotgun Surgery this lane reports in L08-08: the round extracted helpers inside two copies instead of consolidating them.
  - Added `support::fs::set_permissions_for_test` as `#[cfg(test)] pub(crate)`, so integration tests cannot use it; `tests/config_compatibility.rs:4-12` still hand-rolls the same code.
- `96a1236` ("single write path") kept `StateStore::seed_for_tests` as unconditional `pub` API, a second write path.
- `c516762`, `26c7d26`, `d10cb6f`, `64156bb`, `1d71ff0`: little or no test restructuring (`64156bb` added more lines to `tui_widget_rendering.rs`).

Verdict: the earlier rounds relocated test code but drew no boundaries in the test tree. The daemon composition is still copied 7 times, both god files are intact, and the MEMORY.md learning about inline paths escaping the guards was never acted on.

## 4. Proposed module split for this scope

### Before

```
tests/
  architecture_boundaries.rs      285  (scanner copy #1 + 1 rule + 1 self-test)
  dependency_boundaries.rs        361  (scanner copy #2 + 2 rules + 1 self-test)
  server_integration.rs          2759  (7 daemon harnesses, ~40 helpers, 8 feature areas, naive guard)
  tui_widget_rendering.rs        2736  (17 widget sections + 3 mouse tests + fixtures mid-file)
  cli_integration.rs              877
  obs_client_integration.rs       613
  ipc_integration.rs              296
  tui_session.rs                  206  (actually event_applier tests)
  config_compatibility.rs         119
  support/
    fake_obs_server.rs            639
    config_roundtrip.cr
  fixtures/config/shared.yml
src/ (test infra inside production files)
  support/validation.rs:18-60     test_env_lock, mod test_env
  support/fs.rs:325-330           set_permissions_for_test
  config/schema.rs:1006-1051      mod loader_tests (tests config::loader)
  server/state_store.rs:180-184   pub seed_for_tests
```

### After

```
tests/
  support/
    mod.rs                        `pub mod` lines only
    fake_obs_server/
      mod.rs                      FakeObsHandle, SilentObsHandle, spawn_fake_obs(FakeObsAuth), spawn_silent_obs,
                                  non-blocking request recorder + wait_for_request
      prepared_response.rs        PreparedResponse, ResponseGate
      frames.rs                   opcodes, hello/identified/event/response frame builders, handshake, ConnectionCtx
      world.rs                    default_obs_world(), DEFAULT_SCENES, DEFAULT_INPUTS, KNOWN_REQUEST_TYPES
    obs.rs                        fake_obs_config(port, timeout), ConnectedObs, connect_to()
    daemon.rs                     TestDaemon builder + TestDaemonHandle { socket_path, state, hub, shutdown, client() }
    ipc.rs                        cmd, extract_response, send_ok, next_event_with_timeout, expect_obs_event,
                                  next_state_event_matching, drain_logs_until_marker, publish_log_marker, PipelinedClient
    fake_ipc_daemon.rs            FakeIpcReply, RecordedCommands, serve(), spawn_on_thread() (shutdown on drop)
    snapshots.rs                  scene(), input(), connected_snapshot(), with_profiles(), visible_scenes(), scene_hidden()
    render.rs                     term, render_to_string, render_terminal, buf_string, row_foregrounds,
                                  row_containing, block_top_row, draw_splash(Appearance)
    tui_models.rs                 model_connected, model_daemon_disconnected, obs_disconnected_with_error,
                                  connected_with_empty_lists, model_streaming, healthy_stats, model_with_scene_profiles,
                                  model_with_a_stale_scene_profile, editing_scene_profile, select_scene_profile_row
    fs.rs                         private_tempdir()
    config_roundtrip.cr           unchanged
  architecture_boundaries/        (merges both guard files; target name architecture_boundaries kept)
    main.rs
    scanner.rs
    rules.rs                      Rule table + KNOWN_VIOLATIONS ratchet
    scanner_self_tests.rs
  server_integration/             (target name kept)
    main.rs
    commands_offline.rs
    commands_obs.rs
    commands_characterization.rs  NEW (L08-19)
    golden_daemon_responses.rs    NEW (L08-16)
    config_reload.rs
    event_routing.rs
    supervisor_lifecycle.rs
    scene_profiles/commands.rs
    scene_profiles/end_to_end.rs
    command_lanes.rs
    tui_session_e2e.rs            NEW (L08-24)
  tui_widget_rendering/           (target name kept)
    main.rs
    background.rs header.rs live_bar.rs status.rs connection.rs scenes.rs audio.rs name_lists.rs
    logs.rs command_palette.rs splash.rs settings.rs which_key.rs stats.rs scene_profile.rs dashboard.rs
    hit_testing.rs                the 3 mouse tests
    state_matrix.rs               NEW (L08-06)
  tui_event_applier.rs            renamed from tui_session.rs
  cli_integration.rs              kept; payloads from blessed fixtures
  ipc_integration.rs              kept; uses support::fake_ipc_daemon, no sleeps
  obs_client_integration.rs       kept; #[tokio::test], session-returning helpers
  config_compatibility.rs         kept; support::fs::private_tempdir
  fixtures/config/shared.yml      unchanged
  fixtures/ipc/responses/*.json   NEW, generated from the server path only
  fixtures/tui/*.txt              NEW (optional golden master)
src/
  lib.rs                          + `#[cfg(test)] pub(crate) mod test_support;`
  test_support/{mod,env,fs}.rs    moved from support/validation.rs and support/fs.rs
  config/loader.rs                absorbs schema.rs loader_tests
  server/daemon.rs                + pub fn assemble(...) -> DaemonParts (coordinate with server lane)
```

Coherence notes from the verifier:

- Cargo auto-discovers `tests/<name>/main.rs` as test target `<name>`, and does not treat `tests/support/` as a target (no `main.rs` there). Every target includes support with `#[path = "../support/mod.rs"] #[allow(dead_code)] mod support;` (flat files: `#[path = "support/mod.rs"]`). This replaces the inline `mod support { #[allow(dead_code)] pub mod fake_obs_server; }` block that CLAUDE.md documents, so CLAUDE.md "Commands" paragraph must be updated in the same PR.
- No dependency-rule conflict: `tests/` is outside the `src/` guards. `server::daemon::assemble` is reachable because `server` is already a public module. The only new production surface is `assemble` (L08-01) and optionally `tui::render` visibility (L08-05, adjusted to prefer an in-crate test).
- The `test-util` self-dev-dependency in L08-22 is a fallback only; prefer deleting `seed_for_tests` once `assemble` accepts a seed.

### Move table

| Item | From | To |
|---|---|---|
| shared scanner fns (`rust_files` … `is_ident_char`, `relative_path`) | `tests/architecture_boundaries.rs:53-285` (and copy at `tests/dependency_boundaries.rs:97-361`) | `tests/architecture_boundaries/scanner.rs` |
| `cli_and_tui_remain_thin_clients_without_obs_client_imports` | `tests/architecture_boundaries.rs:6-20` | `tests/architecture_boundaries/rules.rs` |
| `ipc_modules_do_not_import_obs_implementation_modules`, `domain_does_not_import_ipc_protocol_or_obs_client_types` | `tests/dependency_boundaries.rs:6-38` | `tests/architecture_boundaries/rules.rs` |
| `thin_client_guard_catches_grouped_obs_client_imports`, `import_matchers_catch_direct_and_grouped_boundary_violations` | both guard files | `tests/architecture_boundaries/scanner_self_tests.rs` |
| `ipc_protocol_cli_and_tui_do_not_import_obs_client` + 2 helpers | `tests/server_integration.rs:41-68` | delete |
| 7 daemon harnesses (`start_test_server_with_config`, `start_test_server`, `start_test_server_with_obs_client`, `spawn_server_with_obs_client`, `start_test_server_with_obs_supervisor`, plus the copies in `socket_file_exists_while_server_runs` 986-1026 and `server_handles_multiple_sequential_clients` 1029-1070, and `HoldableObsDaemon::start`) | `tests/server_integration.rs:70-255, 985-1070, 2545-2600` | `tests/support/daemon.rs` |
| `cmd`, `extract_response`, `send_ok`, `next_event_with_timeout`, `expect_obs_event`, `next_state_event_matching`, `drain_logs_until_marker`, `publish_log_marker`, `wait_for_obs_connected` | `tests/server_integration.rs:257-390, 1289` | `tests/support/ipc.rs` |
| `scene_hidden`, `visible_scenes` | `tests/server_integration.rs:1297, 2084` | `tests/support/snapshots.rs` |
| `term`, `buf_string`, row helpers | `tests/tui_widget_rendering.rs:18-21` and helpers | `tests/support/render.rs` |
| `snap_connected`, `snap_disconnected_with_error`, `log_entry`, `model_*` builders | `tests/tui_widget_rendering.rs:22-130, 1858-1897, 2137-2194, 2595-2617` | `tests/support/tui_models.rs` |
| `FakeIpcReply`, `RecordedCommands`, dispatcher thread | `tests/cli_integration.rs:269-386` | `tests/support/fake_ipc_daemon.rs` |
| `echo_handler` / server spawn | `tests/ipc_integration.rs:21-35` | `tests/support/fake_ipc_daemon.rs` (call `serve`) |
| `private_tempdir` | `tests/config_compatibility.rs:4-12` | `tests/support/fs.rs` |
| `PreparedResponse`, `ResponseGate` | `tests/support/fake_obs_server.rs:~60-120` | `tests/support/fake_obs_server/prepared_response.rs` |
| opcodes, frame builders, `run_handshake`, `auth_accepted` | `tests/support/fake_obs_server.rs:~300-560` | `tests/support/fake_obs_server/frames.rs` |
| `default_response` | `tests/support/fake_obs_server.rs:590-639` | `tests/support/fake_obs_server/world.rs` as `default_obs_world` |
| `test_env_lock`, `mod test_env` | `src/support/validation.rs:18-60` | `src/test_support/env.rs` |
| `set_permissions_for_test` | `src/support/fs.rs:325-330` | `src/test_support/fs.rs` |
| `mod loader_tests` | `src/config/schema.rs:1006-1051` | `mod tests` in `src/config/loader.rs` |

### Migration order (each step green and test-list-invariant)

1. Cheap independent fixes: L08-18, L08-29, L08-07.
2. Fake OBS hardening: L08-13, L08-14, L08-15, then L08-12.
3. Harness: L08-01 (assemble + TestDaemon), then L08-11, L08-27.
4. Characterization, before any other lane splits `command_executor.rs`, `tui/model.rs`, widgets, `ipc/protocol.rs`: L08-19, L08-20, L08-06, L08-16, L08-24.
5. File splits: L08-04 then L08-03; L08-02 then L08-26; L08-17, L08-25, L08-30, L08-23.
6. Guards: L08-08, then L08-09, then L08-10. After that, every other lane's module move updates `rules.rs` / `KNOWN_VIOLATIONS` in the same PR.
7. L08-21 and L08-22 alongside the production split of each file.

Standard check after every step:

```sh
cargo test --test <target> -- --list | sed 's/.*:://' | sort > after.txt && diff before.txt after.txt
cargo fmt --check && cargo clippy --all-targets --all-features -- -D warnings && cargo test --all-targets --all-features
```

## 5. Findings

Ordered by severity. Effort: S under half a day, M one to two days.

---

### L08-01 Seven hand-copied daemon composition roots, diverging from `server::daemon::run`

- Severity: high. Category: duplication. Effort: M. Risk: medium.
- Smell: Duplicate Code, Shotgun Surgery, divergent test harness.
- Technique: Extract Function (production `assemble`), Introduce Parameter Object / Builder (`TestDaemon`).
- Locations: `tests/server_integration.rs:70-108`, `110-144`, `146-202`, `210-255`, `985-1026`, `1028-1070`, `2545-2600` (HoldableObsDaemon setup); `src/server/daemon.rs:48-115`; workaround at `tests/server_integration.rs:1867-1869`.
- Evidence: every helper repeats hub + `StateStore` + obs handle + `AtomicBool` + `Config` + `ClientRegistry` + reconnect mpsc + shutdown watch + `CommandExecutor::new(CommandExecutorConfig { 10 fields })` + `IpcServer::bind_with_registry` + `ExecutorLanes::new`. Production seeds the store first:
  ```rust
  // src/server/daemon.rs:58-60
  state.merge_config(&ConfigProjection::from_config(&config)).await;
  ```
  No test helper does. `start_test_server_with_config` uses `Config::default()` even when a `config_path` is given (`:79-82`). The test at `:1867-1869` must send `reload_config` first: "The test daemon starts holding a default config and only learns what is in the file when something reads it". Production never behaves like that.
- Impact: a new `CommandExecutorConfig` field means 6+ test edits. Tests pass against wiring the daemon does not use, breaking the CLAUDE.md rule "fixtures come from the real server path".
- Recommendation:
  1. Coordinate with the server lane. In `src/server/daemon.rs`, extract lines 48-115 into `pub struct DaemonParts { hub, state, executor_lanes, supervisor, shutdown_tx, shutdown_rx, registry, socket_path }` and `pub fn assemble(config: Config, config_path: Option<PathBuf>, socket_path: PathBuf, seed: Option<ObsSnapshot>) -> DaemonParts` (async if `merge_config` stays async). `run()` keeps config loading, socket prepare, bind, signals, shutdown, and calls `assemble`.
  2. Create `tests/support/daemon.rs`: `TestDaemon::builder(dir).config(cfg).config_path(p).obs_client(c).seed(snapshot).with_supervisor().start().await -> TestDaemonHandle`. It calls `assemble`, binds `IpcServer`, spawns `run`, and spawns the supervisor only when asked.
  3. Replace the 7 helpers one at a time; run `cargo test --test server_integration` after each.
  4. Separate commit: delete the `reload_config` workaround at `:1867-1869` once seeding is in place.
  5. Fallback if no production change is allowed: one builder that reproduces the wiring once and calls `state.merge_config(&ConfigProjection::from_config(&cfg))` like `daemon.rs:58`.
- Target paths: `src/server/daemon.rs`, `tests/support/daemon.rs`, `tests/server_integration/main.rs`.
- Depends on: none.
- Verification: test list identical before/after; `cargo test --test server_integration` green; `grep -rc 'CommandExecutor::new' tests/` is 0 outside `tests/support/daemon.rs` (or 0 when `assemble` is used).
- Risk detail: seeding changes start state for tests that relied on an empty projection (e.g. `scene_hidden` baselines). Treat any diff as a characterization finding, not something to patch away.
- Skills: refactoring-guru, testing-strategies, clean-code-guard.
- Verifier: CONFIRMED. Seeding difference and workaround comment verified verbatim.

---

### L08-02 `server_integration.rs` is a 2759-line god test file

- Severity: high. Category: god-file. Effort: M. Risk: low.
- Smell: Large Class (test file), Divergent Change. Technique: Extract Module, Move Function.
- Location: `tests/server_integration.rs:1-2759`.
- Evidence: one binary holds an architecture guard (41-68), offline commands (393-449, 927-1070), OBS-backed commands (451-521, 2359-2479), supervisor event routing (537-924), config reload (1072-1228), scene-profile commands (1236-1963), scene-profile end-to-end (1979-2357), supervisor shutdown (2482-2524), command-lane concurrency (2528-2759). Fixtures sit between tests: `VALID_TEST_CONFIG_YAML` 1072, `SCENE_PROFILE_CONFIG_YAML` 1236, `SceneProfileWorld` 2014, `HoldableObsDaemon` 2535.
- Impact: every server feature touches this file; helpers are found only by scrolling; blocks parallel work.
- Recommendation:
  1. Do L08-01 and L08-11 first.
  2. Create `tests/server_integration/main.rs` with only the support include and `mod` lines. `cargo test --test server_integration` keeps working.
  3. Move items verbatim, one file per commit:
     - `commands_offline.rs`: `ping_returns_pong`, `get_server_status_returns_fields`, `get_obs_status_when_disconnected`, `set_scene_returns_obs_unavailable_when_disconnected`, `unknown_command_returns_error`, `validate_config_succeeds_with_default_config`, `get_snapshot_returns_state_fields`, `mute_target_missing_returns_obs_unavailable_without_obs`, `socket_file_exists_while_server_runs`, `server_handles_multiple_sequential_clients`.
     - `commands_obs.rs`: `obs_command_timeout_returns_request_timeout_ipc_code_and_exit_4`, the 4 `toggle_*` tests, `start_obs_connected_server`.
     - `event_routing.rs`: `a_scene_change_during_a_refresh_is_not_left_reverted`, `obs_supervisor_publishes_obs_events_only_to_events_subscribers`, `assert_logs_*`.
     - `supervisor_lifecycle.rs`: `shutdown_ends_the_supervisor_while_a_connection_attempt_is_stalled`.
     - `config_reload.rs`: `VALID_TEST_CONFIG_YAML`, the 3 `reload_config_*` tests.
     - `scene_profiles/commands.rs`: `SCENE_PROFILE_CONFIG_YAML`, `start_scene_profile_server`, `read_config_from_disk`, the tests at 1309-1963.
     - `scene_profiles/end_to_end.rs`: `END_TO_END_SCENES`, `end_to_end_config_yaml`, `SceneProfileWorld`, `start_end_to_end_world`, `await_*`, `create_and_activate`, the 4 tests at 2155-2357.
     - `command_lanes.rs`: `HoldableObsDaemon`, `PipelinedClient`, the 2 tests at 2637-2759.
  4. Shared helpers to `tests/support/ipc.rs` (see move table).
  5. Delete the guard at 41-68 (L08-08).
- Target paths: as listed above plus `tests/support/ipc.rs`.
- Depends on: L08-01, L08-11.
- Verification: after each move, `cargo test --test server_integration` plus test-list diff (empty except the deleted `ipc_protocol_cli_and_tui_do_not_import_obs_client`), then clippy with `-D warnings`. Keep `#[allow(dead_code)]` on the support include.
- Skills: refactoring-guru, testing-strategies.
- Verifier: CONFIRMED. Line ranges adjusted to actual fn starts (393, 451, 537, 1979, 2482, 2637).

---

### L08-03 `tui_widget_rendering.rs` is a 2736-line god test file that also holds mouse tests

- Severity: high. Category: god-file. Effort: M. Risk: low.
- Smell: Large Class, Divergent Change, misplaced tests. Technique: Extract Module, Move Function.
- Locations: `tests/tui_widget_rendering.rs:1-2736`; mouse tests `clicks_map_to_the_rows_ratatui_actually_drew` (2066), `clicking_a_row_in_the_scene_profile_editor_moves_its_cursor` (2507), `clicking_during_the_naming_stage_does_nothing` (2561); scenes test filed under scene profiles `the_scenes_panel_title_reads_as_shown_out_of_total` (2722); empty header `// ── small terminal edge case ──` (1707) directly above `// ── which-key overlay ──` (1709).
- Impact: per-widget coverage matrix required by CLAUDE.md (connected/disconnected/empty/error) cannot be audited.
- Recommendation:
  1. Do L08-04 first.
  2. Create `tests/support/render.rs` and `tests/support/tui_models.rs` (contents in the move table).
  3. Convert to `tests/tui_widget_rendering/main.rs` and move sections verbatim: `background.rs` (131-149), `header.rs` (151-189), `live_bar.rs` (191-317), `status.rs` (319-534), `connection.rs` (536-583), `scenes.rs` (585-945 plus 2721-2736), `audio.rs` (947-1140), `name_lists.rs` (1142-1209), `dashboard.rs` (1211-1246, 1600-1660, 1831-1854, 2020-2053), `logs.rs` (1248-1322), `command_palette.rs` (1324-1423), `splash.rs` (1425-1598), `settings.rs` (1662-1705), `which_key.rs` (1709-1829), `stats.rs` (1856-2018), `scene_profile.rs` (2132-2502, 2591-2715), `hit_testing.rs` (2065-2130, 2504-2589). Re-check section boundaries against the comment headers before each move.
  4. Delete the empty header at 1707.
- Target paths: `tests/tui_widget_rendering/*.rs`, `tests/support/render.rs`, `tests/support/tui_models.rs`.
- Depends on: L08-04.
- Verification: identical `--list` output; `cargo test --test tui_widget_rendering`; clippy.
- Skills: refactoring-guru, testing-strategies.
- Verifier: CONFIRMED.

---

### L08-08 Architecture guard scanner duplicated byte for byte, plus a third naive guard

- Severity: high. Category: duplication. Effort: S. Risk: low.
- Smell: Duplicate Code, Shotgun Surgery. Technique: Extract Module, consolidate duplicates.
- Locations: `tests/architecture_boundaries.rs:53-235`, `tests/dependency_boundaries.rs:97-279`, `tests/server_integration.rs:41-68`.
- Evidence: `diff <(sed -n 53,235p tests/architecture_boundaries.rs) <(sed -n 97,279p tests/dependency_boundaries.rs)` is empty (183 identical lines). The matcher fns after that (`imports_crate_nested_module`, `imports_package_nested_module`, `imports_bare_nested_module`, `is_keyword_at`) are also duplicated. `2e30b98` made the same 48-line edit in both. The third guard does `assert!(!source.contains("obs::client"))` on raw source including comments.
- Impact: rule fixes must be made twice and can drift; the naive copy false-positives on doc comments and enforces a different policy.
- Recommendation:
  1. Create `tests/architecture_boundaries/main.rs` (keep this target name; merge `dependency_boundaries` into it) with `scanner.rs` (shared fns moved verbatim from `architecture_boundaries.rs:53-285`), `rules.rs` (the 3 rule tests), `scanner_self_tests.rs` (the 2 matcher self-tests).
  2. Delete `tests/dependency_boundaries.rs`.
  3. Delete `tests/server_integration.rs:41-68`; its `src/ipc/protocol.rs` check is covered by `ipc_modules_do_not_import_obs_implementation_modules` and its cli/tui check by `cli_and_tui_remain_thin_clients_without_obs_client_imports`.
  4. Update CLAUDE.md "Enforced boundaries" to name the single target.
- Target paths: `tests/architecture_boundaries/{main,scanner,rules,scanner_self_tests}.rs`, `CLAUDE.md`.
- Verification: `cargo test --test architecture_boundaries` runs 5 tests. Seed a temporary `use crate::obs::client::ObsClient;` into `src/tui/app.rs`, confirm failure, revert.
- Skills: refactoring-guru, clean-code-guard.
- Verifier: CONFIRMED (diff executed).

---

### L08-09 Boundary scanner blind spots

- Severity: high. Category: test-smell. Effort: M. Risk: medium.
- Smell: fragile hand parser. Technique: Substitute Algorithm.
- Locations: `tests/architecture_boundaries.rs:115-154` (`strip_cfg_test_modules`), `204-267` (extract/normalize/matchers); same in `tests/dependency_boundaries.rs`; examples `src/config/schema.rs:1006`, `src/tui/daemon.rs:192`, `src/server/command_args.rs:25`, `src/cli/router.rs:209,284,292,346,353`, `src/tui/actions.rs:725`.
- Evidence (traced against the predicates at 243-251):
  - `use crate::obs::{state, client::ObsClient};` normalizes to `crate::obs::{state,client::ObsClient}`. No predicate matches: no prefix `crate::obs::{client::`, and the `contains` checks look for `,obs::client::`, not `,client::`.
  - `use crate::obs::{client};` and `use crate::obs::client as c;` (normalizes to `crate::obs::clientasc` because `normalize_import` strips all whitespace, 226-234): missed by the `==`/`::` predicates.
  - `use super::super::obs::client::X`: missed.
  - Inline paths are never scanned. Production examples exist: `src/cli/router.rs:209` `crate::config::loader::load_with_warnings`, `src/tui/actions.rs:725` `crate::ipc::protocol::ServerMessage`. CLAUDE.md already admits this gap.
  - `strip_cfg_test_modules` only strips `#[cfg(test)]` followed by `mod tests` (125). `#[cfg(test)] mod loader_tests` (schema.rs:1006) and `#[cfg(test)] fn` items (tui/daemon.rs:192, command_args.rs:25) count as production.
- Impact: the thin-client hard rule can be broken by an alias or sibling-group import; extending rules (L08-10) inherits the holes.
- Recommendation:
  1. Add `syn = { version = "2", features = ["full", "visit"] }` to `[dev-dependencies]` (syn 2 is already in `Cargo.lock` via derive crates; verify with `cargo tree -i syn`).
  2. In `scanner.rs`: `syn::parse_file` each file; skip any item whose attrs contain `cfg(test)`; walk `ItemUse` trees recursively (expand groups, `self`, record renames by original path, resolve `super::` from the file's module path under `src/`); use `syn::visit::Visit::visit_path` to collect multi-segment paths starting with `crate`, `obsctl_rs`, `super`.
  3. Expose `fn references(file) -> Vec<(String /*module path*/, usize /*line*/)>` (line numbers need `proc-macro2` `span-locations`; if not available, report the item name instead).
  4. Write self-tests first (red on the current scanner): grouped sibling, single-item group, alias, `super::super`, inline path in an expression, `#[cfg(test)] mod loader_tests` ignored, `#[cfg(test)] fn` ignored, `use` inside a string literal ignored.
  5. Fallback if syn is rejected: recursive use-tree expander plus a path tokenizer over comment- and string-stripped source; same self-tests.
- Target paths: `tests/architecture_boundaries/scanner.rs`, `tests/architecture_boundaries/scanner_self_tests.rs`, `Cargo.toml`.
- Depends on: L08-08.
- Verification: new self-tests red before, green after; `cargo test --test architecture_boundaries` green on current src for the existing 3 rules.
- Skills: testing-strategies, clean-code-guard.
- Verifier: ADJUSTED. Removed the reviewer's `src/tui/event_applier.rs:113` example (it sits inside `#[cfg(test)]` at line 75, so it is not a production inline path); replaced with `src/tui/actions.rs:725`. Added the span-locations caveat.

---

### L08-10 Boundary rules cover 3 edges; inverted dependencies exist unguarded

- Severity: high. Category: boundary-violation. Effort: M. Risk: medium.
- Smell: missing guard, Inappropriate Intimacy across layers. Technique: rule table + ratchet allowlist.
- Locations: `src/ipc/unix_server.rs:20` `use crate::server::client_registry::ClientRegistry;`; `src/config/loader.rs:5` `use crate::ipc::socket_path::resolve_server_socket_path;`; `src/tui/widgets/connection.rs:11` `use crate::service::systemd_user_service::SYSTEMCTL_ENABLE_HINT;`; rules at `tests/architecture_boundaries.rs:6-20`, `tests/dependency_boundaries.rs:6-38`.
- Evidence (verifier grep of current src): those 3 are the only cross-layer imports of their kind. `src/domain` imports only `crate::support` (mentions of `crate::ipc::protocol` at `errors.rs:82` and `parser.rs:79` are doc comments). `src/support`, `src/obs` (no ipc/server/tui/cli), `src/server` (no tui/cli) are clean. `src/cli` imports `server::{daemon, options::ServerOptions}` only (`router.rs:16`). `tokio_tungstenite` appears only in `src/obs/client.rs` and `src/obs/connection.rs`. `src/ipc/protocol.rs:909` imports `obs::state` inside its test module (stripped).
- Impact: other lanes' DDD restructure (moving `ClientRegistry`, splitting protocol) has no automated ratchet.
- Recommendation:
  1. In `rules.rs`: `struct Rule { scope: &'static str, forbidden: &'static [&'static str], reason: &'static str }`.
  2. Rules passing today: domain forbids `crate::{ipc,server,obs,tui,cli,config,service,runtime,localization}` and crates `tokio`, `ratatui`, `crossterm`, `tokio_tungstenite` (check `domain` for any `tokio` use first; drop that crate from the list if present); support forbids every `crate::` module except `support`; obs forbids `crate::{ipc,server,tui,cli}`; server forbids `crate::{tui,cli}`; tui and cli forbid `crate::obs::{client,connection,requests,auth}` and `tokio_tungstenite`; `tokio_tungstenite` allowed only in `src/obs/{client,connection}.rs`; cli → `crate::server` allowed only for `server::{daemon,options}`.
  3. Rules with ratchet: ipc forbids `crate::{server,obs,tui,cli,config}`; config forbids `crate::{ipc,server,tui,cli,obs}`; tui forbids `crate::{server,service}`.
  4. `const KNOWN_VIOLATIONS: &[(&str, &str, &str)]` with exactly the 3 entries above and the owning finding id from the lane that fixes each. Fail on any unlisted violation and on any listed entry that no longer occurs.
  5. Other lanes add a rule row in the same PR that adds a module. Document in CLAUDE.md "Enforced boundaries".
- Target paths: `tests/architecture_boundaries/rules.rs`, `CLAUDE.md`.
- Depends on: L08-09 (L08-08 transitively). The rules can ship on the current scanner if L08-09 is delayed, but they inherit its blind spots.
- Verification: passes with exactly 3 allowlisted entries; deleting one entry fails naming file and path; a fake `use crate::server::state_store::StateStore;` in `src/tui/app.rs` fails.
- Skills: testing-strategies, refactoring-guru, architecture (transferable).
- Verifier: CONFIRMED. All 3 edges and the "passes today" claims verified by grep.

---

### L08-19 `command_executor.rs` lacks characterization for 7 of 23 IPC commands

- Severity: high. Category: test-smell. Effort: M. Risk: low.
- Smell: missing characterization tests (prerequisite for a Large Class split). Technique: Characterization test.
- Locations: `src/server/command_executor.rs:1-1054` production, `1055-1117` tests (2 unit tests); `src/ipc/protocol.rs:149-296` (`COMMANDS`); `tests/server_integration.rs`.
- Evidence: `grep -c` across `server_integration.rs`, `ipc_integration.rs`, `cli_integration.rs`: `set_profile` 0, `set_scene_collection` 0, `"unmute"` 0, `toggle_mute` 0, `set_volume` 0, `reconnect_obs` 0, `shutdown_server` 0. `mute` is covered only on the OBS-unavailable path (972-983); `get_obs_status` only disconnected (423-434).
- Impact: a command_executor split can silently change reply messages, OBS request payloads, error codes, or the `allow_remote_shutdown` policy.
- Recommendation: before any executor split, add `tests/server_integration/commands_characterization.rs` using TestDaemon + fake OBS + `wait_for_request`. One test per command asserting: (a) the exact IPC reply (message, ok/error code); (b) the recorded OBS request type and data (e.g. `set_volume` → `SetInputVolume { inputName, inputVolumeMul }`, `toggle_mute` → `ToggleInputMute`, `set_profile` → `SetCurrentProfile { profileName }`, `set_scene_collection` → `SetCurrentSceneCollection`); (c) the snapshot change when the command mutates state. Also: alias resolution with a config that defines aliases; unknown-target errors; `reconnect_obs` (fake OBS sees a second handshake); `shutdown_server` with `allow_remote_shutdown` false (error code per README) and true (reply, then server task ends); `get_obs_status` connected. Pin current behavior even where odd; file oddities separately.
- Target paths: `tests/server_integration/commands_characterization.rs`.
- Depends on: L08-01, L08-12 (`wait_for_request`).
- Verification: green on current main before refactor; rerun `cargo test --test server_integration commands_characterization` after each extraction.
- Risk detail: shutdown true-path ends the daemon; use an isolated TestDaemon per test.
- Skills: testing-strategies, refactoring-guru.
- Verifier: CONFIRMED (grep counts reproduced).

---

### L08-20 TuiModel unit tests reach private fields via struct literals; public fns lack direct tests

- Severity: high. Category: test-smell. Effort: M. Risk: low.
- Smell: Inappropriate Intimacy (tests and private fields), missing characterization. Technique: construct via public API, Characterization test.
- Locations: `src/tui/model.rs:1876-1899` (`model_with_scenes`, `model_with_audio`), test module `1704-2948`, `pub fn set_snapshot` at `816`, `pub fn backspace` at `180`.
- Evidence: `TuiModel { snapshot: Some(ObsSnapshot { .. }), focus: FocusPanel::Audio, ..Default::default() }` touches the private `snapshot` field. Verifier grep of the test module (1704-end) finds no call of: `backspace`, `cycle_next`, `cycle_prev`, `focused_audio`, `focused_scene`, `from_stats`, `message_key`, `nav_up`, `panel_len`, `preview_theme`, `rich_ui`, `scene_profile_names`. Note `backspace` at 180 is a `TextField` method used as a fn pointer (`src/tui/actions.rs:560` `model.scene_profile_edit_name(TextField::backspace)`), so plain-call grep undercounts its use; it still has no direct test.
- Impact: struct-literal tests break at every move when the TUI lane splits `model.rs`; untested fns can change silently.
- Recommendation (before the model.rs split):
  1. Replace literal construction with `let mut m = TuiModel::default(); m.set_snapshot(ObsSnapshot { .. }); m.focus = ..; m.clamp_cursors();`.
  2. Add direct tests for the 12 fns: `nav_up` at 0 and at len, `cycle_next`/`cycle_prev` wrap, `TextField::backspace` on empty and on multibyte text, `panel_len` per `FocusPanel`, `focused_scene`/`focused_audio` with no snapshot, `preview_theme` leaves the saved theme, `rich_ui` truth table (`advanced_ui` × `show_icons`), `message_key`, `from_stats`, `scene_profile_names` order.
  3. Group the test module by the clusters the production split will use (scenes/cursors, audio/volume, palette, logs, stats, scene_profile_editor, settings) so each group moves with its code.
- Target paths: `src/tui/model.rs`.
- Verification: `cargo test --lib tui::model` green, count up by at least 12; `grep -n 'TuiModel {' src/tui/model.rs` shows no literal in tests.
- Skills: testing-strategies, refactoring-guru.
- Verifier: ADJUSTED. Clarified `backspace` is `TextField::backspace` used as a fn pointer; reviewer's secondary list ("covered only from elsewhere") dropped as not load-bearing.

---

### L08-04 Render-and-stringify boilerplate repeated ~80 times; redundant local imports

- Severity: medium. Category: duplication. Effort: S. Risk: low.
- Smell: Duplicate Code, Flag Argument at call sites. Technique: Extract Function, test-local Parameter Object.
- Locations: `tests/tui_widget_rendering.rs` throughout; `FocusPanel` imported at 11 and again locally at 635, 682, 1110; fully qualified `obsctl_rs::obs::state::ObsStats` at 244, 268, 299.
- Evidence: counts `term(` 77, `Rect::new(0, 0` 53, `buf_string(` 89; `render_with_appearance` called 8 times with positional bools.
- Recommendation:
  1. In `tests/support/render.rs`: `fn render_to_string(width: u16, height: u16, draw: impl FnOnce(&mut Frame, Rect)) -> String` and `fn render_terminal(width, height, draw) -> Terminal<TestBackend>`, both passing `f.area()`.
  2. `fn draw_splash(width, height, frame: u64, appearance: Appearance) -> String` with a local `enum Appearance { Rich, Ascii }`. Replace with a production parameter object if the TUI lane adds one.
  3. Replace call sites one section per commit.
  4. Delete local `use` lines at 635, 682, 1110 and the FQ `ObsStats` paths.
  5. Read buffers by reference (`t.backend().buffer()`) instead of `.clone()` where only cells are read.
- Target paths: `tests/support/render.rs`.
- Verification: identical test list; `grep -c 'term(' tests/tui_widget_rendering*` under 10.
- Skills: clean-code-guard, code-perfection.
- Verifier: CONFIRMED (counts reproduced).

---

### L08-05 Dashboard tests hand-compose the frame instead of calling the production renderer

- Severity: medium. Category: test-smell. Effort: S. Risk: low.
- Smell: Duplicate Code (test re-implements production). Technique: replace hand-built fixture with production call.
- Locations: `tests/tui_widget_rendering.rs:1214-1246` (`full_dashboard_renders_all_panels_with_new_layout`), `1601-1627` (`simplified_ui_renders_the_dashboard_and_splash_as_ascii_only`), `2021-2053` (`dashboard_shows_the_stats_pane_only_while_streaming`); `src/tui/render.rs:19` `pub(super) fn render(f: &mut ratatui::Frame, model: &TuiModel) -> Hitboxes` inside `pub mod render` (`src/tui/mod.rs:12`).
- Impact: a regression in `render.rs` (panel dropped, overlay order changed) stays green.
- Recommendation:
  1. Preferred (no public API growth): move the three tests into a `#[cfg(test)] mod tests` in `src/tui/render.rs`, render with `TestBackend` at the same sizes, keep the same assertions. Unit tests can call `pub(super)` items via `super::render`.
  2. Alternative if they must stay integration tests: make `render` `pub` with a doc comment, which also requires `Hitboxes` to be `pub` (coordinate with the TUI lane).
  3. Keep the per-widget render in `hit_testing`, which needs the returned offsets.
- Target paths: `src/tui/render.rs` (preferred) or `tests/tui_widget_rendering/dashboard.rs`.
- Verification: tests pass against `render`; temporarily remove the logs widget call in `render.rs`, confirm `dashboard_shows_the_stats_pane_only_while_streaming` fails, revert.
- Risk detail: `render` draws overlays (which-key, scene profile) from model state; assertions must not depend on overlay absence unless the model guarantees it.
- Skills: testing-strategies.
- Verifier: ADJUSTED. Preferred option switched to an in-crate test to avoid widening `tui` API; noted `Hitboxes` visibility.

---

### L08-06 Widget state-matrix gaps; no golden master before TUI splits

- Severity: medium. Category: test-smell. Effort: M. Risk: medium (golden churn).
- Smell: missing characterization. Technique: characterization test / golden master.
- Locations: `tests/tui_widget_rendering.rs:151-1854`; widgets `src/tui/widgets/name_list.rs`, `status.rs`, `header.rs`, `which_key.rs`, `settings.rs`, `command_palette.rs`, `connection.rs`.
- Evidence (reviewer): header lacks error/no-snapshot; live_bar, audio, profiles, collections, logs, command_palette, stats, settings lack daemon-disconnected; only connection has an error case; connection lacks connected. Several widgets have no `#[cfg(test)]` module. ASCII invariant asserted ad hoc.
- Recommendation:
  0. First, regenerate the gap matrix mechanically (grep each widget section for `model_daemon_disconnected`, `last_error`, empty lists) and paste it in the PR; the per-widget list above was not re-verified line by line.
  1. New `tests/tui_widget_rendering/state_matrix.rs`: table `WIDGETS: &[(&str, fn(&mut Frame, Rect, &TuiModel))]` for header, live_bar (true/false), status, connection, scenes, audio, profiles, collections, logs, command_palette, stats, settings, scene_profile (opened). Loop over 4 models (`model_connected`, `model_daemon_disconnected`, `obs_disconnected_with_error`, `connected_with_empty_lists`) × 2 appearances (rich; `advanced_ui=false` + `show_icons=false`) × 3 sizes (normal, 20x4, 4x2). Assert: no panic; ASCII mode output `is_ascii()`; no raw i18n key (`!out.contains("tui.")`, as `which_key_never_renders_a_raw_i18n_key` does).
  2. Optional golden master: `tests/fixtures/tui/<widget>__<state>__<mode>.txt`, written when `OBSCTL_BLESS=1`, else compared. Exclude splash (random band by design).
- Target paths: `tests/tui_widget_rendering/state_matrix.rs`, `tests/fixtures/tui/`.
- Depends on: L08-29.
- Verification: green on current main before any split; unchanged after every TUI refactor step.
- Skills: testing-strategies, refactoring-guru.
- Verifier: ADJUSTED. Added step 0 because the per-widget gap list is reviewer-sourced and not fully re-verified.

---

### L08-07 Tautological and disjunctive assertions that cannot fail

- Severity: medium. Category: test-smell. Effort: S. Risk: low.
- Smell: tautological assertion. Technique: strengthen assertion (pin current output).
- Locations and evidence (all verified):
  - `tests/tui_widget_rendering.rs:937-944`: `out.contains("(m)") || out.contains("m")` and `out.contains("[1]") || out.contains("1")`; scene "Cam" always contains "m", digits always appear.
  - `tests/tui_widget_rendering.rs:1352-1355`: `contains(">") || contains("scene")`.
  - `tests/tui_widget_rendering.rs:563-566`: `contains("connection refused") || contains("last error")`.
  - `tests/tui_widget_rendering.rs:469`: `contains("--:--") || contains("standing by")`.
  - `tests/obs_client_integration.rs:286-291`: `msg.contains("scene not found") || msg.contains("OBS")`.
  - `tests/cli_integration.rs:155-159`: `contains("not running").or(contains("unavailable")).or(contains("failed"))`.
  - `tests/server_integration.rs:415-417`: `data.get("pid").is_some()`, `client_count >= 1`.
- Recommendation: render or run once, read the actual output, and assert the exact token: (1) alias and shortcut in their real rendered format; (2) palette prefix glyph plus the typed text; (3) `connection refused`; (4) the one status string actually drawn; (5) the exact `ObsctlError` variant via `matches!` plus message; (6) the i18n'd "obsctl server is not running" substring already used elsewhere in `cli_integration.rs`; (7) server status key set and `client_count == 1` (`start_test_server` does not use the probing `wait_for_ipc_available`).
- Target paths: the four test files.
- Verification: break each asserted token in production by hand, confirm failure, revert; run the four targets.
- Risk detail: English assertions assume the en fallback locale; keep that explicit.
- Skills: testing-strategies, code-review-and-quality.
- Verifier: CONFIRMED.

---

### L08-11 Sleep-based and side-effecting readiness waits

- Severity: medium. Category: test-smell. Effort: S. Risk: low.
- Smell: sleep-based synchronization, mystery side effect. Technique: replace sleep with explicit readiness.
- Locations: `tests/server_integration.rs:104`, `140`, `1017`, `1060` (20 ms after spawn), `1025` (50 ms after shutdown), `286-297` (`wait_for_ipc_available`, used at 199 and 252); `tests/ipc_integration.rs:43,71,107,134,155,176` (30 ms); `src/ipc/unix_server.rs:61-80`.
- Evidence: `bind_with_registry` calls `UnixListener::bind(path)?` synchronously (`unix_server.rs:73`), so `connect()` succeeds from the backlog before `run()` is polled. `wait_for_ipc_available` opens and drops real client connections.
- Recommendation:
  1. TestDaemon (L08-01) and `ipc_integration`'s server start: bind synchronously, spawn `run`, return. No sleep, no probe.
  2. Delete `wait_for_ipc_available` and the six 30 ms sleeps.
  3. `socket_file_exists_while_server_runs`: assert `socket_path.exists()` right after bind; replace the trailing sleep with awaiting the server `JoinHandle` after `shutdown_tx.send(true)` under a timeout; assert removal only if `unix_server` run/cleanup actually removes the file (read it first).
- Target paths: `tests/support/daemon.rs`, `tests/ipc_integration.rs`.
- Depends on: L08-01.
- Verification: `cargo test --test server_integration --test ipc_integration`; loop 20 times to show no flake.
- Skills: testing-strategies.
- Verifier: ADJUSTED. The `client_count` tightening moved to L08-07, because the test that asserts it uses `start_test_server`, which does not probe.

---

### L08-12 Timing-window sleeps for ordering and wall-clock assertions

- Severity: medium. Category: test-smell. Effort: M. Risk: medium.
- Smell: sleep-based synchronization, Erratic Test. Technique: synchronization handle / virtual time.
- Locations: `tests/server_integration.rs:553-620` (400 ms delayed `GetInputList`, `sleep(150ms)` at 578, 25 ms poll at 619), `885` (sleep 50 ms then assert unchanged), `504` (`delay + 50ms`); `tests/obs_client_integration.rs:392,450` (100 ms), `540`, `491-505` (`elapsed < TIMEOUT_MS + 200`); `tests/ipc_integration.rs:78-83` (absence by 50 ms timeout); `Cargo.toml:40-42` (test-util comment); only `src/ipc/unix_client.rs:531` uses `start_paused`.
- Recommendation:
  1. `FakeObsHandle::wait_for_request(&self, request_type: &str) -> Value` (generalizes `HoldableObsDaemon::wait_until_command_is_held`, `server_integration.rs:~2603-2624`).
  2. `a_scene_change_during_a_refresh_is_not_left_reverted`: replace `.delayed(400ms)` + `sleep(150)` with `PreparedResponse::gated()` on `GetInputList`, `wait_for_request("GetInputList")`, emit the scene change, release the gate.
  3. Line 885: emit the unknown event, then a known event, await the known event's state broadcast, then assert the unknown left no trace.
  4. ipc_integration absence checks: publish the forbidden log, then a state marker; first event received must be the marker.
  5. Wall-clock timeout tests: use `#[tokio::test(start_paused = true)]` only after confirming the OBS client timeout uses `tokio::time`; otherwise drop the upper bound and keep the lower bound plus the variant check.
  6. obs_client disconnect: await the session's `disconnect` oneshot instead of `sleep(100)`.
- Target paths: `tests/support/fake_obs_server/mod.rs`, `tests/server_integration/event_routing.rs`, `tests/obs_client_integration.rs`, `tests/ipc_integration.rs`.
- Depends on: L08-13 (non-blocking recorder makes `wait_for_request` safe), L08-14 (fake server split).
- Verification: 50 consecutive runs each; still fails when the guarded fix is reverted locally.
- Risk detail: paused time with real sockets auto-advances only when idle; prefer gates for socket tests.
- Skills: testing-strategies.
- Verifier: CONFIRMED. depends_on extended to L08-13.

---

### L08-14 Fake OBS server API smells, including silent success for unknown requests

- Severity: medium. Category: code-smell. Effort: M. Risk: medium.
- Smell: Flag Argument, Data Clump, Long Parameter List, Mystery Guest, fake success. Technique: replace flag with enum, Introduce Parameter Object, Extract Module.
- Locations: `tests/support/fake_obs_server.rs:245` (`spawn_fake_obs(require_auth: bool, password: Option<&str>)`), `296-304` (`handle_connection`, 7 params), `403-417` (`auth_accepted`: `(true, None)` accepts any password), `540-560` (`build_response`: no prepared response → `result: true, code: 100` with `default_response`), `590-639` (`default_response`, `_ => Value::Null`), `1-5` ("Phase 4" header); dependent test `tests/server_integration.rs:1935-1938` asserts scene "BRB", which exists only in `default_response`.
- Recommendation:
  1. `pub enum FakeObsAuth<'a> { Open, Password(&'a str) }`; `spawn_fake_obs(FakeObsAuth::Open)`. Update all callers (grep `spawn_fake_obs(`).
  2. `struct ConnectionCtx { state, req_tx, auth, disconnect_rx, event_rx }` passed to `handle_connection`.
  3. Unknown request handling: keep success-with-no-data for request types the daemon really sends and OBS answers without data (e.g. `SetCurrentProgramScene`, `SetInputMute`, `ToggleInputMute`). Build `KNOWN_REQUEST_TYPES` from the request names in `src/obs/requests.rs`. Any type outside that list returns `requestStatus { result: false, code: 204 }` (UnknownRequestType). Run the suite first and give each test that relied on blanket success an explicit `set_response`.
  4. Rename `default_response` to `default_obs_world()`; expose `DEFAULT_SCENES: &[&str] = &["Main", "BRB"]` and `DEFAULT_INPUTS`; use `DEFAULT_SCENES[1]` at `server_integration.rs:1936`.
  5. Split into `tests/support/fake_obs_server/{mod.rs, prepared_response.rs, frames.rs, world.rs}`.
  6. Drop "Phase 4" comments here and in `tests/obs_client_integration.rs:1`.
- Target paths: `tests/support/fake_obs_server/*.rs`.
- Verification: `cargo test --test obs_client_integration --test server_integration`; misspell a request type in `src/obs/requests.rs` locally and confirm a test now fails.
- Risk detail: step 3 can surface tests that depended on silent success; treat each as a finding.
- Skills: clean-code-guard, code-perfection, refactoring-guru.
- Verifier: ADJUSTED. Step 3 changed: the reviewer's "every unprepared type returns 204" would break legitimate set-requests that real OBS answers with success and no data; the 204 path now applies only outside a known-type list.

---

### L08-15 Connected-OBS fixture duplicated 4x with misdocumented session lifetimes

- Severity: medium. Category: duplication. Effort: S. Risk: low.
- Smell: Duplicate Code, misleading comment. Technique: Extract Function, Introduce Parameter Object.
- Locations: `tests/server_integration.rs:463-472`, `1903-1912`, `2366-2377`, `2554-2567`; doc comment `2528-2534`; `src/obs/client.rs:405-410`.
- Evidence: four copies of Config host/port/password_env/timeout → `ObsConnectionParams::from_config` → `mpsc::channel(8)` → `connect`. `HoldableObsDaemon` doc says the event receiver "going away would end the OBS client's read task", but `dispatch_event` does `let _ = event_tx.send(event).await;` (`client.rs:410`), so dropping does not end the task. Holding an undrained capacity-8 receiver is what can block the read loop after 8 events.
- Recommendation:
  1. `tests/support/obs.rs`: `fn fake_obs_config(port: u16, request_timeout_ms: u64) -> Config` and `struct ConnectedObs { client, events, disconnect }` with `async fn connect_to(fake: &FakeObsHandle, request_timeout_ms: u64) -> ConnectedObs`. Document "drain or drop events".
  2. Replace the 4 connect blocks and the repeated config blocks.
  3. Fix the `HoldableObsDaemon` comment or drop `_obs_events`.
  4. Optional `ConnectedObs::spawn_event_drain(&mut self)`.
- Target paths: `tests/support/obs.rs`.
- Verification: `cargo test --test server_integration`; `grep -rc 'ObsConnectionParams::from_config' tests/` falls to 1 (plus `obs_client_integration` sites if migrated).
- Skills: clean-code-guard, refactoring-guru.
- Verifier: CONFIRMED.

---

### L08-16 CLI tests answer with hand-written daemon payloads

- Severity: medium. Category: api-contract. Effort: M. Risk: medium.
- Smell: hand-built protocol fixture (MEMORY.md anti-pattern), duplicate knowledge of wire shape. Technique: server-generated golden master.
- Locations: `tests/cli_integration.rs:420-466`, `620-695`, `702-721`; `src/server/command_executor.rs:560-572`.
- Evidence: CLI fixture for `set_scene_profile` has `"hidden": 2` (line 630) with no `listed`; production `SetSceneProfileResult` serializes `message`, `hidden`, `listed: listed.len()`, `warnings`. The fixture already differs from the real reply.
- Recommendation:
  1. Create `tests/fixtures/ipc/responses/{get_snapshot,get_obs_status,set_scene_profile,list_scene_profiles,clear_scene_profile,delete_scene_profile}.json`.
  2. `tests/server_integration/golden_daemon_responses.rs`: drive each command through TestDaemon (fake OBS where needed), normalize volatile fields (`updated_at`, `pid`, `uptime_seconds`), compare to file; write file when `OBSCTL_BLESS=1`.
  3. In `cli_integration.rs`, load success payloads with `include_str!("fixtures/ipc/responses/<cmd>.json")`. Keep the Echo reply and error-path literals.
  4. Document the bless flow under CLAUDE.md "Test fixtures must come from the real server path".
- Target paths: `tests/fixtures/ipc/responses/`, `tests/server_integration/golden_daemon_responses.rs`, `tests/cli_integration.rs`.
- Depends on: L08-01.
- Verification: golden test green on main; a field change in command_executor fails it; after bless, the CLI test consumes the new shape.
- Skills: testing-strategies.
- Verifier: CONFIRMED (`listed` gap verified).

---

### L08-18 Integration test calls `unsafe set_var` under a false safety claim

- Severity: medium. Category: concurrency. Effort: S. Risk: none.
- Smell: Duplicate Code, misleading comment, shared mutable global state. Technique: remove duplicate test.
- Locations: `tests/obs_client_integration.rs:556-574`; safe duplicate `src/obs/connection.rs:133-145` (`from_config_resolves_env_password` via `with_env_var`); lock in `src/support/validation.rs:18-22`.
- Evidence: `// Safety: single-threaded test, no other threads reading this env var.` then `unsafe { std::env::set_var(...) }`. libtest runs the binary's tests on parallel threads.
- Recommendation:
  1. Delete `tests/obs_client_integration.rs:556-574`.
  2. Add to CLAUDE.md Conventions: integration tests must not call `std::env::set_var`/`remove_var`; env behavior is unit-tested through `test_env`.
  3. Optional: a guard in `tests/architecture_boundaries` that scans `tests/**/*.rs` for `env::set_var`/`env::remove_var`.
- Target paths: `tests/obs_client_integration.rs`, `CLAUDE.md`.
- Verification: `cargo test --test obs_client_integration` (count -1); `cargo test --lib obs::connection`.
- Skills: clean-code-guard, testing-strategies.
- Verifier: CONFIRMED.

---

### L08-21 Test modules dominate several large src files; loader tests misplaced in schema.rs

- Severity: medium. Category: god-file. Effort: S. Risk: low.
- Smell: misplaced test (Feature Envy), file length dominated by tests. Technique: Move Module, extract test module to file.
- Locations and production/test split (verified by first `#[cfg(test)] mod`): `src/ipc/protocol.rs` 905/1174 (tests at 906); `src/config/schema.rs` 314/737 (tests at 315, `loader_tests` at 1006-1051); `src/ipc/socket_path.rs` 314/539; `src/tui/input.rs` 437/629; `src/server/state_store.rs` 696/782; `src/support/fs.rs` 454/353 (test module at 455; line 325 is `set_permissions_for_test`, not the test module); `src/server/command_executor.rs` 1054/63.
- Evidence: `#[cfg(test)] mod loader_tests { use crate::config::loader; ... }` in schema.rs tests `rejects_unknown_top_level_key` (1012) and `legacy_connection_reconnect_is_migrated` (1025). `tests/config_compatibility.rs` pins `initial_delay_ms` only, not `max_delay_ms`/`multiplier`, so the loader test is not redundant.
- Recommendation:
  1. Move `schema.rs:1006-1051` verbatim into `mod tests` of `src/config/loader.rs`; keep both names.
  2. For files whose tests exceed ~400 lines (protocol, schema, socket_path, input, state_store), move the test module to a sibling file: `#[cfg(test)] #[path = "protocol_tests.rs"] mod tests;`, or `<module>/tests.rs` once the parent becomes a directory module. Do it in the PR that splits each production file.
  3. Keep protocol's compile-time guards (`_obs_event_payload_variant_guard` 1089, `_server_command_variant_guard` 1111, `_obsctl_error_variant_guard` 1247, `_public_error_code_variant_guard` 1801) next to the tables they guard.
- Target paths: `src/config/loader.rs`, `src/config/schema.rs`, `src/ipc/protocol_tests.rs` (and siblings).
- Verification: `cargo test --lib config::` and `cargo test --lib ipc::protocol` same counts. The L08-09 scanner must skip `#[cfg(test)] #[path] mod tests;`.
- Skills: refactoring-guru.
- Verifier: ADJUSTED. `support/fs.rs` split corrected (454/353, tests do not outweigh production); removed from step 2 list.

---

### L08-23 Snapshot/model fixture builders duplicated and diverging

- Severity: medium. Category: duplication. Effort: S. Risk: low.
- Smell: Duplicate Code, inconsistent naming. Technique: Extract Function (test data builder), Rename.
- Locations: `src/tui/model.rs:2324-2346`, `src/tui/actions.rs:936-957`, `tests/tui_widget_rendering.rs:22-77`, `2137-2160`, `tests/tui_session.rs:10-32`, `tests/server_integration.rs:474-483`, `1259-1272`, `2569-2578`.
- Evidence: three different scene-profile model builders with different hidden scenes and active flags; `snap_connected` and `make_snapshot` near-duplicates; the same seeded `ObsSnapshot { connected: true, current_scene: Some("Main"), .. }` repeated in server_integration; `snap_connected` spells every field instead of `..Default::default()`.
- Recommendation:
  1. `tests/support/snapshots.rs`: `scene(name)`, `input(name, percent)`, `connected_snapshot(scenes, current)`, `with_profiles(snapshot, profiles, active)`. Rebuild `snap_connected`, `make_snapshot`, and server seeds on it with identical values.
  2. Unit side: keep module-local builders, rename to describe the world (e.g. `model_with_streaming_profile_hiding_main`, `editor_open_on_profile_hiding_utility_bg`).
  3. Use `..Default::default()` for defaulted fields.
- Target paths: `tests/support/snapshots.rs`, `tests/support/tui_models.rs`.
- Verification: unchanged lists, green: `cargo test --test tui_widget_rendering --test tui_session --test server_integration` and `cargo test --lib tui::`.
- Skills: clean-code-guard, testing-strategies.
- Verifier: CONFIRMED (spot-checked).

---

### L08-24 `tui_session.rs` is misnamed; no test drives `TuiEventSession` against a daemon

- Severity: medium. Category: naming. Effort: S. Risk: low.
- Smell: misleading name, missing integration coverage. Technique: Rename Module, contract test.
- Locations: `tests/tui_session.rs:1-206` (header "TUI model and event applier tests"; every test calls `apply_server_message`); `src/tui/session.rs`.
- Evidence: `grep -rn TuiEventSession tests` is empty.
- Recommendation:
  1. `git mv tests/tui_session.rs tests/tui_event_applier.rs`.
  2. `tests/server_integration/tui_session_e2e.rs`: TestDaemon with supervisor and fake OBS; `TuiEventSession::connect(&socket_path)`; loop `next_event` into `apply_server_message` until `current_scene() == Some("Main")` and 2 scenes; emit `CurrentProgramSceneChanged` to "BRB"; loop until `current_scene() == Some("BRB")`. Assert model content, 2 s timeout.
- Target paths: `tests/tui_event_applier.rs`, `tests/server_integration/tui_session_e2e.rs`.
- Depends on: L08-01.
- Verification: `cargo test --test tui_event_applier`; `cargo test --test server_integration tui_session_e2e`.
- Skills: testing-strategies.
- Verifier: CONFIRMED.

---

### L08-13 Fake OBS request log is a bounded channel awaited inside the handler

- Severity: low. Category: concurrency. Effort: S. Risk: low.
- Smell: hidden temporal coupling / resource exhaustion in fixture. Technique: replace bounded channel with non-blocking recorder.
- Locations: `tests/support/fake_obs_server.rs:254` (`mpsc::channel::<(String, Value)>(64)`), `521-522` (`let _ = req_tx.send(...).await;`), `129` (`pub requests: mpsc::Receiver`, held by the handle); `src/server/stats_poller.rs:4` (2 s interval, 3 requests per tick).
- Evidence: the handle owns the receiver, so `send().await` blocks once 64 records are undrained. Only `obs_client_integration.rs:258` and `server_integration.rs:2609` drain it.
- Impact: latent. Not reproduced; no current test is known to hit it. A longer test or more refreshes would fail with a misleading REQUEST_TIMEOUT.
- Recommendation:
  1. Store requests in `Arc<Mutex<Vec<(String, Value)>>>` with `fn requests_seen(&self) -> Vec<String>` and a `Notify` for `wait_for_request` (L08-12).
  2. Migrate the 2 callers in the same change, or keep a compatibility `requests` receiver fed by an unbounded channel during migration.
- Target paths: `tests/support/fake_obs_server/mod.rs`.
- Verification: new test sends 200 `GetVersion` requests without draining, then a 201st completes within 2 s (fails today, passes after).
- Skills: testing-strategies, clean-code-guard.
- Verifier: ADJUSTED. Severity medium → low: inferred from code, not reproduced, no current failure.

---

### L08-17 Fake IPC daemon implemented twice; thread and runtime leak per call

- Severity: low. Category: duplication. Effort: S. Risk: low.
- Smell: Duplicate Code, resource leak in fixture. Technique: Extract Module, Move Function.
- Locations: `tests/cli_integration.rs:269-326`, `339-386`; `tests/ipc_integration.rs:21-35`, `86-98`.
- Evidence: cli spawns `std::thread` with a new multi-thread runtime per server; `_shutdown_tx` is held inside the thread, so `cmd_rx.recv()` never returns and the thread lives until process exit.
- Recommendation:
  1. `tests/support/fake_ipc_daemon.rs`: `FakeIpcReply`, `RecordedCommands`, `async fn serve(socket_path, reply, log) -> (JoinHandle<()>, watch::Sender<bool>)`, and `fn spawn_on_thread(..) -> FakeIpcDaemonThread` that sends shutdown and joins on `Drop`.
  2. ipc_integration uses `serve` with a pong reply.
  3. cli helpers become thin wrappers returning the guard (callers keep the guard alive alongside the `TempDir`).
- Target paths: `tests/support/fake_ipc_daemon.rs`.
- Verification: `cargo test --test cli_integration --test ipc_integration`, identical lists.
- Skills: refactoring-guru.
- Verifier: CONFIRMED.

---

### L08-22 Test-only hooks in the production surface

- Severity: low. Category: test-smell. Effort: S. Risk: low.
- Smell: Test Logic in Production, Divergent Change. Technique: Move Module, encapsulate test seam.
- Locations: `src/server/state_store.rs:180-184` (`pub async fn seed_for_tests`), `src/tui/daemon.rs:192-195` (`#[cfg(test)] fn describe_success` inside a production impl), `src/server/command_args.rs:25-28` (`#[cfg(test)] pub(super) fn validate_command_payload`), `src/support/validation.rs:18-60` (`test_env_lock`, `mod test_env`), `src/support/fs.rs:325-330` (`set_permissions_for_test`).
- Recommendation:
  1. `#[cfg(test)] pub(crate) mod test_support;` in `src/lib.rs`; move `test_env_lock` + `test_env` to `src/test_support/env.rs` and `set_permissions_for_test` to `src/test_support/fs.rs`; update imports (grep `test_env::`, `test_env_lock`, `set_permissions_for_test`).
  2. Preferred: once L08-01 lands, seed through `assemble(.., seed)` and delete `seed_for_tests` (coordinate with server lane). Fallback: `[features] test-util = []`, self dev-dependency `obsctl-rs = { path = ".", features = ["test-util"] }`, gate with `#[cfg(any(test, feature = "test-util"))]`, and document it in `Cargo.toml`.
  3. Move `describe_success` and `validate_command_payload` into their modules' `mod tests` as local helpers.
- Target paths: `src/test_support/{mod,env,fs}.rs`, `src/lib.rs`, `src/server/state_store.rs`.
- Depends on: L08-01 (for the preferred step 2).
- Verification: `cargo test --all-targets --all-features`; `cargo build --release`; `grep -rn seed_for_tests src` shows only a gated definition or nothing.
- Skills: clean-code-guard, refactoring-guru.
- Verifier: CONFIRMED. depends_on added.

---

### L08-25 obs_client_integration boilerplate

- Severity: low. Category: test-smell. Effort: S. Risk: none.
- Smell: Duplicate Code, Data Clump, Primitive Obsession (tuple). Technique: Extract Function, Preserve Whole Object.
- Locations: `tests/obs_client_integration.rs:23-68` (`rt()`, `connect_to_fake` returning a 4-tuple), `96-111`, `410-436` (inline handshake copies), FQ paths at `34, 47, 422, 425, 493, 531`.
- Recommendation:
  1. Convert to `#[tokio::test(flavor = "current_thread")]`; delete `rt()`.
  2. `async fn try_handshake(addr, password, timeout) -> Result<HandshakeSession>` and `async fn connect_to_fake(..) -> HandshakeSession`; return the session struct.
  3. Wrong-password tests call `try_handshake`.
  4. Drop redundant FQ paths.
- Target paths: `tests/obs_client_integration.rs`.
- Verification: `cargo test --test obs_client_integration`, identical list.
- Skills: code-perfection.
- Verifier: CONFIRMED (spot-checked FQ path at 493).

---

### L08-26 Copy-paste toggle tests and a 300-line multi-scenario routing test

- Severity: low. Category: test-smell. Effort: S. Risk: low.
- Smell: Duplicate Code, Long Method (test), Eager Test. Technique: Parameterize Test, Extract Function.
- Locations: `tests/server_integration.rs:2390-2479` (4 toggle tests), `627-924` (`obs_supervisor_publishes_obs_events_only_to_events_subscribers`, 7 scenarios).
- Recommendation:
  1. Keep 4 named tests delegating to `async fn assert_toggle(request, command, active, expected_message)`.
  2. Split routing into one test per event type sharing `async fn routing_world()`; keep a dedicated logs-isolation test.
  3. Return the matched element from `next_state_event_matching` and drop post-predicate re-asserts.
- Target paths: `tests/server_integration/commands_obs.rs`, `tests/server_integration/event_routing.rs`.
- Depends on: L08-02.
- Verification: `cargo test --test server_integration`; list covered scenarios in the PR.
- Skills: testing-strategies.
- Verifier: CONFIRMED.

---

### L08-27 Tests re-derive harness-internal socket filenames

- Severity: low. Category: code-smell. Effort: S. Risk: none.
- Smell: hidden coupling. Technique: Encapsulate Field.
- Locations: `tests/server_integration.rs:74` (`dir.path().join("server_cfg.sock")`), `1168`, `1316`.
- Recommendation: `TestDaemonHandle` exposes `socket_path` and `async fn client(&self) -> IpcClient`; replace both re-derivations.
- Target paths: `tests/support/daemon.rs`.
- Depends on: L08-01.
- Verification: `grep -n '\.sock"' tests/server_integration*` matches only `tests/support/daemon.rs`.
- Skills: code-perfection.
- Verifier: CONFIRMED.

---

### L08-28 Fixed global /tmp path and a vacuous negative assertion

- Severity: low. Category: test-smell. Effort: S. Risk: none.
- Smell: Erratic Test, vacuous assertion. Technique: replace absence-timeout with marker.
- Locations: `tests/ipc_integration.rs:229-234` (`/tmp/obsctl_nonexistent_test.sock`), `74-84` (50 ms absence check).
- Recommendation:
  1. `TempDir::new().unwrap().path().join("absent.sock")`.
  2. After subscribing to state, publish the log, then trigger a state broadcast (hub state publish API or a seeded `StateStore`); assert the first event is the state event.
- Target paths: `tests/ipc_integration.rs`.
- Verification: `cargo test --test ipc_integration`; temporarily route logs to the state topic in `BroadcastHub`, confirm failure, revert.
- Skills: testing-strategies.
- Verifier: CONFIRMED.

---

### L08-29 Wall-clock timestamps in TUI fixtures

- Severity: low. Category: test-smell. Effort: S. Risk: none.
- Smell: Erratic Test (nondeterministic input). Technique: replace system clock with fixed value.
- Locations: `tests/tui_widget_rendering.rs:74`, `82` (`OffsetDateTime::now_utc()`); `tests/tui_session.rs:29`. Logs already use `UNIX_EPOCH` (92, 1284).
- Recommendation: use a fixed instant (`time::macros::datetime!(2026-01-01 0:00 UTC)` if the `macros` feature is enabled in `Cargo.toml`; otherwise `OffsetDateTime::UNIX_EPOCH`). Run the suite to confirm nothing depends on "now".
- Target paths: `tests/support/tui_models.rs`, `tests/tui_session.rs`.
- Verification: `cargo test --test tui_widget_rendering --test tui_session`.
- Skills: testing-strategies.
- Verifier: ADJUSTED. Made the `macros` feature a checked precondition rather than an assumption.

---

### L08-30 config_compatibility repeats permission boilerplate

- Severity: low. Category: duplication. Effort: S. Risk: none.
- Smell: Duplicate Code. Technique: Move Function.
- Locations: `tests/config_compatibility.rs:4-12`; `src/support/fs.rs:325-330` (unreachable from `tests/`).
- Recommendation: `fn private_tempdir() -> TempDir` (0o700) in `tests/support/fs.rs`; use it from `config_compatibility` and future config tests.
- Target paths: `tests/support/fs.rs`.
- Verification: `cargo test --test config_compatibility`.
- Skills: refactoring-guru.
- Verifier: CONFIRMED.

## 6. Strengths to preserve

- Fake OBS implements the real obs-websocket 5.x handshake with auth (`tests/support/fake_obs_server.rs` handshake + `auth_accepted` using `obsctl_rs::obs::auth::compute_authentication`).
- Deterministic sync primitives already exist: `PreparedResponse::gated` + `ResponseGate`, `SilentObsHandle::wait_for_connection`, `HoldableObsDaemon::wait_until_command_is_held`. Use them as templates for removing sleeps.
- Scene-profile end-to-end tests assert snapshot content on the state topic after a real refresh (`server_integration.rs:1979-2357`), following "broadcast without state change is a false positive".
- Command-lane tests prove ordering and non-blocking with `PipelinedClient` and a held OBS command, not timing (`server_integration.rs:2637-2759`).
- CLI Echo reply and `RecordedCommands` assert what the real CLI put on the wire.
- Compile-time variant guards in `src/ipc/protocol.rs` tests enforce "public contracts change as one unit".
- Test names are behavior sentences with doc comments explaining the pinned bug.
- Rendering suite already checks ASCII mode and raw i18n key leakage.
- `support::validation::test_env` centralizes env mutation behind a process-wide lock; only its location is wrong.
- Boundary guards already have matcher self-tests, so extending them test-first is easy.
- The IPC flood test proves the frame cap through a real socket with explicit ceilings.
- `daemon.rs:52-60` documents why config seeding exists; keep that comment when extracting `assemble`.

## 7. Refuted findings appendix

None refuted. All 30 reviewer findings had evidence in the current tree. Adjusted: L08-05 (preferred fix moved in-crate), L08-06 (gap list re-derivation step), L08-09 (wrong example removed), L08-11 (client_count step moved to L08-07), L08-13 (severity lowered to low), L08-14 (204 only for unknown types), L08-20 (backspace clarification), L08-21 (fs.rs numbers corrected), L08-29 (macros precondition). L08-12 and L08-22 got extra dependencies.

Not verified by the verifier, and the risk: cargo was not run (lane rule). Scanner blind spots were traced by hand against the predicates. The L08-13 deadlock is inferred. Per-widget gaps in L08-06 and some fixture line ranges in L08-23/L08-25 were spot-checked, not exhaustively checked.
