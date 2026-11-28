# L06 — obs adapter + domain (verified lane report)

- Lane: L06-obs-domain
- Scope: `src/obs/*.rs`, `src/domain/*.rs`, `src/localization.rs`, `src/lib.rs`, `src/main.rs`
- Date: 2026-11-28
- Repo HEAD at review: `89a1e92` (v0.9.1)
- Mode: read-only. No code edited. No cargo run in this lane.

## 1. Header: skills

Reviewer pass loaded: `refactoring-guru`, `strategic-ddd`, `rust-systems-contracts`, `clean-code-guard`, `code-perfection`, `architecture-patterns`, `code-complete`, `code-review-and-quality`, `code-review`.
Verifier pass applied `code-review` (evidence-first, re-open every cited line) and `doubt-driven-development` (try to disprove each claim).

Did not apply / partly applied:
- `architecture-patterns`: playbook examples are Python; only the transferable ports/adapters and dependency-rule parts used.
- `architecture-review`: needs the Ontoly CLI/MCP; not present. Dependency facts come from `grep` instead.
- `performance-engineering`: no load/soak target in this lane; only L06-07 (head-of-line blocking) touches it, reasoned from code.
- `security-best-practices`: per-framework references cover Python/JS/Go only. `security-and-hardening` parts used for L06-23.
- `frontend-*`, `rust-linux-apps`: out of scope for obs/domain (TUI is lane-external). `rust-linux-apps` Ratatui notes not needed here.

## 2. Summary

Totals after verification: 26 findings survive (2 high, 11 medium, 13 low), 0 refuted outright, 11 adjusted.

1. **HIGH bug L06-01**: scene row numbers (`:scene 2`, `obsctl scene 2`) resolve against all scenes in the daemon, but the TUI numbers only visible scenes. With any hidden scene before row N, the wrong scene goes live.
2. **HIGH L06-03**: OBS anti-corruption layer leaks. `ObsClient::request` returns raw `serde_json::Value`; server files read obs-websocket keys (`outputActive`, `sceneName`, `inputVolumeMul`, ...). Commit c516762 stated the goal "field names stay inside src/obs" but only did it for events.
3. **MEDIUM L06-02**: crate-wide app error `ObsctlError` (IPC, service, IO variants) and `Result` alias live in `domain`.
4. **MEDIUM L06-10**: the published language `ObsSnapshot` (wire contract) and unrelated `ServerStatus` live in the OBS adapter module `obs::state`.
5. **MEDIUM L06-04/L06-05**: `ObsEvent` lives in restricted `obs::client`, causing a `client <-> event_decoder` cycle; ~280 lines of decoder tests sit in `client.rs`; `client.rs` mixes handshake, transport, request loop.
6. **MEDIUM L06-11/L06-12/L06-13**: duplicated domain knowledge outside domain: scene-profile name match + cap 128 (3-4 copies), volume `<=100` check (7 places), target sanitize helper (3 copies).
7. **MEDIUM L06-14/L06-17**: `domain::parser`/`domain::command` are the TUI palette language under generic names; parser errors are English strings shown through a translated frame.
8. **MEDIUM L06-26**: architecture guards are deny-lists; domain purity and "only server talks to OBS" are not locked in. Do this first.
9. **MEDIUM (plausible) L06-07**: OBS client loop awaits the bounded event channel; meter floods can delay request responses into timeouts.
10. LOW: dead protocol items, `ObsEvent::Other`, magic numbers, middle-man wrappers, config coupling in `obs::connection`, localization loader shape, redundant tests, duplicate `Connect` variant.

No file in scope is a god file by production size: largest production parts are `domain/parser.rs` (~525 lines prod + ~475 test) and `obs/client.rs` (~413 prod + ~347 test). The problems are ownership/placement across contexts, not file length.

## 3. Prior refactor assessment

`git show --stat` per baseline commit, restricted to this scope:

| Commit | Touched in scope | Assessment |
|---|---|---|
| c516762 | `obs/client.rs` (-449/+), new `obs/event_decoder.rs` (263), `domain/names.rs`, `domain/volume.rs`, `domain/parser.rs`, `domain/aliases.rs`, `obs/requests.rs` | Real split: event validation got one home; `domain::names`/`volume` are real rules. Incomplete: `ObsEvent` stayed in `client.rs` (cycle, L06-04); decoder tests stayed in `client.rs` (L06-05); commit message promises "obs-websocket field names stay inside src/obs" but response decoding still lives in `src/server` (L06-03); `checked_name` "single definition" bypassed in 6 places (L06-20). |
| 5ba49a8 | `obs/client.rs`, `obs/connection.rs`, `obs/event_decoder.rs`, `domain/aliases.rs` | Real reductions inside files (dedupe of handshake timeout, alias helpers). No ownership moved. |
| b011b90 | `domain/parser.rs`, `obs/client.rs`, `obs/connection.rs` | Parser `match` became the `PALETTE_COMMANDS` table: real improvement (vocabulary as data), not a file shuffle. File still holds 4 concerns under a generic name (L06-14). |
| cfe3b3c | `domain/aliases.rs`, `domain/parser.rs`, `tui/completion.rs` | Added row-number scene targets and quoting. Introduced L06-01 (row numbering over hidden scenes) and left `quote_argument` in TUI (L06-15). |
| 2e30b98, 96a1236, 26c7d26, d10cb6f, 64156bb, 1d71ff0 | none in scope | n/a |

Verdict: prior rounds de-duplicated well inside modules and produced two real domain boundaries (`names`, `scene_profiles`). They did not move ownership across contexts: app error, published snapshot, and OBS response decoding are still in the wrong layer.

## 4. Proposed module split

### Before

```
src/
  lib.rs  main.rs  localization.rs
  domain/
    mod.rs  aliases.rs  command.rs  errors.rs  names.rs
    parser.rs  result.rs  scene_profiles.rs  volume.rs
  obs/
    mod.rs  auth.rs  client.rs  connection.rs  event_decoder.rs (private)
    protocol.rs  requests.rs  state.rs  validation.rs
```

### After

```
src/
  lib.rs                  + `pub mod error; pub mod snapshot;`
  main.rs                 unchanged
  error.rs                NEW ObsctlError + exit_code + Result alias + tests      [L06-02]
  localization.rs         stays at root (i18n! macro names localization::FileBackend) [L06-23]
  snapshot/               NEW published language (serde only, no IO)              [L06-10]
    mod.rs                ObsSnapshot + Default
    scenes.rs             SceneState, SceneProfileState
    audio.rs              AudioState + set_level / set_level_with_db / clear_level
    stats.rs              ObsStats (struct only)
    server_status.rs      ServerStatus
  domain/                 pure: std, thiserror, crate::error, crate::support::validation [L06-26]
    mod.rs
    names.rs              ResourceKind (+numbers_rows), checked_name, normalized_name, checked_target [L06-13, L06-19]
    aliases.rs            AliasEntry(+hidden), resolve(target, entries, kind), resolve_row_number [L06-01, L06-19]
    scene_profiles.rs     SceneVisibility, MAX_HIDDEN_SCENES_PER_PROFILE, same_scene_profile_name, dedupe_scene_names [L06-11]
    volume.rs             VolumePercent value object + conversions                [L06-12]
    palette/              TUI command-line language (was parser.rs + command.rs)   [L06-14]
      mod.rs              re-exports
      command.rs          Command (Connect folded into Reconnect)                 [L06-25]
      prefix.rs           PALETTE_PREFIXES, DEFAULT_PALETTE_PREFIX, is_supported_palette_prefix, palette_prefix_or_default
      vocabulary.rs       ArgumentKind, PaletteCommandSpec, PALETTE_COMMANDS, CANONICAL_PALETTE_COMMANDS, find_spec, argument_kind
      tokenizer.rs        Token, tokenize, quote_argument, strip_open_quote        [L06-15]
      arguments.rs        target_of, build_set_volume, parse_volume_percent, normalize_command_name
      parse.rs            parse()
      error.rs            PaletteParseError                                        [L06-17]
  obs/                    anti-corruption layer for obs-websocket 5.x; server-only
    mod.rs
    protocol.rs           wire frames (dead items removed)                        [L06-09]
    auth.rs               unchanged
    identify.rs           NEW ES_* mask, read_hello, build_identify, await_identified [L06-05]
    transport.rs          NEW WsSink/WsStream, decode_frame, read_ws_message, encode_request [L06-05]
    pending.rs            NEW PendingRequests                                     [L06-06]
    client.rs             ObsClient, ObsSession, pub handshake(), run_client_task, dispatch_*
    connection.rs         ObsConnectionParams (+redacting Debug) + connect        [L06-21]
    requests.rs           typed request builders                                  [L06-20]
    events/
      mod.rs              ObsEvent (moved from client.rs; Other removed)          [L06-04, L06-08]
      decode.rs           EventPayload, translate_event (+ tests moved from client.rs)
    responses/            NEW typed response decoders                             [L06-03]
      mod.rs              scene_list, input_names, named_list, output_status, input_mute, input_volume
      names.rs            extract_resource_names, extract_string_array (was validation.rs)
      stats.rs            decode_stats (was ObsStats::from_response)
  server/
    obs_params.rs         NEW connection_params(&ConnectionConfig) (was ObsConnectionParams::from_config) [L06-21]
```

Dependency direction after split (arrows = "may import"):

```
cli, tui  -> ipc, snapshot, domain, error, config, support      (never obs)
server    -> obs, snapshot, domain, error, config, ipc, support
obs       -> domain, error, support, snapshot(stats struct only) (never config, server, ipc, tui, cli)
ipc       -> error, domain (no obs; snapshot optional, not required)
snapshot  -> serde, time only
domain    -> std, thiserror, error, support::validation
error     -> std, thiserror
```

Note on `snapshot` vs `ipc`: today `ipc` must not import `crate::obs` at all (`tests/dependency_boundaries.rs` `imports_obs_implementation`). Moving the snapshot out of `obs` does not require changing that rule. Do not loosen the ipc guard in this lane.

### Move table

| Item | From | To | Finding |
|---|---|---|---|
| `ObsctlError`, `impl exit_code`, its `#[cfg(test)] mod tests` | `src/domain/errors.rs` | `src/error.rs` | L06-02 |
| `type Result<T>` | `src/domain/result.rs` | `src/error.rs` | L06-02 |
| `ObsEvent` | `src/obs/client.rs:30-74` | `src/obs/events/mod.rs` | L06-04 |
| `EventPayload`, `translate_event`, helpers | `src/obs/event_decoder.rs` | `src/obs/events/decode.rs` | L06-04 |
| `dispatched` helper + `obs_event_*` tests | `src/obs/client.rs:476-760` | `src/obs/events/decode.rs` tests | L06-05 |
| `ES_*`, `EVENT_SUBSCRIPTIONS`, `read_hello`, `build_identify`, `await_identified` + 3 tests | `src/obs/client.rs:17-28, 192-243, 414-475` | `src/obs/identify.rs` | L06-05 |
| `WsSink`, `WsStream`, `decode_frame`, `read_ws_message`, `encode_request` + test | `src/obs/client.rs:117-123, 245-300` | `src/obs/transport.rs` | L06-05 |
| pending map ops (`fail_all_pending`, insert/remove/resolve) | `src/obs/client.rs:281-289, 310-393` | `src/obs/pending.rs` | L06-06 |
| `extract_resource_names`, `extract_string_array` | `src/obs/validation.rs` | `src/obs/responses/names.rs` | L06-03 |
| `ObsStats::from_response` + 2 tests | `src/obs/state.rs:101-118, 210-239` | `src/obs/responses/stats.rs` | L06-03 |
| inline JSON key reads | `src/server/snapshot_refresh.rs:213-245, 271-305, 340, 380-391`, `src/server/stats_poller.rs:58-102`, `src/server/command_executor.rs:354, 417-421` | `src/obs/responses/*` | L06-03 |
| `ObsSnapshot`, `SceneState`, `SceneProfileState`, `AudioState`, `ObsStats` struct, `ServerStatus` | `src/obs/state.rs` | `src/snapshot/*` | L06-10 |
| `ObsConnectionParams::from_config` + 14 `from_config_*` tests | `src/obs/connection.rs:28-44, 120-309` | `src/server/obs_params.rs` | L06-21 |
| `same_scene_profile_name` (x2), `MAX_HIDDEN_SCENES_PER_PROFILE` (x2), dedupe loop | `src/tui/model.rs:366-376`, `src/server/command_executor.rs:978-989`, `src/tui/daemon.rs:268`, `src/server/command_args.rs:59-101` | `src/domain/scene_profiles.rs` | L06-11 |
| `sanitize_target` / `sanitize_target_arg` bodies | `src/domain/parser.rs:425-427`, `src/cli/client_commands.rs:226-228` | `src/domain/names.rs::checked_target` | L06-13 |
| palette pieces | `src/domain/parser.rs`, `src/domain/command.rs` | `src/domain/palette/*` | L06-14 |
| `quote_argument`, opening-quote strip | `src/tui/completion.rs:69, 110-120` | `src/domain/palette/tokenizer.rs` | L06-15 |

### Migration order

Each step is one commit that builds and passes `cargo test --all-targets --all-features` and clippy `-D warnings`. Shims (`pub use`) keep old paths compiling for one step, then are deleted.

1. L06-26 guards (current code passes; locks purity in).
2. L06-01 bug fix (separate PR; behavior change).
3. L06-02 `crate::error` (batched import migration).
4. L06-04 `obs::events` -> L06-08 remove `Other` -> L06-05 split `client.rs` -> L06-06 `PendingRequests` -> L06-09 dead protocol items.
5. L06-03 `obs::responses` (+ server literal-key guard).
6. L06-22 step 1 golden snapshot test -> L06-10 `crate::snapshot`.
7. Independent, any order: L06-11, L06-12, L06-13, L06-20, L06-21, L06-16 step 1, L06-23, L06-24.
8. L06-14 `domain::palette` -> L06-15, L06-25, L06-19 -> L06-17.
9. Behavior changes needing owner sign-off: L06-07, L06-18.

## 5. Findings

Severity: high = wrong behavior on a realistic path or core boundary break; medium = boundary/duplication that causes shotgun surgery; low = local smell.

---

### L06-01 — Scene row-number resolution counts hidden scenes; TUI numbers only visible scenes

- Severity: high. Category: correctness / ddd-misplacement.
- Smell: Divergent knowledge of one rule (row numbering) split between presentation and server.
- Locations:
  - `src/domain/aliases.rs:146-159` (row fallback `entries.get(index - 1)`)
  - `src/server/state_store.rs:145-154` (`scene_aliases` maps every `snapshot.scenes` entry), `:684-696` (`alias_entries`, no `hidden`)
  - `src/server/command_executor.rs:233-235` (`resolve(&target, &entries)`)
  - `src/tui/model.rs:869-872` (`scenes()` returns `cached_visible_scenes`), `:1072-1076` (`filter(|sc| !sc.hidden)`)
  - `src/tui/widgets/name_list.rs:106-117` (`format!(" {:02} ", index + 1)` badge)
  - `README.md:48` ("Scenes marked hidden are left out of the list")
- Evidence: the daemon resolves `"2"` to the 2nd scene in the full list; the TUI labels `02` on the 2nd visible scene. The TUI does not translate numbers itself (grep: no digit handling outside `aliases.rs` besides vim count prefixes in `tui/input.rs`).
- Impact: with scenes `[A(hidden), B, C]`, row `02` shows `C` but `:scene 2` switches to `B` live.
- Recommendation (separate bug-fix PR, not a refactor; use TDD):
  1. Write failing unit test in `src/domain/aliases.rs` tests: entries `[A hidden, B, C]`; `resolve("1")` returns `B`; `resolve("A")` (by name) still returns `A`; `resolve("B")` returns `B`.
  2. Add `pub hidden: bool` to `domain::aliases::AliasEntry`; update the test helper `entry(...)` to default `false`.
  3. In `state_store.rs` `alias_entries`, take the hidden flag: scenes pass `s.hidden`, audio passes `false` (change the tuple iterator or add a second projection fn).
  4. In `resolve_with`, replace `entries.get(index - 1)` with `entries.iter().filter(|e| !e.hidden).nth(index - 1)`. Exact and case-insensitive name matching stays over all entries.
  5. Add a `tests/server_integration.rs` test: config with a hidden first scene, send `SetScene` target `"1"`, assert the fake OBS received `SetCurrentProgramScene` with the second scene's name.
  6. Update `MEMORY.md` line about row numbers to say "row number in the visible scene list", and the README palette text if it describes numbering.
- Technique: Introduce field + filter (bug fix).
- Target paths: `src/domain/aliases.rs`, `src/server/state_store.rs`.
- Effort: S. Risk: low; only the numeric fallback changes; exact names still win first.
- depends_on: none.
- Verify: `cargo test --lib domain::aliases`; `cargo test --lib server::state_store`; `cargo test --test server_integration`; `cargo test --test tui_session`.
- Flagged by: code-review, doubt-driven-development.
- Verifier: CONFIRMED. Traced end to end; `alias_entries` builds `AliasEntry{name, alias, shortcut}` only.

---

### L06-03 — OBS response JSON decoded in server; obs adapter returns raw `serde_json::Value`

- Severity: high. Category: boundary-violation (ACL leak).
- Smell: Feature Envy, Shotgun Surgery, Duplicate Code.
- Locations:
  - `src/obs/client.rs:93` `pub async fn request(&self, req: RequestData) -> Result<Value>`
  - `src/obs/validation.rs:1-151` (OBS response name extraction, not input validation)
  - `src/obs/state.rs:101-118` `ObsStats::from_response` (OBS keys in the shared snapshot module)
  - `src/server/snapshot_refresh.rs:213-245` (`extract_resource_names(.., "scenes", "sceneName")`, `"currentProgramSceneName"`), `:271-305` (`"profiles"`, `"sceneCollections"` list keys), `:340` (`"outputActive"`), `:380-391` (`"inputMuted"`, `"inputVolumeMul"`)
  - `src/server/stats_poller.rs:58-102` (`"outputActive"`, `"outputBytes"`, `"outputDuration"`)
  - `src/server/command_executor.rs:354` (`"outputActive"`), `:417-421` (`extract_resource_names` for scenes and inputs; duplicate of `snapshot_refresh.rs:214`)
- Evidence: c516762's own message says "obs-websocket field names stay inside `src/obs`". True for events, false for responses.
- Impact: any obs-websocket response schema change edits 3 server files.
- Recommendation:
  1. Create `src/obs/responses/mod.rs` (`pub mod`), move `src/obs/validation.rs` to `src/obs/responses/names.rs` with the same fn names; keep `pub mod validation { pub use super::responses::names::*; }` style shim (or `pub use`) in `obs/mod.rs` for one commit.
  2. Add `pub fn scene_list(resp: &Value) -> Result<Vec<String>>` and `pub fn current_program_scene(resp: &Value) -> Result<String>` reproducing `snapshot_refresh.rs:213-235` exactly (same `format!` error text). Switch `snapshot_refresh.rs` and `command_executor.rs:417-418`.
  3. Add `pub fn input_names(resp: &Value) -> Result<Vec<String>>` for `"inputs"/"inputName"`; switch `snapshot_refresh.rs:242` and `command_executor.rs:421`.
  4. Add `pub struct OutputStatus { pub active: Option<bool>, pub bytes: Option<u64>, pub duration_ms: Option<u64> }` and `pub fn output_status(resp: &Value) -> OutputStatus`. Replace the four `"outputActive"` reads and the bytes/duration reads. Keep each caller's fallback (`unwrap_or`, `?`, `.ok()`) at the call site.
  5. Add `pub fn named_list(resp: &Value, list_key: &str, current_key: &str)` for profiles/collections (`snapshot_refresh.rs:271-305`); the key strings move into `obs::responses` as consts.
  6. Add `pub fn input_muted(resp) -> Option<bool>` and `pub fn input_volume_mul(resp) -> Option<f64>`.
  7. Move `ObsStats::from_response` body to `responses::stats::decode_stats(&Value) -> ObsStats`, move its two tests; update callers (grep `from_response`).
  8. Add a guard test in `tests/dependency_boundaries.rs`: production source under `src/server/` (use existing `production_source` helper that strips comments and `#[cfg(test)]`) must not contain the literals `"sceneName"`, `"inputName"`, `"outputActive"`, `"outputBytes"`, `"outputDuration"`, `"currentProgramSceneName"`, `"inputMuted"`, `"inputVolumeMul"`. Server unit tests that build `json!` fixtures stay allowed because test modules are stripped.
- Technique: Extract Module, Move Function, Introduce Parameter Object.
- Target paths: `src/obs/responses/{mod,names,stats}.rs`, `src/server/snapshot_refresh.rs`, `src/server/stats_poller.rs`, `src/server/command_executor.rs`.
- Effort: M. Risk: medium; malformed-payload error text must stay byte-identical (copy `format!` strings).
- depends_on: none (can precede or follow L06-04).
- Verify: `cargo test --lib obs::`; `cargo test --lib server::`; `cargo test --test server_integration`; `cargo test --test obs_client_integration`; `cargo test --test dependency_boundaries`.
- Flagged by: strategic-ddd, architecture-patterns, refactoring-guru.
- Verifier: CONFIRMED. All cited key reads found by grep at the cited lines.

---

### L06-02 — `ObsctlError` and `Result` are a crate-wide app error living in `domain`

- Severity: medium (adjusted from high). Category: ddd-misplacement.
- Smell: misplaced module; Lazy Class (`domain/result.rs` is one line).
- Locations: `src/domain/errors.rs:3-108` (enum + `exit_code`), `:110-326` tests; `src/domain/result.rs:1`.
- Evidence: variants include `ServerUnavailable{socket_path}`, `IpcConnectionFailed`, `IpcProtocolError`, `IpcTimeout{seconds}`, `DumpConfigFailed`, `ServiceInstallFailed`, `Io(#[from] std::io::Error)`. 17 files under `src/` import `domain::errors`; 23 import `domain::result`/`result::Result`.
- Impact: "domain" is the dumping ground for every infrastructure failure; misleads agents enforcing domain purity.
- Recommendation (public names, variants, Display, exit codes, `OBSCTL_ERROR_VARIANT_COUNT` unchanged):
  1. Create `src/error.rs` with `ObsctlError`, `impl ObsctlError { exit_code }`, the full test module, and `pub type Result<T> = std::result::Result<T, ObsctlError>;`. Add `pub mod error;` to `src/lib.rs`.
  2. Replace `src/domain/errors.rs` body with `pub use crate::error::ObsctlError;` and `src/domain/result.rs` with `pub use crate::error::Result;`.
  3. Migrate imports one top-level module per commit: `ipc`, `service`, `config`, `obs`, `server`, `cli`, `tui`, `support`, `runtime`, `domain`. Patterns: `crate::domain::errors::ObsctlError` -> `crate::error::ObsctlError`; `crate::domain::result::Result` -> `crate::error::Result`; `domain::{errors::ObsctlError, result::Result}` -> `error::{ObsctlError, Result}`. Also `tests/*.rs` using `obsctl_rs::domain::errors`.
  4. Delete shims and `pub mod errors; pub mod result;` from `src/domain/mod.rs`.
  5. Do not edit matcher fixture strings in `tests/dependency_boundaries.rs` unless they reference `domain::result` as a real path; they are matcher self-tests.
  6. Update CLAUDE.md "Public contracts change as one unit" and the module table (`domain::errors::ObsctlError` -> `error::ObsctlError`); update doc links such as `src/domain/names.rs:13`.
  7. Optional later: domain-local error enums (`ResolveError`, `PaletteParseError`) with `From` into `ObsctlError`.
- Technique: Move Module + transitional re-export, then Inline shim.
- Target paths: `src/error.rs`, `src/lib.rs`, `src/domain/mod.rs`.
- Effort: M. Risk: mechanical, many files; batch so each commit builds.
- depends_on: L06-26 (so the guard allow-list includes `crate::error` from the start).
- Verify: `cargo test --all-targets --all-features` after each batch; `cargo test --lib error::`; `cargo test --test dependency_boundaries`; clippy `-D warnings`.
- Flagged by: refactoring-guru, strategic-ddd.
- Verifier: ADJUSTED. Import counts were swapped (17 errors / 23 result, not 23/17). Severity lowered to medium: placement smell, no behavior defect.

---

### L06-04 — `ObsEvent` lives in restricted `obs::client`; `client <-> event_decoder` cycle

- Severity: medium. Category: boundary-violation.
- Smell: Inappropriate Intimacy; cyclic module dependency.
- Locations: `src/obs/client.rs:11` (imports `event_decoder`), `:30-74` (`pub enum ObsEvent`); `src/obs/event_decoder.rs:11` (`use crate::obs::client::ObsEvent;`); `src/obs/connection.rs:6`; `src/server/state_store.rs:15`; `src/server/obs_event_adapter.rs:3`; `src/server/daemon.rs:11` (needs `ObsClient`, legit).
- Evidence: two server files import the restricted implementation module only to name the event type.
- Impact: cannot tighten the rule to "only daemon/supervisor import `obs::client`".
- Recommendation:
  1. Create `src/obs/events/mod.rs`; move `ObsEvent` with docs verbatim.
  2. Move `src/obs/event_decoder.rs` to `src/obs/events/decode.rs` (keep `pub(crate)` on `EventPayload`, `translate_event`).
  3. `src/obs/mod.rs`: add `pub mod events;`, remove `mod event_decoder;`.
  4. In `client.rs`: `pub use crate::obs::events::ObsEvent;` (shim for `tests/obs_client_integration.rs:16,421` and `tests/server_integration.rs:2540`), import decode from `events::decode`.
  5. Switch `src/server/state_store.rs:15`, `src/server/obs_event_adapter.rs:3`, `src/server/snapshot_refresh.rs` (uses `ObsEvent` in `spawn_event_pump`), `src/server/obs_supervisor.rs:12-15`, `src/obs/connection.rs:6`, and the two integration tests to `obs::events::ObsEvent`; then delete the shim.
  6. Extend `tests/architecture_boundaries.rs`: production files outside `src/obs/**`, `src/server/daemon.rs`, `src/server/obs_supervisor.rs`, `src/server/snapshot_refresh.rs`, `src/server/stats_poller.rs`, `src/server/command_executor.rs` must not import `obs::client` (check with grep which server files need `ObsClient` before writing the list).
- Technique: Move Type / Extract Module.
- Target paths: `src/obs/events/mod.rs`, `src/obs/events/decode.rs`.
- Effort: S. Risk: low; path change only.
- depends_on: L06-26.
- Verify: `cargo test --lib obs::`; `cargo test --test obs_client_integration`; `cargo test --test server_integration`; `cargo test --test architecture_boundaries`.
- Flagged by: refactoring-guru, rust-systems-contracts.
- Verifier: CONFIRMED. Added `connection.rs:6` and `snapshot_refresh.rs` to the import list; allow-list in step 6 must be built from a grep of who uses `ObsClient`.

---

### L06-05 — `obs/client.rs` mixes handshake, transport, request loop; hosts decoder tests

- Severity: medium. Category: god-file (by responsibility, not size).
- Smell: Divergent Change; misplaced tests; routine doing more than its name (`handshake` also spawns the task and fetches `GetVersion`).
- Locations: `src/obs/client.rs:17-28` (subscription mask), `:30-74` (ObsEvent), `:117-123` (ws aliases), `:136-190` (`handshake`), `:192-243` (`read_hello`, `build_identify`, `await_identified`), `:245-300` (frame codec, `fail_all_pending`), `:302-411` (task loop, dispatch), `:414-760` tests (`dispatched` at 480 + ~22 event tests).
- Evidence: `src/obs/event_decoder.rs` has no `#[cfg(test)]` module; its behavior is tested via `client.rs::dispatched`, which calls `dispatch_event` (a `client.rs` fn) through a Tokio runtime.
- Recommendation (after L06-04):
  1. Move the event tests to `src/obs/events/decode.rs` tests. Rewrite the helper as `fn decoded(data: Value) -> Option<ObsEvent> { EventPayload::parse(data).and_then(translate_event) }`; keep assertions identical.
  2. Keep one test in `client.rs` that drives `dispatch_event` through a channel (covers the send path) — use the old `dispatched` helper for that single test.
  3. Create `src/obs/transport.rs`: `WsSink`, `WsStream`, `decode_frame`, `read_ws_message`, `encode_request` (all `pub(crate)`), plus `encode_request_wraps_the_request_in_an_op_six_frame`.
  4. Create `src/obs/identify.rs` (name chosen to avoid clashing with `client::handshake`): `ES_*`, `EVENT_SUBSCRIPTIONS`, `read_hello`, `build_identify`, `await_identified`, and `pub(crate) async fn identify(sink: &mut WsSink, stream: &mut WsStream, password: Option<&str>) -> Result<String>` returning the obs-websocket version (body = `client.rs:144-154`). Move the three identify tests.
  5. In `client.rs`, extract `async fn fetch_obs_version(client: &ObsClient) -> Result<String>` from `:176-182`; `handshake` becomes identify -> spawn `run_client_task` -> `fetch_obs_version`.
  6. Keep `pub async fn obs::client::handshake(sink, stream, password, event_tx, request_timeout_ms)` signature unchanged (used by `tests/obs_client_integration.rs` and `obs/connection.rs`).
- Technique: Extract Module, Move Function, Extract Function.
- Target paths: `src/obs/transport.rs`, `src/obs/identify.rs`, `src/obs/client.rs`, `src/obs/events/decode.rs`.
- Effort: M. Risk: low; private fns move, public API same.
- depends_on: L06-04.
- Verify: `cargo test --lib obs::`; `cargo test --test obs_client_integration`; `cargo test --test server_integration`.
- Flagged by: refactoring-guru, code-perfection.
- Verifier: ADJUSTED. Tests exercise `dispatch_event`, so one channel-path test must stay in `client.rs`. Renamed proposed `handshake.rs` to `identify.rs`.

---

### L06-07 — OBS client loop blocks on the event channel (plausible)

- Severity: medium. Category: concurrency. Verdict level: PLAUSIBLE (reasoned, not reproduced).
- Smell: head-of-line blocking (temporal coupling).
- Locations: `src/obs/client.rs:312-356` (single `select!`), `:403-411` (`event_tx.send(event).await`); `src/server/obs_supervisor.rs:277` (channel capacity 64); `src/server/snapshot_refresh.rs:184-203` (consumer awaits `state.apply_event(...)` per event).
- Evidence: an event frame parks the client task on `send().await` when the 64-slot channel is full; while parked it reads no `RequestResponse` frames. `InputVolumeMeters` arrives ~60 Hz. The consumer takes the state-store lock per event.
- Impact: spurious `RequestTimeout` for commands under load.
- Recommendation (behavior change; ship alone, with a test):
  1. In `dispatch_event`, for `ObsEvent::InputVolumeMeters` use `event_tx.try_send(event)` and drop on `TrySendError::Full` (next frame supersedes). Keep `send().await` for state-changing events.
  2. Add a `tests/obs_client_integration.rs` test: fake OBS floods meter events, receiver not drained, a concurrent `GetVersion` request completes within the request timeout. Use the fake server's explicit readiness handles, no sleeps.
- Technique: concurrency fix (not a refactor).
- Target paths: `src/obs/client.rs` (or `src/obs/events/` dispatch after L06-05).
- Effort: S. Risk: fewer meter updates under backpressure only.
- depends_on: L06-08.
- Verify: `cargo test --test obs_client_integration`; `cargo test --test server_integration`.
- Flagged by: rust-systems-contracts, code-review.
- Verifier: CONFIRMED as plausible. Note: "every unknown OBS event" is limited to the subscribed categories in `EVENT_SUBSCRIPTIONS` (`client.rs:26-27`).

---

### L06-10 — `ObsSnapshot` published language and `ServerStatus` live inside the OBS adapter

- Severity: medium. Category: ddd-misplacement.
- Smell: Inappropriate Intimacy; misplaced shared kernel.
- Locations: `src/obs/state.rs:1-239`; doc admission at `:120-129`; `ServerStatus` at `:198-207`; users: `src/tui/{model,actions,completion,event_applier,mouse}.rs`, `src/tui/widgets/{audio,logs,scenes}.rs`, `src/server/state_store.rs`, `src/server/command_executor.rs:39,192`, `src/ipc/protocol.rs:909` (test module only), `tests/tui_session.rs`, `tests/tui_widget_rendering.rs`.
- Evidence: TUI depends on module `crate::obs` (which contains the WebSocket client); only `obs::client` is guarded. `ServerStatus{pid, uptime_seconds, socket_path, client_count, ...}` is daemon status, not OBS state.
- Recommendation:
  1. Precondition: L06-22 step 1 golden test.
  2. Create `src/snapshot/{mod,scenes,audio,stats,server_status}.rs` and `pub mod snapshot;` in lib.rs. Move types verbatim, keep all serde attributes and field order.
  3. Replace `src/obs/state.rs` with `pub use crate::snapshot::*;` and move `ObsStats::from_response` out per L06-03.
  4. Migrate imports listed above to `crate::snapshot::...`.
  5. Delete the shim; update CLAUDE.md module table ("`obs::state` ... shared with clients" -> `snapshot`) and the `SceneProfileState` doc.
  6. Tighten `tests/architecture_boundaries.rs`: `src/cli` and `src/tui` must not import `crate::obs` at all (reuse `imports_obs_implementation`-style matcher).
- Technique: Extract Module + Move Type, transitional re-export.
- Target paths: `src/snapshot/*`, `src/obs/state.rs`, `src/lib.rs`.
- Effort: M. Risk: low-medium; JSON shape must not change (golden test proves it).
- depends_on: L06-22 (step 1), L06-03 (for `from_response`).
- Verify: golden test; `cargo test --test ipc_integration`; `cargo test --test tui_session`; `cargo test --test tui_widget_rendering`; `cargo test --test server_integration`; `cargo test --test architecture_boundaries`.
- Flagged by: strategic-ddd, architecture-patterns.
- Verifier: CONFIRMED. `ipc/protocol.rs:909` is inside `#[cfg(test)]` (line 906), so the ipc guard is not violated today; leave the ipc rule as is.

---

### L06-11 — Scene-profile rules duplicated across tui, server, config

- Severity: medium. Category: duplication.
- Smell: Duplicate Code, Shotgun Surgery.
- Locations: `src/tui/model.rs:366-376` and `src/server/command_executor.rs:978-989` (two `same_scene_profile_name` fns); `src/config/model.rs:108-114` (same rule inline via `normalized_name`); `src/tui/daemon.rs:262-268` and `src/server/command_args.rs:59-66` (`MAX_HIDDEN_SCENES_PER_PROFILE = 128` twice); `src/server/command_args.rs:88-100` (dedupe via `to_ascii_lowercase`).
- Recommendation:
  1. In `src/domain/scene_profiles.rs` add `pub const MAX_HIDDEN_SCENES_PER_PROFILE: usize = 128;` (move the rationale doc from `command_args.rs:59-65`), `pub fn same_scene_profile_name(a: &str, b: &str) -> bool` (body from `command_executor.rs:984-989`), `pub fn dedupe_scene_names(names: impl IntoIterator<Item = String>) -> Vec<String>` keyed on `normalized_name`, first spelling wins.
  2. Delete the two local fns; import the domain fn. Replace `config/model.rs:111-114` comparison with `same_scene_profile_name`.
  3. `tui/daemon.rs` and `server/command_args.rs` import the const.
  4. `command_args` keeps its own validation + `CommandParseError` messages, then calls `dedupe_scene_names`. Check: `to_ascii_lowercase` of a validated+trimmed name equals `normalized_name` output; confirm by reading `normalized_name` in `domain/names.rs` before swapping.
  5. Unit tests in `scene_profiles.rs`: case/whitespace fold; unusable never matches; first spelling kept.
- Technique: Move Function, Pull Up constant into domain.
- Effort: S. Risk: low.
- depends_on: none.
- Verify: `cargo test --lib domain::scene_profiles`; `cargo test --lib server::`; `cargo test --lib tui::`; `cargo test --lib config::`; `cargo test --test server_integration`; `cargo test --test tui_session`.
- Flagged by: refactoring-guru, strategic-ddd.
- Verifier: CONFIRMED.

---

### L06-12 — Volume percent is a primitive `u8` re-checked in seven places

- Severity: medium. Category: code-smell.
- Smell: Primitive Obsession, Duplicate Code.
- Locations: `src/domain/volume.rs:14-24` (doc: callers must impose the upper bound); `src/domain/parser.rs:441-459` (`parsed > 100`); `src/domain/command.rs` (`SetVolume{percent: u8}`); `src/tui/daemon.rs:249-260` (`checked_volume`); `src/server/command_args.rs:103-117` (`percent <= 100`); `src/cli/router.rs:607-615`; `src/cli/args.rs:91` (clap range); `src/tui/model.rs:1125-1132` (`clamp(0, 100)`); `src/tui/actions.rs:671` (`clamp(0, 100)`).
- Recommendation:
  1. In `domain/volume.rs` add `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct VolumePercent(u8);` with `pub const MAX: u8 = 100`, `pub fn new(u8) -> Option<Self>`, `impl TryFrom<u64>`, `pub fn get(self) -> u8`, `pub fn offset(self, delta: i16) -> Self` (clamped), `pub fn to_multiplier(self) -> f64` (delegates to `percent_to_mul`). Unit tests.
  2. Change `Command::SetVolume { percent: VolumePercent }`; parser builds it, keeping its exact error messages.
  3. `tui/daemon::checked_volume` becomes unreachable: delete it; if `tui.daemon.volume_out_of_range` has no other user, remove from `locales/en.yml` and `contrib/locales/uk.yml` together.
  4. `server/command_args::required_u8_percentage` returns `VolumePercent` (same message); `cli/router.rs` uses `VolumePercent::new` (same message).
  5. `tui/model::adjusted_focused_volume` and `tui/actions.rs:671` use `VolumePercent::offset` or `new` where semantics match (verify `actions.rs:671` computes from steps, not from a current value, before swapping).
  6. IPC payload stays a plain integer (no wire change).
- Technique: Replace Data Value with Object.
- Effort: M. Risk: low-medium; per-entry-point error text must stay identical.
- depends_on: none (easier after L06-14).
- Verify: `cargo test --lib domain::`; `cargo test --lib tui::`; `cargo test --test cli_integration`; `cargo test --test server_integration`; `cargo test --test tui_session`; `cargo test --lib localization`.
- Flagged by: code-perfection, refactoring-guru.
- Verifier: ADJUSTED. Added `tui/actions.rs:671`.

---

### L06-13 — Target names re-validated; identical sanitize helpers in parser, CLI, TUI

- Severity: medium. Category: duplication.
- Smell: Duplicate Code, Primitive Obsession.
- Locations: `src/domain/parser.rs:425-427` (`sanitize_target`); `src/cli/client_commands.rs:226-228` (`sanitize_target_arg`, same body); `src/tui/daemon.rs:144-146` (third wrapper returning `String`), `:245-248` (`checked_target`), `:94-97` (re-validates parser output); `src/domain/command.rs` (`target: String`).
- Evidence: both first two bodies are `checked_name(value).map_err(|error| ObsctlError::CommandParseError(format!("target {error}")))`.
- Recommendation:
  1. Minimal (S): add `pub fn checked_target(value: &str) -> crate::error::Result<String>` (or `domain::result::Result` before L06-02) to `src/domain/names.rs` with that body. `parser.rs` and `cli/client_commands.rs` call it; keep `cli::client_commands::sanitize_target_arg` as a thin `pub(crate)` forwarder only if other callers need the name, else replace callers (its unit tests at `:314-330` move to `names.rs`).
  2. Optional (M): `pub struct TargetName(String)` in `names.rs` (`parse`, `as_str`, `Display`, `into_inner`); `Command` variants carry it; `tui/daemon::command_to_payload` stops re-validating. Keep server-side validation in `command_args` (real trust boundary) and `obs::requests` validation (defense in depth).
- Technique: Extract Function into domain; Introduce Value Object.
- Effort: S (minimal). Risk: low.
- depends_on: none (L06-02 only changes the import path).
- Verify: `cargo test --lib domain::`; `cargo test --lib tui::daemon`; `cargo test --lib cli::`; `cargo test --test cli_integration`.
- Flagged by: clean-code-guard, code-perfection.
- Verifier: ADJUSTED. Added the third copy at `tui/daemon.rs:144-146`; dependency on L06-02 dropped (not needed).

---

### L06-14 — `domain::parser`/`domain::command` are the TUI palette language under generic names

- Severity: medium. Category: naming / divergent change.
- Smell: Divergent Change; misleading names.
- Locations: `src/domain/parser.rs:8-43` (prefix rules, used by `config/model.rs`, `config/schema.rs`), `:45-66` (`ArgumentKind`), `:68-337` (`PALETTE_COMMANDS` table, const canonical names), `:339-351, 461-524` (`Token`, `tokenize`), `:353-459` (`parse`, `find_spec`, `argument_kind`, arg builders), `:526-999` tests (`use super::*;` at `:638`, after helpers); `src/domain/command.rs:1-53` (`Help`, `Quit`, `Themes` are UI-only).
- Callers: `src/tui/{app,completion,daemon,model}.rs`, `src/config/{model,schema}.rs`.
- Recommendation:
  1. Create `src/domain/palette/` with `mod.rs` (re-exports: `parse`, `Command`, `ArgumentKind`, `argument_kind`, `CANONICAL_PALETTE_COMMANDS`, `PALETTE_PREFIXES`, `DEFAULT_PALETTE_PREFIX`, `is_supported_palette_prefix`, `palette_prefix_or_default`), `command.rs`, `prefix.rs`, `vocabulary.rs`, `tokenizer.rs` (`Token` fields `pub(super)`), `arguments.rs`, `parse.rs`.
  2. Split tests: table-driven tests -> `vocabulary.rs`; tokenizer/quote tests -> `tokenizer.rs`; `parse_*` -> `parse.rs`. Put `use super::*;` at the top of each test module.
  3. Leave `src/domain/parser.rs` = `pub use super::palette::*;` and `src/domain/command.rs` = `pub use super::palette::Command;`; migrate the six callers; delete shims and update `domain/mod.rs`.
  4. Update CLAUDE.md domain row (`parser` -> `palette`) and the `parser.rs:79` doc comment.
- Technique: Extract Module, Rename Module, Move Function.
- Effort: M. Risk: low.
- depends_on: none.
- Verify: `cargo test --lib domain::`; `cargo test --lib tui::`; `cargo test --lib config::`; `cargo test --test tui_session`; `cargo test --test config_compatibility`.
- Flagged by: refactoring-guru, strategic-ddd.
- Verifier: CONFIRMED.

---

### L06-17 — Palette parse errors are untranslated English shown in a translated frame

- Severity: medium. Category: api-contract / i18n convention.
- Smell: Primitive Obsession (stringly-typed errors).
- Locations: `src/domain/parser.rs:353-459, 471-524` (`format!` error strings: unknown command, arity, volume, unterminated quote); `src/tui/daemon.rs:48-51` (`t!("tui.daemon.reply_error", error = e)`), `:74-76`; `src/domain/aliases.rs:16-19, 26-30` (`ConfigInvalid(format!(...))`).
- Evidence: CLAUDE.md "No user-facing string literals"; with `uk` locale the frame is Ukrainian and the body English.
- Recommendation (domain stays free of `t!`):
  1. After L06-14, add `src/domain/palette/error.rs`: `pub enum PaletteParseError { Empty, UnknownCommand(String), WrongArity{command: &'static str, expected: usize, got: usize}, UnterminatedQuote, QuotedVolume, VolumeNotInteger(String), VolumeOutOfRange(u64), InvalidTarget(ValidationError), InvalidCommandName(ValidationError) }` — derive the exact variant set by reading every error site; `Display` reproduces current English byte-for-byte; `impl From<PaletteParseError> for ObsctlError` -> `CommandParseError(display)`.
  2. Internal fns return `Result<_, PaletteParseError>`; add `pub fn parse_typed(input) -> Result<Command, PaletteParseError>`; keep `pub fn parse` returning `ObsctlError` (wraps `parse_typed`).
  3. `tui/daemon.rs` calls `parse_typed` and renders each variant via new keys `tui.palette.error.*` in `locales/en.yml` (same English) and `contrib/locales/uk.yml`; the key-parity test in `src/localization.rs` tests enforces both files.
  4. Leave `ObsctlError` Display English: it is the IPC/`--json` message contract (README tables).
- Technique: Replace Type Code with typed error enum.
- Effort: L. Risk: medium; visible message text in tests must stay.
- depends_on: L06-14.
- Verify: `cargo test --lib domain::`; `cargo test --lib localization`; `cargo test --lib tui::daemon`; `cargo test --test tui_session`.
- Flagged by: code-complete, api-and-interface-design.
- Verifier: ADJUSTED. Dropped the `cli/router.rs:244` citation (that line formats an `io::Error`, not `ObsctlError`); `errors.rs` Display kept out of scope by design.

---

### L06-26 — Domain and thin-client guards are deny-lists

- Severity: medium. Category: build-tooling / fitness function.
- Smell: Missing fitness function.
- Locations: `tests/dependency_boundaries.rs:21-38` (`domain_does_not_import_ipc_protocol_or_obs_client_types` rejects only ipc::protocol + obs::client), `:281-297` (matchers); `tests/architecture_boundaries.rs:6-20` (cli/tui reject only obs::client).
- Evidence: domain production imports today are only `std`, `thiserror`, `super::`, `crate::domain::*`, `crate::support::validation` (grep). Nothing stops `use crate::config` or `use tokio` in domain, or `obs::connection` in tui.
- Recommendation (do first; current code passes):
  1. Add `domain_imports_only_allowed_modules` in `tests/dependency_boundaries.rs`: every production `use` in `src/domain` must start with `std::`, `core::`, `thiserror`, `super::`, `self::`, `crate::domain::`, `crate::support::validation`, or `crate::error` (pre-allow for L06-02). Reuse `extract_imports` / production-source helpers.
  2. Add a substring scan of `src/domain` production source: no `crate::(cli|config|ipc|obs|server|service|tui|runtime|snapshot)::` (catches fully-qualified paths, per CLAUDE.md caveat).
  3. In `tests/architecture_boundaries.rs` add `cli_and_tui_import_only_obs_state`: any `crate::obs` import from `src/cli`/`src/tui` must be `obs::state` (becomes "no `crate::obs`" after L06-10).
  4. After L06-21 add `obs_does_not_import_config`.
  5. Add matcher self-tests like the existing `import_matchers_catch_direct_and_grouped_boundary_violations`.
- Technique: add allow-list architecture test.
- Effort: S. Risk: none.
- depends_on: none.
- Verify: `cargo test --test dependency_boundaries`; `cargo test --test architecture_boundaries`.
- Flagged by: architecture-patterns.
- Verifier: CONFIRMED.

---

### L06-06 — Pending-request map is a primitive data clump; magic numbers

- Severity: low (adjusted from medium). Category: code-smell.
- Smell: Primitive Obsession, Data Clumps, Magic Number.
- Locations: `src/obs/client.rs:285` (`fail_all_pending` signature), `:310` (map decl), `:331` (insert), `:334-337` (cancel), `:361` (dispatch signature), `:382-391` (resolve), `:158-159` (capacities `64`), `:227` (`rpc_version: 1`); `src/obs/connection.rs:10-15` (ms `u64`); `src/server/obs_supervisor.rs:277` (`64`).
- Recommendation:
  1. New `src/obs/pending.rs`: `pub(crate) struct PendingRequests(HashMap<String, oneshot::Sender<Result<Value>>>)` with `insert`, `cancel(&str)`, `resolve(RequestResponseData)` (body of `client.rs:382-391`), `fail_all(&str)`.
  2. Replace the map spellings in `run_client_task`/`dispatch_message`.
  3. Consts: `REQUEST_CHANNEL_CAPACITY`, `CANCEL_CHANNEL_CAPACITY` (64) in `client.rs`; `OBS_RPC_VERSION: u32 = 1` in `identify.rs`; `OBS_EVENT_CHANNEL_CAPACITY` (64) in `obs_supervisor.rs`.
  4. Optional: `Duration` timeouts inside `ObsClient`; keep `handshake(.., request_timeout_ms: u64)` signature.
  5. Unit tests for `PendingRequests` (success -> data or `Null`; failure -> `ObsRequestFailed(comment | "code N")`; `fail_all` drains; `cancel` removes).
- Technique: Extract Class; Replace Magic Number with Symbolic Constant.
- Effort: S. Risk: low.
- depends_on: L06-05.
- Verify: `cargo test --lib obs::`; `cargo test --test obs_client_integration`.
- Flagged by: code-complete, refactoring-guru.
- Verifier: ADJUSTED. Severity lowered: local smell, invariants currently hold.

---

### L06-08 — `ObsEvent::Other` forwards raw JSON that no consumer reads

- Severity: low. Category: dead-code.
- Smell: Speculative Generality.
- Locations: `src/obs/client.rs:70-73`; `src/obs/event_decoder.rs:186-191`; `src/server/obs_event_adapter.rs:61, 95, 157` (all None/false), tests `:200, :319, :374`; `src/server/state_store.rs:486` (false).
- Recommendation:
  1. In `events/decode.rs`, `_` arm: `tracing::debug!(event_type = %payload.event_type, "ignoring unhandled OBS event"); return None;`.
  2. Delete `Other` and its arms in `obs_event_adapter.rs` and `state_store.rs`.
  3. Delete the three adapter tests building `Other`; add a decode test: `translate_event` of an unhandled type returns `None`.
  4. Observable IPC/log output unchanged (consumers already ignored it; `log_obs_event` uses `describe_obs_event` which returned `None`).
- Technique: Remove dead variant.
- Effort: S. Risk: low.
- depends_on: L06-04.
- Verify: `cargo test --lib server::obs_event_adapter`; `cargo test --lib obs::`; `cargo test --test server_integration`.
- Flagged by: clean-code-guard.
- Verifier: CONFIRMED.

---

### L06-09 — Unused obs-websocket protocol items

- Severity: low. Category: dead-code.
- Locations: `src/obs/protocol.rs:7` (`OPCODE_REIDENTIFY`), `:11-12` (`OPCODE_REQUEST_BATCH`, `OPCODE_REQUEST_BATCH_RESPONSE`), `:44-48` (`IdentifiedData`).
- Evidence: grep over `src/` and `tests/` finds no other users. They are `pub`, so rustc/clippy stay quiet.
- Recommendation:
  1. Delete the four items.
  2. Optional after L06-05: narrow remaining protocol items to `pub(crate)` except those used by integration tests (grep `tests/` first).
  3. Do not touch `tests/support/fake_obs_server.rs` constants: an independent copy cross-checks the real client.
- Technique: Remove Dead Code. Effort: S. Risk: none. depends_on: none.
- Verify: `cargo clippy --all-targets --all-features -- -D warnings`; `cargo test --test obs_client_integration`.
- Flagged by: clean-code-guard.
- Verifier: CONFIRMED.

---

### L06-15 — Palette quoting (inverse of `tokenize`) lives in `tui::completion`

- Severity: low (adjusted from medium). Category: duplication / misplacement.
- Smell: Feature Envy, Divergent Change.
- Locations: `src/tui/completion.rs:69` (opening-quote strip), `:110-120` (`quote_argument`); `src/domain/parser.rs:471-524` (`tokenize`).
- Evidence: two halves of one grammar in two modules. The whitespace difference (`is_whitespace` vs `' ' | '\t'`) is harmless today because quoting a name with other whitespace still yields one token. cfe3b3c already added a round-trip test in `completion.rs`.
- Recommendation:
  1. Move `quote_argument` to `domain/palette/tokenizer.rs` (or `parser.rs` before L06-14) as `pub fn`, unchanged body.
  2. Add `pub fn strip_open_quote(prefix: &str) -> &str` for `completion.rs:69`.
  3. Move the existing round-trip test with it; extend inputs to `["Main", "Cam 1", "Cam\t2", "Cam \"A\"", "a\\b", "it's"]`, each `tokenize(&quote_argument(n))` = one token equal to `n`.
- Technique: Move Function. Effort: S. Risk: none.
- depends_on: L06-14 (optional).
- Verify: `cargo test --lib domain::`; `cargo test --lib tui::completion`.
- Flagged by: refactoring-guru.
- Verifier: ADJUSTED. "Disagrees on whitespace" is not a live defect; a round-trip test already exists. Severity lowered.

---

### L06-16 — Three overlapping "resource kind" enums, two named `ResourceKind`

- Severity: low. Category: naming (ubiquitous language).
- Locations: `src/domain/names.rs:30-68` (`ResourceKind{Scene, AudioInput}`); `src/tui/widgets/logs.rs:110-116` (`pub(crate) enum ResourceKind{Scene, Audio, Profile, Collection}`); `src/domain/parser.rs:50-66` (`ArgumentKind`).
- Recommendation:
  1. Rename the tui enum to `HighlightKind` (local); no behavior change.
  2. Optional, after L06-14: extend domain `ResourceKind` with `Profile`, `SceneCollection` and express `ArgumentKind` via it, with completion tests.
- Technique: Rename Type. Effort: S. Risk: none.
- Verify: `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`.
- Flagged by: strategic-ddd. Verifier: CONFIRMED.

---

### L06-18 — Alias resolution classifies a bad typed target as `ConfigInvalid`

- Severity: low. Category: error-handling.
- Locations: `src/domain/aliases.rs:14-19` (`normalized_token` -> `ConfigInvalid("alias or shortcut ...")`), `:129` (applied to the user's target), `:180` (applied to each entry), test `:316-323` pins `resolve("main\t")` -> `ConfigInvalid`; contrast `src/domain/scene_profiles.rs:57-72` (drops unusable names).
- Evidence and limits: the entry path is effectively unreachable: scene/input names are validated when the snapshot is built (`obs/validation.rs:72`, `server/snapshot_refresh.rs:229`) and aliases at config load. The server also validates targets first (`server/command_args.rs:42`), so the daemon path never hits this. Real exposure: direct library callers and the misleading test-pinned classification.
- Recommendation (behavior change, owner sign-off, change as one unit per CLAUDE.md):
  1. Map target validation failure to `CommandParseError` via `names::checked_target` (L06-13).
  2. Optionally `let Ok(value) = normalized_name(value) else { continue };` in `unique_case_insensitive_match` to match `SceneVisibility` policy.
  3. Update test `:316-323`; check README IPC Error Codes table.
- Technique: not a refactor. Effort: S. Risk: changes error code in an edge case.
- depends_on: L06-13.
- Verify: `cargo test --lib domain::aliases`; `cargo test --test server_integration`; `cargo test --test cli_integration`.
- Flagged by: clean-code-guard, code-review.
- Verifier: ADJUSTED. "One odd OBS scene name breaks all lookups" is not reachable (entries pre-validated); kept only the classification issue.

---

### L06-19 — `resolve`/`resolve_audio` middle-man wrappers and kind switch

- Severity: low. Category: code-smell.
- Smell: Middle Man; switch on type code.
- Locations: `src/domain/aliases.rs:94-103` (wrappers), `:151` (`kind == ResourceKind::Scene`); callers `src/server/command_executor.rs:235` and the audio resolve site (grep `resolve_audio`).
- Recommendation:
  1. Add `ResourceKind::numbers_rows(self) -> bool` in `names.rs` (Scene true, AudioInput false).
  2. Extract `fn resolve_row_number<'a>(trimmed: &str, entries: &'a [AliasEntry]) -> Option<&'a AliasEntry>` from `:151-159` (includes L06-01 filter).
  3. Optional: single `pub fn resolve(target, entries, kind)`; migrate callers; delete wrappers. Keep wrappers if the reviewer of the change prefers named entry points (Hyrum risk is internal only).
- Technique: Extract Function; move behavior into enum. Effort: S. Risk: none.
- depends_on: L06-01.
- Verify: `cargo test --lib domain::aliases`; `cargo test --test server_integration`.
- Flagged by: refactoring-guru. Verifier: CONFIRMED.

---

### L06-20 — Name-validation rule re-spelled instead of `domain::names::checked_name`

- Severity: low. Category: duplication (knowledge).
- Locations (resource-name sites): `src/obs/event_decoder.rs:68`, `src/obs/validation.rs:72`, `src/obs/requests.rs:36`, `src/server/command_args.rs:42`, `:93`, `src/server/snapshot_refresh.rs:229`. Canonical: `src/domain/names.rs:71-80`. Also `src/obs/requests.rs:17-33` (`req`/`req_with` near-duplicates; `type RequestResult<T>` duplicates crate `Result`).
- Leave alone: `src/obs/event_decoder.rs:39` (validates the event *type* token, not a resource name) and `src/runtime/logger.rs:40` (log level).
- Recommendation:
  1. Replace the six calls with `crate::domain::names::checked_name(x)`; `map_err` closures unchanged (same `ValidationError`).
  2. In `requests.rs`, delete `RequestResult`, use crate `Result`; collapse `req`/`req_with` into `fn request(type_name: &str, data: Option<Value>) -> RequestData`.
  3. Optional guard: grep test that `trim_and_validate_token_with_max_len(` with `MAX_TARGET_TOKEN_LENGTH` appears only in `domain/names.rs`, `support/validation.rs`, `obs/events/decode.rs` (event type), `runtime/logger.rs`.
- Technique: Substitute canonical helper; Inline type alias; Parameterize Function. Effort: S. Risk: none.
- Verify: `cargo test --lib obs::`; `cargo test --lib server::`; `cargo test --test server_integration`.
- Flagged by: clean-code-guard.
- Verifier: ADJUSTED. Reviewer counted `event_decoder.rs:39` (event type) as a name site; replaced with the correct six resource-name sites.

---

### L06-21 — `obs::connection` maps config to params; adapter depends on config schema

- Severity: low. Category: boundary-violation.
- Smell: Feature Envy; misplaced tests.
- Locations: `src/obs/connection.rs:3-4` (imports `config::model`, `config::schema`), `:28-44` (`from_config`), `:120-309` (14 `from_config_*` tests of config/password validation); callers `src/server/obs_supervisor.rs:109`, `tests/obs_client_integration.rs:571`, `tests/server_integration.rs:468, 1908, 2373, 2563`.
- Recommendation:
  1. New `pub mod obs_params;` in `src/server/mod.rs` with `pub fn connection_params(config: &ConnectionConfig) -> Result<ObsConnectionParams>` (body of `from_config`), plus the 14 tests.
  2. Keep `ObsConnectionParams::from_config` as a deprecated forwarder for one commit; update `obs_supervisor.rs:109` and the five integration-test call sites to `obsctl_rs::server::obs_params::connection_params`; then delete the forwarder.
  3. `obs/connection.rs` keeps `ObsConnectionParams`, redacting `Debug` + its 2 tests, and `connect`.
  4. Add guard `obs_does_not_import_config` (L06-26 step 4).
- Technique: Move Function. Effort: S. Risk: low.
- Verify: `cargo test --lib server::obs_params`; `cargo test --lib obs::connection`; `cargo test --test server_integration`; `cargo test --test obs_client_integration`; `cargo test --test dependency_boundaries`.
- Flagged by: architecture-patterns.
- Verifier: ADJUSTED. Reviewer said only caller is `obs_supervisor.rs`; five integration-test callers added, and a forwarder step so each commit builds.

---

### L06-22 — `ObsSnapshot` is a 20-field data bag with unpinned wire shape

- Severity: low. Category: god-type / contract test gap.
- Smell: Large Class / Data Class.
- Locations: `src/obs/state.rs:7-84` (fields + hand-written `Default`), `:146-196` (`AudioState` pub level fields, doc says "set them through the methods").
- Evidence: no test or fixture pins the serialized `state` topic JSON (`tests/fixtures/` holds only `config`).
- Recommendation:
  1. (S, do first, before L06-10) Golden test: build a populated snapshot through the real server path (`StateStore` with fake OBS, or `server_integration` subscribe to `state`), serialize, compare to a checked-in fixture under `tests/fixtures/ipc/state_snapshot.json`. Mask `updated_at`.
  2. (L, optional, after L06-10) Group fields with `#[serde(flatten)]` sub-structs (outputs, OBS profiles) only if the golden test stays green; skip unless the snapshot grows again.
  3. (optional) Make `AudioState` level fields private with getters.
- Technique: Characterization test; Extract Class with flatten; Encapsulate Field.
- Effort: S for step 1. Risk: none for step 1.
- Verify: new golden test; `cargo test --test tui_session`; `cargo test --test tui_widget_rendering`; `cargo test --test server_integration`.
- Flagged by: refactoring-guru, rust-systems-contracts. Verifier: CONFIRMED.

---

### L06-23 — localization: long loader, unbounded override read, silent double init

- Severity: low. Category: error-handling / hardening.
- Locations: `src/localization.rs:35-94` (`FileBackend::load`, nested match/continue), `:130-159` (`flatten_into` silently drops non-string keys and sequences), `:188-193` (`let _ = LOCALES_DIR_OVERRIDE.set(...)`); `src/support/fs.rs:143-163` (`read_file_no_follow` uses `read_to_string`, no cap).
- Recommendation:
  1. Extract `fn read_override(path: &Path) -> Option<HashMap<String, String>>` (symlink check, read, parse, flatten, same `warn!` lines); `load` loops `SUPPORTED_LOCALES`.
  2. Replace `let _ =` with `if LOCALES_DIR_OVERRIDE.set(..).is_err() { tracing::debug!(...) }` (message is a log line, not user-facing).
  3. Separate hardening change: cap override size (e.g. 1 MiB via `Read::take` in a localization-specific reader) with warn-and-skip. Do not change `support::fs::read_file_no_follow` semantics for other callers without checking them.
  4. Keep module at crate root (`lib.rs` `i18n!` references `localization::FileBackend`).
- Technique: Extract Function. Effort: S. Risk: none for 1-2.
- Verify: `cargo test --lib localization`.
- Flagged by: code-complete, security-and-hardening. Verifier: CONFIRMED.

---

### L06-24 — Redundant and misplaced tests in domain modules

- Severity: low. Category: test-smell.
- Locations: `src/domain/errors.rs:144-254` (table test over all variants), `:257-318` (six per-group tests re-asserting subsets); table descriptions `:184` "OBS connection failed", `:221` "ambiguous alias" do not match Display ("connection failed", "ambiguous target"); `src/domain/parser.rs:526-638` (`use super::*;` at `:638` after helpers).
- Recommendation:
  1. Delete `errors.rs:257-318` per-group tests (covered by the table); keep `error_messages_do_not_leak_secrets` and the variant-count guard; align table descriptions with Display.
  2. Move `use super::*;` to the top of parser tests (or per new file in L06-14).
- Technique: Remove duplicate tests. Effort: S. Risk: none.
- Verify: `cargo test --lib domain::`.
- Flagged by: code-review-and-quality. Verifier: CONFIRMED.

---

### L06-25 — `Command::Connect` and `Command::Reconnect` are one intent

- Severity: low. Category: code-smell.
- Locations: `src/domain/command.rs:12-13`; `src/domain/parser.rs:276-289` (two rows); `src/tui/daemon.rs:103-105` (`Command::Reconnect | Command::Connect => ReconnectObs`).
- Recommendation: keep both palette rows (discoverability, `CANONICAL_PALETTE_COMMANDS` unchanged); `connect` row builds `Command::Reconnect`; delete `Command::Connect` and its match arm; update parser tests expecting `Command::Connect`.
- Technique: Inline variant. Effort: S. Risk: test edits only.
- depends_on: L06-14 (optional).
- Verify: `cargo test --lib domain::`; `cargo test --lib tui::daemon`.
- Flagged by: code-simplification. Verifier: CONFIRMED.

## 6. Strengths to preserve

- Domain is pure today: production imports are `std`, `thiserror`, `super::`, `crate::domain::*`, `crate::support::validation` only. L06-26 locks this in.
- Palette vocabulary is data (`PALETTE_COMMANDS`), and `CANONICAL_PALETTE_COMMANDS` is const-derived: completion, `:help`, parser cannot drift. Table-driven tests prove every row and alias.
- Tokenizer tracks `quoted` per token, so "volume must not be quoted" is structural.
- `SceneVisibility` is one documented source of truth for hidden scenes (replace-not-union, drop-unusable-names).
- `domain::names` returns raw `ValidationError`, so each caller keeps its own error classification.
- Alias resolution order (exact, then unique case-insensitive, then row number) is explicit and refuses to guess on ambiguity.
- `obs::event_decoder` validates every event field in one place and discards whole malformed meter events.
- Handshake has a bounded timeout; `ObsConnectionParams` `Debug` redacts the password, with tests.
- Request timeout cleans pending entries via a cancel channel; transport failure fails all pending requests (no leaks).
- `OBSCTL_ERROR_VARIANT_COUNT` + exhaustive match guard the error contract.
- `localization` has en/uk key-parity and placeholder-parity tests and refuses symlinked override files.
- Event pump uses `try_send` for refresh signals so a refresh never blocks the event loop (`snapshot_refresh.rs:195-202`) — apply the same idea in L06-07.

## 7. Refuted findings appendix

No finding was refuted outright. Partial refutations folded into ADJUSTED verdicts:

| ID | Part refuted | Reason |
|---|---|---|
| L06-02 | import counts 23/17 | Actual: 17 files import `domain::errors`, 23 import `domain::result`. |
| L06-15 | "disagrees on whitespace" as a defect | Harmless today; round-trip test already exists (cfe3b3c). |
| L06-17 | `cli/router.rs:244` citation | That line formats an `io::Error` from setup, not `ObsctlError` Display. |
| L06-18 | "one odd OBS name breaks every lookup" | Entries are validated before reaching `resolve` (snapshot build, config load). |
| L06-20 | `event_decoder.rs:39` as a name site | It validates the event-type token, not a resource name. |
| L06-21 | "only caller is obs_supervisor" | Five integration-test callers also use `from_config`. |
