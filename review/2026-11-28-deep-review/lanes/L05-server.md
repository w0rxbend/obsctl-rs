# Lane L05 — server (`src/server/*.rs`)

- **Lane:** L05-server
- **Scope:** `src/server/*.rs` (13 files, 4,997 lines). Touches `src/config`, `src/domain`, `src/ipc`, `tests/server_integration.rs` and the architecture guards only where a server finding needs a destination.
- **Date:** 2026-11-28
- **Role of this file:** adversarially verified lane report. An implementing agent should be able to work from this file alone.
- **Skills applied:** refactoring-guru, clean-code-guard (review mode), code-perfection (smell gate), code-complete, code-review-and-quality, code-review, rust-systems-contracts, stability-patterns.
- **Skills that did not apply:**
  - code-perfection's Scala/worxbend style rules: this is a Rust repo, so only its smell catalog was used.
  - performance-engineering: there is no load harness. Perf findings (L05-02, L05-15, L05-20) are resource-lifetime findings and are not measured.
  - security-best-practices: it covers Python, JS and Go only. security-and-hardening was used for L05-19.
- **Nothing was run.** No cargo commands, per lane rules. Every claim was re-read against the source on `main` @ 89a1e92. Line numbers are from that tree.

### Production vs test size (server)

| File | Total | Test module starts | Production lines (approx.) |
|---|---|---|---|
| `command_executor.rs` | 1117 | 1055 | **1054** |
| `state_store.rs` | 1478 | 697 | **696** (781 test) |
| `obs_supervisor.rs` | 473 | none | 473 |
| `snapshot_refresh.rs` | 409 | none | 409 |
| `obs_event_adapter.rs` | 385 | 174 | 173 |
| `command_args.rs` | 352 | 164 (line 25 is a `#[cfg(test)]` helper fn) | ~160 |
| `daemon.rs` | 241 | none | 241 |
| `command_lanes.rs` | 223 | 102 | 101 |
| `stats_poller.rs` | 173 | 105 | 104 |

---

## 2. Summary

Counts: **3 high, 10 medium, 11 low**. 24 findings confirmed or adjusted, 0 refuted.

1. **[high] L05-01: every `reconnect_obs` leaks one live OBS connection and its tasks.** `attempt_connect` spawns three detached tasks: the stats poller, the refresh worker and the event pump. Those tasks hold `ObsClient` clones and form a reference cycle with the WebSocket task. When a reconnect is requested, the old socket never closes. Old events keep being applied and re-published, so clients see duplicates.
2. **[high] L05-03: `CommandExecutor` is a god type.** It has 12 fields, about 1,054 production lines, and four unrelated use-case groups: OBS control, config-file management, scene-profile CRUD and daemon control.
3. **[high] L05-04: scene-profile domain rules live in the IPC handler.** Upsert, rename, delete and the upkeep of the active pointer are in the handler, and the profile-name rule from `Config::active_scene_profile` is written a second time there.
4. **[medium] L05-08: `dump-config` swaps the in-memory config without re-projecting it into the snapshot.** Aliases added by hand do not resolve after a dump. Bug.
5. **[medium] L05-02: `ExecutorLanes`' `JoinSet` is never reaped.** It holds one dead entry per IPC connection for the life of the daemon.
6. **[medium] L05-10: the connect-path refresh and the refresh worker can overlap.** An older full refresh can then overwrite a newer one and still report "current". This is a hypothesis reasoned from the code, not reproduced.
7. **[medium] Structural findings: L05-05, L05-06, L05-07, L05-09, L05-11, L05-14.**
   - L05-05: `state_store.rs` is a god file. `StateStore` itself is cohesive.
   - L05-06: shared state is passed around as raw primitives: `Arc<Mutex<Config>>`, `Arc<Mutex<Option<ObsClient>>>` and `Arc<AtomicBool>`.
   - L05-07: the config read-modify-write sequence is written three times.
   - L05-09: there is no anti-corruption layer for obs-websocket JSON. `outputActive` is parsed in four places.
   - L05-11: wire log-target literals are duplicated.
   - L05-14: the daemon wiring is copied into 6 test helpers, some of which use sleep-based readiness.
8. **[medium] L05-12: replies are untyped `json!` with English text that the CLI prints verbatim, bypassing i18n.** Stage 1 of the fix is behavior-preserving; stage 2 is a contract change.
9. **[low] 11 hygiene, lifetime and safety items.** They cover duplicate helpers, dead `headless`, `seed_for_tests` in the public API, a double-logged connect failure, a predictable `/tmp` config fallback, blocking file I/O inside async code, the sentinel `""`, the state envelope built outside `ipc`, a missing server-internal architecture guard, and the implicit supervisor state machine.

---

## 3. Prior refactor assessment

Verified with `git show --stat` and `git log -- src/server/command_executor.rs`.

| Commit | Server effect | Verdict |
|---|---|---|
| `c516762` | Added `log_relay.rs` (ServerLog: one call writes tracing and IPC). Reshaped obs_supervisor (+513/-…). | **Real dedup, incomplete.** `obs_event_adapter::log_obs_event` still calls `hub.publish_log` directly (obs_event_adapter.rs:162-172). `record_connect_failure` still double-writes to tracing (obs_supervisor.rs:177-178). See L05-11 and L05-18. |
| `5ba49a8` | log_relay +16, obs_event_adapter, obs_supervisor +183. | Helper dedup. No boundary change. |
| `96a1236` | `StateStore::commit` plus the generation fence; daemon -450; state_store +220. | **Genuine improvement.** It fixed a real stale-refresh class. It also pulled the reducer helpers into `state_store.rs`, which started the god-file growth. |
| `b011b90` | Created `command_args.rs` (352), `snapshot_refresh.rs` (409) and `stats_poller.rs` (173). Executor -483, supervisor -580, state_store +122. | **Mixed.** `command_args` is a real, pure, tested seam. `stats_poller` is a real seam (a task plus the pure `BitrateTracker`), but its lifetime is unscoped (L05-01). `snapshot_refresh.rs` is mostly moved code: it mixes obs-websocket JSON decoding (~200 lines), refresh orchestration, and event routing (`spawn_event_pump`). The DTOs it produces were left in `state_store.rs`. No owning type was introduced for the shared `Config`, `ObsClient` slot or reconnect flag. |
| `2e30b98` | state_store ±121, command_lanes ±2. | Sonar-cosmetic for this scope. |
| `26c7d26`, `d10cb6f`, `64156bb`, `1d71ff0` | Do not touch `src/server`. | n/a |

**Correction to the reviewer:** `e9b9b16` and `0d43db1` (the scene-profile features) landed **before** `b011b90`. `git log` lists b011b90 as the newest commit touching `command_executor.rs`. So the executor was not regrown after the split. The split left the scene-profile domain logic where it was.

**Net:** the earlier rounds produced good invariants and documentation, but they split files by size, not by responsibility. The next round must introduce **owning types**: `ConfigStore`, `ObsLink`, `SupervisorStatus`/`ReconnectHandle`, `ConnectionScope` and the `obs_gateway` anti-corruption layer. It must also introduce **directory modules** (`state/`, `commands/`, `supervisor/`) with a guard (L05-23). Moving more code into sibling files will not fix the boundaries.

---

## 4. Proposed module split

### 4.1 Before

```
src/server/
  mod.rs                 12   module list
  daemon.rs             241   config resolve + wiring + lifecycle + /tmp fallback
  options.rs              7   ServerOptions { headless (dead), config_path }
  client_registry.rs     55
  log_relay.rs           72   ServerLog
  command_args.rs       352   payload validation (pure)            <- good seam
  command_lanes.rs      223   ExecutorLanes (JoinSet never reaped)
  command_executor.rs  1117   4 use-case groups + config RMW + profile rules
  obs_event_adapter.rs  385   ObsEvent -> wire payload / refresh policy / log text
  obs_supervisor.rs     473   connect loop + spawns detached tasks
  snapshot_refresh.rs   409   refresher + worker + event pump + OBS JSON decoding
  stats_poller.rs       173   poller task + BitrateTracker
  state_store.rs       1478   StateStore + projection + reducer + refresh DTOs + metrics
```

### 4.2 After

```
src/server/
  mod.rs                  modules + transitional `pub use` shims (see 4.4)
  daemon.rs               process lifecycle only: resolve config, prepare socket, bind,
                          DaemonServices::build, spawn, shut_down, startup_failure, join_by
  wiring.rs               NEW composition root: DaemonInputs, DaemonServices::build
  options.rs              ServerOptions { config_path }
  client_registry.rs      unchanged
  log_relay.rs            ServerLog (Clone) + `targets` wire constants
  obs_event_adapter.rs    normalize_obs_event, needs_full_refresh, describe_obs_event,
                          log_obs_event(&ServerLog, ..)
  obs_gateway.rs          NEW anti-corruption layer: every obs-websocket response key lives here
  shared/
    mod.rs
    obs_link.rs           ObsLink { install, clear, require }
    config_store.rs       ConfigStore { config, path, file_lock } + RMW helpers
    supervisor_link.rs    SupervisorStatus (phase) + ReconnectHandle (coalescing)
  state/
    mod.rs                StateStore (lock, generation fence, commit, readers, writers)
    projection.rs         ConfigProjection, apply_scene_config, apply_audio_config, build_snapshot
    reducer.rs            apply_to_snapshot, mutate_snapshot, set_if_changed, input_* helpers
    refresh_model.rs      ObsVersions, Listing, RawInputState, OutputFlags, RefreshedObsState
    metrics.rs            PolledMetrics
  commands/
    mod.rs                CommandExecutor: serve, handle, exhaustive ServerCommand match (router)
    args.rs               was command_args.rs (unchanged)
    lanes.rs              was command_lanes.rs (+ reap-on-open)
    reply.rs              serialize_result, warning_messages, log_config_warnings
    daemon_control.rs     ping, server_status, obs_status, get_snapshot, reconnect, shutdown
    obs_control.rs        scene/profile/collection, mute/unmute/toggle, volume, stream/record
    config_commands.rs    validate, reload, dump (+ DumpReloadOutcome)
    scene_profiles.rs     set/clear/save/delete/list as thin calls into Config methods
  supervisor/
    mod.rs                ObsSupervisor: run, connect_once, serve, wait_* , stop_supervising
    outcomes.rs           SupervisionEnd, ConnectOutcome, DisconnectReason, ConnectedSession
    connection_scope.rs   NEW: JoinSet owning the per-connection tasks
    refresh.rs            SnapshotRefresher, refresh_until_current, spawn_refresh_worker
    event_pump.rs         spawn_event_pump
    stats_poller.rs       BitrateTracker + poll loop
```

Outside `src/server`:

```
src/config/scene_profile_edits.rs   NEW  impl Config { find/position/activate/clear/save/delete ... }
src/domain/names.rs                 + same_name(a, b)
src/ipc/protocol.rs                 + typed reply DTOs (stage 1) + ServerMessage::state_event<T>
src/ipc/session.rs                  + BroadcastHub::publish_state<T>
```

### 4.3 Responsibility and dependency direction

- `commands/*` and `supervisor/*` are the **application layer**. They depend on `shared/*`, `state/*` and `obs_gateway`.
- `obs_gateway` is **infrastructure**. It is the only server module that knows obs-websocket JSON keys, and it may import `obs::client`, `obs::requests` and `obs::validation`.
- `state/{projection,reducer,refresh_model,metrics}` form the **pure snapshot model**. They have no `tokio` and no `ObsClient`/`ObsSession`. They **may** import `crate::obs::client::ObsEvent` (a value type that lives in `obs::client` today) and `crate::obs::state`. Only `state/mod.rs` touches `tokio` and `BroadcastHub`.
- `config::scene_profile_edits` holds **domain rules on the `Config` aggregate**. It has no async, IPC or OBS code.
- Existing guards still hold. `ipc` gains only generic `T: Serialize` helpers, so it still imports nothing from `obs::*` (`tests/dependency_boundaries.rs`). `domain` gains `same_name` with no new imports.

### 4.4 Move table

| Item | From | To |
|---|---|---|
| `StateStore` + `commit`/`broadcast`/readers/writers, `alias_entries` (private) | state_store.rs:81-325, 682-695 | state/mod.rs |
| `ConfigProjection`, `apply_scene_config`, `apply_audio_config`, `build_snapshot` | state_store.rs:18-79, 382-413, 619-680 | state/projection.rs |
| `apply_to_snapshot`, `set_if_changed`, `mutate_snapshot`, `program_scene_changed`, `input_created`, `input_removed`, `input_mute_changed`, `input_volume_changed` | state_store.rs:415-553 | state/reducer.rs |
| `ObsVersions`, `Listing`, `RawInputState`, `OutputFlags`, `RefreshedObsState` | state_store.rs:555-617 | state/refresh_model.rs |
| `PolledMetrics` | state_store.rs:327-380 | state/metrics.rs |
| `fetch_scene_listing`, `fetch_input_states`, `fetch_input_state`, `ListingRequest`, `fetch_listing`, `fetch_output_active` | snapshot_refresh.rs:207-409 | obs_gateway.rs |
| `SnapshotRefresher`, `MAX_REFRESH_RETRIES`, `spawn_refresh_worker` | snapshot_refresh.rs:23-174 | supervisor/refresh.rs |
| `spawn_event_pump` | snapshot_refresh.rs:176-205 | supervisor/event_pump.rs |
| `BitrateTracker`, `spawn_stats_poller`, `output_duration_if_active` (later replaced by `OutputStatus`) | stats_poller.rs:1-173 | supervisor/stats_poller.rs |
| `ObsSupervisor`, `ObsSupervisorConfig` | obs_supervisor.rs:22-371 | supervisor/mod.rs |
| `SupervisionEnd`, `ConnectOutcome`, `DisconnectReason`, `ConnectedSession` | obs_supervisor.rs:373-473 | supervisor/outcomes.rs |
| `command_args.rs` (whole) | server/ | commands/args.rs |
| `command_lanes.rs` (whole) | server/ | commands/lanes.rs |
| `CommandExecutor{,Config}::new`, `serve`, `handle` | command_executor.rs:58-188 | commands/mod.rs |
| `cmd_server_status`, `cmd_obs_status`, `cmd_get_snapshot`, Ping arm, `cmd_reconnect_obs`, `cmd_shutdown_server` | command_executor.rs:140, 190-228, 819-854 | commands/daemon_control.rs |
| `cmd_set_scene`, `cmd_set_profile`, `cmd_set_scene_collection`, `cmd_set_named_selection`, `NamedSelection`, `cmd_set_mute`, `cmd_toggle_mute`, `cmd_set_volume`, `resolve_audio_target`, `cmd_toggle_stream`, `cmd_toggle_record`, `toggle_output` | command_executor.rs:230-365, 1025-1053 | commands/obs_control.rs |
| `cmd_validate_config`, `cmd_reload_config`, `reload_config_from_disk`, `cmd_dump_config`, `fetch_dumpable_obs_resources`, `reload_after_dump`, `DumpReloadOutcome` | command_executor.rs:52-56, 367-450, 761-817 | commands/config_commands.rs |
| `cmd_set/clear/save/delete/list_scene_profile(s)`, `scenes_hidden_by` | command_executor.rs:539-759, 943-976 | commands/scene_profiles.rs |
| `serialize_result`, `warning_messages`, `log_config_warnings` | command_executor.rs:856-865, 955-963 | commands/reply.rs |
| `require_obs` body | command_executor.rs:867-873 | shared/obs_link.rs (`ObsLink::require`) |
| `edit_config_file`, `ConfigWriteBase`, `config_write_base`, `config_file_would_change` | command_executor.rs:469-537, 876-941 | shared/config_store.rs |
| `same_scene_profile_name` | command_executor.rs:984-989 | domain/names.rs (`same_name`) |
| `find_scene_profile`, `scene_profile_position`, `scene_profile_not_found`, `scene_profile_name_taken`, profile edit closures | command_executor.rs:551-555, 613-663, 709-724, 992-1023 | config/scene_profile_edits.rs |

**Transitional shims (mandatory).** `tests/server_integration.rs:31-37` imports `server::{command_executor::{CommandExecutor, CommandExecutorConfig}, command_lanes::ExecutorLanes, obs_supervisor::{ObsSupervisor, ObsSupervisorConfig}, state_store::StateStore}`. `src/server/daemon.rs:13-21` and `command_lanes.rs:8,114-115` use the same paths. Keep these as `pub mod <old> { pub use super::<new>::*; }` blocks in `server/mod.rs` (or one-line re-export files) until the test helpers migrate in L05-14. Remove them in one later commit. When the module names change, also update the module table in `CLAUDE.md` (Architecture → `server` row).

### 4.5 Migration order (each step leaves `cargo test --all-targets --all-features` green)

1. **Bug fixes first, each with a regression test:** L05-01, then L05-02.
2. **Cheap hygiene:** L05-13, L05-17, L05-18 step 1, L05-11 step 1 (target constants plus their pin test).
3. **L05-05:** the `state/` split. A pure move behind shims.
4. **L05-09:** `obs_gateway`, then L05-18 step 2 and L05-21 step 1.
5. **L05-06:** `ObsLink`, `ConfigStore`, `SupervisorStatus`/`ReconnectHandle`. One commit per type.
6. **L05-07,** then **L05-08** (behavior fix), then **L05-20.**
7. **L05-04:** scene-profile rules into `Config`, plus `same_name`.
8. **L05-03:** the `commands/` split. Four Move commits.
9. **L05-14:** `wiring.rs`, migrating the test helpers, removing the shims.
10. **L05-24,** then **L05-10,** then **L05-16.**
11. **L05-11 steps 2-4, L05-12 stage 1, L05-22, L05-15, L05-21 step 2.**
12. **L05-23:** extend the architecture guards. L05-12 stage 2 only if the team accepts the contract change.

---

## 5. Findings

Shared verification baseline for every finding:
`cargo fmt --check && cargo clippy --all-targets --all-features -- -D warnings && cargo test --all-targets --all-features`.

---

### L05-01 — Per-connection tasks are not scoped to the connection: reconnect leaks the old WebSocket and duplicates the event pump, stats poller and refresh worker

- **Severity:** high · **Category:** concurrency / resource lifetime
- **Smell:** temporal coupling, unstructured concurrency (fire-and-forget tasks with hidden lifetime), reference cycle
- **Locations:**
  - `src/server/obs_supervisor.rs:276-307` (`attempt_connect`)
  - `src/server/obs_supervisor.rs:191-224` (`serve`)
  - `src/server/obs_supervisor.rs:73-77` (`run`, `ReconnectRequested => continue`)
  - `src/server/stats_poller.rs:48-88` (`spawn_stats_poller`; exit only at 58-62)
  - `src/server/snapshot_refresh.rs:32-37, 145-174, 178-205`
  - `src/obs/client.rs:301-356` (`run_client_task`; `req_rx` None → break at ~314)
- **Evidence:**
  - `attempt_connect` calls `spawn_stats_poller(client.clone(), ..)`, `spawn_refresh_worker(self.snapshot_refresher(&client, ..), ..)` and `spawn_event_pump(event_rx, .., refresh_tx)`. Each one `tokio::spawn`s a task, and no handle is kept.
  - `run_client_task` exits in three cases: when `req_rx.recv()` yields `None` (every `ObsClient` clone dropped), when the stream ends or errors, or when a send fails.
  - **The cycle.** The client task owns `event_tx`. The event pump lives while `event_rx` is open, so it lives while the client task lives. The pump owns `refresh_tx`, which keeps the refresh worker alive. The worker owns a `SnapshotRefresher`, which owns an `ObsClient` clone, which keeps `req_rx` open, which keeps the client task alive. The stats poller adds an independent `ObsClient` clone and breaks only when a request fails (`stats_poller.rs:58-62`), and requests keep succeeding on the healthy old socket.
  - **Trigger.** On `DisconnectReason::ReconnectRequested`, `serve` sets `obs_handle` to `None` (line 216) and `run` loops straight into a new connect (line 77). The old socket stays open. A real OBS disconnect is not affected: the stream ends, the client task exits, and the whole chain unwinds.
- **Impact:** each `obsctl reconnect` (or TUI reconnect) leaves one more live obs-websocket session and one more set of {pump, worker, poller}.
  - Old pumps keep calling `state.apply_event` and `hub.publish_obs_event`, so clients get each OBS event once per leaked connection on the `events` topic, and duplicate `logs` lines.
  - Several pollers race on `update_stats`, and the bitrate is computed from interleaved samples.
  - A stale worker can run `apply_full_refresh` with the old connection's `versions`.
- **Recommendation** (behavior fix; its own commit before any structural move):
  1. Create `src/server/obs_supervisor/connection_scope.rs`. Alternatively, put it in `src/server/connection_scope.rs` now and move it to `supervisor/` in step 10. Define `pub(crate) struct ConnectionScope { tasks: tokio::task::JoinSet<()> }` with `new()` and `spawn(&mut self, fut: impl Future<Output = ()> + Send + 'static)`. **No custom `Drop` is needed:** dropping a `JoinSet` already aborts every task in it. State that in a doc comment.
  2. Change `spawn_stats_poller`, `spawn_refresh_worker` and `spawn_event_pump` to take `scope: &mut ConnectionScope` and call `scope.spawn(..)` instead of `tokio::spawn(..)`. Their other parameters and return values stay the same.
  3. Add `scope: ConnectionScope` to `ConnectedSession` (obs_supervisor.rs:467-473). Build it in `attempt_connect`.
  4. In `serve`, destructure `scope` alongside `client`. Hold it for the whole session, and `drop(scope)` immediately after `*self.obs_handle.lock().await = None;` (line 216). Aborting the tasks drops their `ObsClient` clones and `refresh_tx`. The client task then sees `req_rx` close once any in-flight executor clones finish, which is bounded by `request_timeout_ms`.
  5. Add a regression test in `tests/server_integration.rs` that uses the real `ObsSupervisor` helper (around lines 204-252): connect to the fake OBS, send `reconnect_obs`, wait for the second handshake, and assert that the fake OBS observed the first connection close. If `tests/support/fake_obs_server.rs` has no per-connection close signal, add an explicit handle (for example a `watch`/`mpsc` of connection-closed events). **Do not use sleeps** (CLAUDE.md).
  6. Add a second assertion: after the reconnect, one OBS event pushed by the fake server produces exactly one `events`-topic message.
- **Refactoring:** Introduce Parameter Object (`ConnectionScope`) plus RAII ownership of task handles.
- **Target paths:** `src/server/obs_supervisor.rs`, `src/server/stats_poller.rs`, `src/server/snapshot_refresh.rs`, `src/server/connection_scope.rs` (later `src/server/supervisor/connection_scope.rs`), `tests/server_integration.rs`, `tests/support/fake_obs_server.rs`
- **Effort:** M · **Risk:** medium.
  - It is a behavior change: the tasks now stop on reconnect.
  - Abort can cancel a refresh that is in flight. That is acceptable because the new connection runs its own initial refresh.
  - Abort can also land at an `.await` inside `update_stats`/`apply_event`. Both take the write lock and write synchronously, so an abort never leaves a half-written snapshot.
- **depends_on:** none
- **Verification:** `cargo test --test server_integration` (new reconnect tests plus the existing supervisor tests), `cargo test --lib server::`, clippy.
- **Flagged by:** stability-patterns, rust-systems-contracts, code-review
- **Verifier verdict:** **ADJUSTED.**
  - The stats_poller line numbers were wrong. The reviewer cited 121-161 and 130-134, which are inside the test module. The real ones are 48-88 and 58-62.
  - The client.rs range was corrected to 301-356.
  - Added the reference-cycle explanation: the leak happens even without the poller.
  - Dropped the unnecessary `impl Drop`, because `JoinSet` aborts on drop.
  - Added the duplicate-event assertion.

---

### L05-03 — `CommandExecutor` is a god type: four use-case groups, 12 fields, ~1,054 production lines

- **Severity:** high · **Category:** god-type
- **Smell:** Large Class, Divergent Change, Long Parameter List (as a 10-field config struct)
- **Locations:** `src/server/command_executor.rs` 58-115 (config struct, struct, new), 133-188 (handle), 190-365 (OBS + daemon), 367-537 (dump, edit_config_file), 539-759 (scene profiles), 761-873 (validate, reload, reconnect, shutdown, helpers)
- **Evidence:**
  - Production code is lines 1-1054; the tests are 1055-1117.
  - The struct has 12 fields: state, obs, config, config_path, socket_path, registry, reconnecting, started_at, reconnect_tx, shutdown_tx, log, config_file.
  - The four groups use disjoint subsets of those fields:
    - (a) OBS control uses `obs` and `state`.
    - (b) Config management uses `config`, `config_path`, `config_file` and `state` (plus `obs` for dump).
    - (c) Scene profiles use `config`, `config_path`, `config_file` and `state`.
    - (d) Daemon control uses `registry`, `started_at`, `socket_path`, `reconnecting`, `reconnect_tx`, `shutdown_tx`, plus `state` and `config` (for `allow_remote_shutdown`).
  - The 24-arm match in `handle` (139-167) is exhaustive over `ServerCommand`. That is a strength.
- **Impact:** scene-profile, OBS and lifecycle changes all edit one file (Divergent Change). Every new collaborator widens `CommandExecutorConfig`. It is the largest production file in the server.
- **Recommendation** (behavior-preserving; four Move commits after L05-06 and L05-04):
  1. Create `src/server/commands/`. Move `command_executor.rs` to `commands/mod.rs`, `command_args.rs` to `commands/args.rs` and `command_lanes.rs` to `commands/lanes.rs`. Keep `pub mod command_executor { pub use super::commands::{CommandExecutor, CommandExecutorConfig}; }`, plus the same shims for `command_args` and `command_lanes`, in `server/mod.rs`. Then nothing outside the directory changes.
  2. Extract `pub(super) struct DaemonControl { state, registry, socket_path, started_at, status: SupervisorStatus, reconnect: ReconnectHandle, shutdown_tx, config: ConfigStore, log: ServerLog }` into `commands/daemon_control.rs`. Move into it `ping()` (the `json!({"message":"pong"})` arm), `server_status`, `obs_status`, `get_snapshot`, `reconnect_obs` and `shutdown_server`.
  3. Extract `pub(super) struct ObsControl { state, obs: ObsLink }` into `commands/obs_control.rs`. Move into it `set_scene`, `set_profile`, `set_scene_collection`, `set_named_selection`, `NamedSelection` (1025-1053), `set_mute`, `toggle_mute`, `set_volume`, `resolve_audio_target`, `toggle_stream`, `toggle_record` and `toggle_output`. Keep the order "`obs.require()` before resolving the target" (comment at 320-327).
  4. Extract `ConfigCommands { config: ConfigStore, state, obs: ObsLink, log }` into `commands/config_commands.rs`: validate, reload, dump, `DumpReloadOutcome`, `fetch_dumpable_obs_resources` (via `obs_gateway::scene_names`/`input_names` once L05-09 lands). Extract `SceneProfileCommands { config: ConfigStore, state, log }` into `commands/scene_profiles.rs`. It calls `ConfigStore::edit_file` (L05-07) and the `Config` methods from L05-04.
  5. `CommandExecutor` keeps only `new`, `serve`, `handle` and the exhaustive match. Each arm becomes a one-line delegation, such as `ServerCommand::SetScene => self.obs.set_scene(&payload.args).await`. **Keep the match. Do not replace it with a `HashMap<_, Box<dyn Handler>>` or a trait table.** The exhaustive match is what makes a new `ServerCommand` variant a compile error, and `ipc::protocol::COMMANDS` already supplies the data-driven part.
  6. Keep the wire log target `"obsctl_rs::server::command_executor"` on every `ServerLog` these handlers own. Derive `Clone` on `ServerLog` (L05-11) and hand each handler a clone. `tests/server_integration.rs:1193` asserts this string. The `info!`/`warn!` tracing macros use `module_path!()`, so their file-log targets will change. That affects the file log only, not the IPC contract; mention it in the commit message.
  7. `CommandExecutorConfig` stays the public constructor input until L05-14. `new()` fans it out into the four handlers.
- **Refactoring:** Extract Class per use-case group, Move Function, keep the exhaustive match as a thin router.
- **Target paths:** `src/server/commands/{mod,args,lanes,reply,daemon_control,obs_control,config_commands,scene_profiles}.rs`, `src/server/mod.rs`, `CLAUDE.md` (module table)
- **Effort:** L · **Risk:** medium. The lock order (`config_file` before `config`) must be kept. After L05-06 it is encoded in `ConfigStore`.
- **depends_on:** L05-06, L05-04 (recommended; L05-07 makes step 4 trivial)
- **Verification:** `cargo test --lib server::`, `cargo test --test server_integration`, `cargo test --test architecture_boundaries --test dependency_boundaries`, clippy. No test file should change except for import paths, and none at all while the shims exist.
- **Flagged by:** refactoring-guru, clean-code-guard, code-perfection
- **Verifier verdict:** **ADJUSTED.**
  - The struct has 12 fields, not 11.
  - Removed the false history claim that "0d43db1 and e9b9b16 grew it after b011b90". Both predate b011b90.
  - `DaemonControl` also needs `config` (for `allow_remote_shutdown`, line 838).
  - Added the note about tracing `module_path!()`.

---

### L05-04 — Scene-profile domain rules live in the IPC command handler and duplicate `Config`'s name rule

- **Severity:** high · **Category:** ddd-misplacement
- **Smell:** Feature Envy (the handler manipulates `Config` internals), Duplicate Code (the name rule), Long Method (`cmd_save_scene_profile` is about 90 lines with a 50-line closure), out-parameters through mutable captures
- **Locations:**
  - `src/server/command_executor.rs` 541-574 (set), 605-696 (save; closure 613-663), 704-735 (delete; closure 709-724), 978-1023 (helpers)
  - `src/config/model.rs:110-115` (`Config::active_scene_profile`)
- **Evidence:**
  - The 4-arm `match (replacing, by_name)` at 626-661 encodes four invariants:
    - A rename onto a different profile's name is refused (`scene_profile_name_taken`).
    - A rename moves `active_scene_profile` with it.
    - A save under an existing name replaces that entry in place, taking the caller's spelling.
    - A new name is appended.
  - Delete clears the active pointer when it removes the active profile (715-722).
  - `same_scene_profile_name` (984-989) re-implements the rule that `Config::active_scene_profile` applies (model.rs:111-114: `normalized_name(..).ok()?` / `is_ok_and(|name| name == wanted)`).
  - `find_scene_profile` and `scene_profile_position` (992-1005) are pure queries on `Config`.
  - The results flow out through `let mut created/renamed/deleted_name/deactivated` captures (610-611, 707-708, 544-545).
  - None of this needs async, IPC, OBS or locks. Today it can only be exercised through the daemon integration tests.
- **Impact:** domain invariants sit in the application layer, and the two copies of the name rule can drift apart.
- **Recommendation:**
  1. Add `pub fn same_name(a: &str, b: &str) -> bool` to `src/domain/names.rs`. It returns `true` only when both `normalized_name` calls are `Ok` and equal. Add unit tests for: case only, surrounding whitespace, both invalid → `false`. Use it in `Config::active_scene_profile`, keeping the "`None` when the field is unusable" behavior, and delete `same_scene_profile_name`.
  2. Create `src/config/scene_profile_edits.rs`, declared from `src/config/mod.rs`, containing `impl Config`:
     - `pub fn find_scene_profile(&self, target: &str) -> Option<&SceneProfileConfig>`
     - `pub fn scene_profile_position(&self, target: &str) -> Option<usize>`
     - `pub fn activate_scene_profile(&mut self, target: &str) -> Result<ActivatedProfile>`, where `ActivatedProfile { name: String, listed: Vec<String> }`
     - `pub fn clear_scene_profile(&mut self)`
     - `pub fn save_scene_profile(&mut self, req: SaveSceneProfile) -> Result<SaveOutcome>`, where `SaveSceneProfile { name, hidden, rename_from: Option<String> }` and `SaveOutcome { created: bool, renamed: bool }`
     - `pub fn delete_scene_profile(&mut self, target: &str) -> Result<DeleteOutcome>`, where `DeleteOutcome { name: String, deactivated: bool }`
     - `pub fn is_active_scene_profile(&self, name: &str) -> bool`

     Move `scene_profile_not_found` and `scene_profile_name_taken` there, keeping `ObsctlError::ConfigInvalid` and **byte-identical messages** (`"scene profile not found: {target}"`, `"scene profile already exists: {name}"`). The public contract is then unchanged.
  3. Each executor closure becomes a one-liner. For example: `let mut outcome = None; edit_file(|c| { outcome = Some(c.save_scene_profile(req)?); Ok(()) })`. Better, make `edit_file` generic over a return value: `edit_file<R>(f: impl FnOnce(&mut Config) -> Result<R>) -> Result<(Config, Vec<ValidationWarning>, R)>`, which removes the mutable captures.
  4. Add sync unit tests in `scene_profile_edits.rs` for: rename onto a taken name (error text), rename of the active profile (pointer moves), case-only rename (`renamed == false`), same-name save replaces the entry and adopts the new spelling, delete of the active profile (`deactivated == true`), save without `rename_from` appends.
  5. Keep `scenes_hidden_by` in the server (`commands/scene_profiles.rs`, or `StateStore` per L05-15), because it reads the `ObsSnapshot`.
- **Refactoring:** Move Function to the owning aggregate, Introduce Parameter Object (`SaveSceneProfile`), Replace Out-Parameters with Return Value.
- **Target paths:** `src/config/scene_profile_edits.rs`, `src/config/mod.rs`, `src/config/model.rs`, `src/domain/names.rs`, `src/server/command_executor.rs` (later `commands/scene_profiles.rs`)
- **Effort:** M · **Risk:** low, provided the error strings stay byte-identical, since the integration tests assert them.
- **depends_on:** none (it pairs well with L05-07)
- **Verification:** `cargo test --lib config::`, `cargo test --lib domain::names`, `cargo test --test server_integration` (the scene-profile tests around lines 1780-1960 must pass unchanged), `cargo test --test config_compatibility`
- **Flagged by:** refactoring-guru, code-complete, clean-code-guard
- **Verifier verdict:** **CONFIRMED.** Added the generic `edit_file<R>` option so the out-params disappear completely.

---

### L05-08 — `dump-config` reloads the config into memory but never re-projects it into the snapshot

- **Severity:** medium · **Category:** correctness / state consistency
- **Smell:** inconsistent duplicate (one copy of the install sequence is missing a step)
- **Locations:** `src/server/command_executor.rs:431-450` (`reload_after_dump`), `792-817` (`reload_config_from_disk`), `523-532` (`edit_config_file`)
- **Evidence:**
  - `reload_after_dump` does only `*self.config.lock().await = new_config;` (line 435).
  - `reload_config_from_disk` (804-814) and `edit_config_file` (523-532) both follow the swap with `self.state.merge_config(&projection).await`.
  - The dump merges onto the **file** (`config_write_base`, 386). If the user hand-edited aliases, shortcuts, groups, hidden flags or `active_scene_profile` after startup, memory picks those edits up after the dump, but the snapshot keeps the old metadata and nothing is broadcast.
  - `cmd_set_scene` and `resolve_audio_target` resolve against **snapshot** aliases (233, 330), so a new alias fails with not-found until the next `reload-config` or a list-changed refresh.
  - The only dump integration test, `a_scene_profile_survives_dump_config` (`tests/server_integration.rs:1890-1938`), checks only the file on disk.
- **Impact:** after a successful dump, clients, the TUI and alias resolution disagree with the daemon's own in-memory config. The CLAUDE.md rule "assert the changed snapshot content" is not covered for dump.
- **Recommendation** (behavior fix; its own commit):
  1. In the `Ok` arm of `reload_after_dump`, call `ConfigStore::install(new_config, &self.state)` (from L05-07). If L05-07 has not landed, add `self.state.merge_config(&ConfigProjection::from_config(&new_config)).await;` immediately after the swap. Then `Config` stays the source and the snapshot follows it.
  2. Write the test first (TDD). Add `a_dump_reprojects_hand_edited_metadata` to `tests/server_integration.rs`:
     - Write a config with scene `Main` alias `old`.
     - Start with `spawn_server_with_obs_client(.., Some(&config_path))` and the fake OBS.
     - Rewrite the file so `Main` has alias `new`.
     - Send `dump_config`, then `get_snapshot`, and assert that the snapshot's `Main` has `alias == "new"`.
     - Send `set_scene {target:"new"}` and assert `ok`.

     The test must fail before the fix.
- **Refactoring:** consolidate onto a single install path.
- **Target paths:** `src/server/command_executor.rs` (later `commands/config_commands.rs`), `tests/server_integration.rs`
- **Effort:** S · **Risk:** low. It adds one `state` broadcast per dump.
- **depends_on:** none for the inline fix. Use L05-07's `install` if it has landed.
- **Verification:** `cargo test --test server_integration a_dump_reprojects_hand_edited_metadata`, then the full `server_integration` suite.
- **Flagged by:** code-review, test-driven-development
- **Verifier verdict:** **ADJUSTED.**
  - Removed the hard dependency on L05-07. The inline fix is one line and should not wait for a refactor.
  - Corrected the test range to 1890-1938.

---

### L05-02 — `ExecutorLanes`' `JoinSet` never reaps finished lanes

- **Severity:** medium · **Category:** resource leak
- **Smell:** unbounded collection
- **Locations:** `src/server/command_lanes.rs:40-49, 71-78, 92-99`
- **Evidence:**
  - `open_lane` spawns into `tasks: Mutex<JoinSet<()>>` (96-97).
  - The only call to `join_next` is in `drain()` (71-78), which runs at shutdown.
  - A tokio `JoinSet` (1.52.3 in Cargo.lock) keeps every completed task in its set until it is joined.
  - Every CLI invocation opens a fresh IPC connection and therefore a fresh lane. A status-bar script that runs `obsctl obs-status` once a second leaves about 86,400 dead entries per day.
- **Impact:** memory grows without bound in a long-lived systemd daemon, and `drain()` walks all of them at shutdown.
- **Recommendation:**
  1. Add `fn report_lane_end(result: Result<(), tokio::task::JoinError>)` containing the existing `warn!("A command lane ended abnormally: {error}")` text, and call it from `drain()`.
  2. In `open_lane`: `let mut tasks = self.lock_tasks(); while let Some(done) = tasks.try_join_next() { report_lane_end(done); } tasks.spawn(..);`. `try_join_next` does not block, and it runs under the same non-async mutex the code already holds.
  3. Add a unit test in the `command_lanes.rs` test module. Open a lane, send a `ping`, drop its sender, and wait until the lane has finished: poll `lock_tasks().len()` with `tokio::time::timeout`, plus a `yield_now` loop or a `Notify`; do not use a fixed sleep. Then open a second lane and assert `lock_tasks().len() == 1`.
- **Refactoring:** Extract Function (`report_lane_end`) plus reap-on-insert.
- **Target paths:** `src/server/command_lanes.rs` (later `commands/lanes.rs`)
- **Effort:** S · **Risk:** low.
- **depends_on:** none
- **Verification:** `cargo test --lib server::command_lanes`, `cargo test --test server_integration`
- **Flagged by:** stability-patterns, rust-systems-contracts
- **Verifier verdict:** **CONFIRMED.**

---

### L05-05 — `state_store.rs` is a god file (the `StateStore` struct itself is cohesive)

- **Severity:** medium · **Category:** god-file
- **Smell:** Large Class (at file level), Divergent Change
- **Locations:** `src/server/state_store.rs`
  - 18-79 `ConfigProjection`
  - 81-325 `StateStore`
  - 327-380 `PolledMetrics`
  - 382-413 `apply_scene_config` / `apply_audio_config`
  - 415-553 reducer
  - 555-617 refresh DTOs
  - 619-680 `build_snapshot`
  - 682-695 `alias_entries`
  - 697-1478 tests
- **Evidence:** 696 production lines and 781 test lines. `StateStore` has 3 fields (`inner`, `hub`, `generation`), and every method is a guarded write plus a broadcast. **It is not a god object.** Items (1) and (3)-(7) above are pure functions or types with no lock and no hub. `b011b90` (+122) and `96a1236` (+220) grew the file by adding the refresh DTOs and the reducer helpers.
- **Impact:** the pure snapshot rules cannot be read or tested apart from the async store, and all the tests share one 781-line module.
- **Recommendation** (pure Move Module; one commit; no logic edits):
  1. Create `src/server/state/mod.rs` with `StateStore` (81-325) and `alias_entries` (a private fn; it has a single owner). Declare `pub mod state;` in `server/mod.rs`, and keep `pub mod state_store { pub use super::state::*; }` so these keep compiling: `tests/server_integration.rs:36`, `command_executor.rs:49`, `snapshot_refresh.rs:17-20`, `obs_supervisor.rs:19`, `stats_poller.rs:2`, `daemon.rs:20` and `command_lanes.rs:115`.
  2. `src/server/state/projection.rs`: `ConfigProjection` (keep `scene_config`/`audio_config` as `pub(crate)`), `apply_scene_config`, `apply_audio_config`, `build_snapshot`. Re-export from `state/mod.rs`.
  3. `src/server/state/reducer.rs`: `pub(super) fn apply_to_snapshot` and the private helpers `set_if_changed`, `mutate_snapshot`, `program_scene_changed`, `input_created`, `input_removed`, `input_mute_changed`, `input_volume_changed`. Add a doc line that points to `obs_event_adapter`'s three other exhaustive `ObsEvent` projections (`normalize_obs_event`, `needs_full_refresh`, `describe_obs_event`).
  4. `src/server/state/refresh_model.rs`: `ObsVersions`, `Listing`, `RawInputState`, `OutputFlags`, `RefreshedObsState`. Make `Listing::current_or_none` `pub(super)`.
  5. `src/server/state/metrics.rs`: `PolledMetrics`, with `read_from` and `write_into` as `pub(super)`.
  6. Split the test module the same way. `build_snapshot_*` and the scene-profile visibility tests go to `projection.rs`. `apply_event_*` and `changing_events_*` go to `reducer.rs`, rewritten as pure `ObsSnapshot` tests wherever they assert only snapshot content. Generation and fence tests stay in `mod.rs`. **The total test count must not change.** Record `cargo test --lib server::state_store -- --list | wc -l` before the change and compare after.
- **Refactoring:** Extract Module, Move Function
- **Target paths:** `src/server/state/{mod,projection,reducer,refresh_model,metrics}.rs`, `src/server/mod.rs`
- **Effort:** M · **Risk:** low (mechanical moves behind re-exports).
- **depends_on:** none
- **Verification:** `cargo test --lib server::state`, `cargo test --test server_integration`, clippy.
- **Flagged by:** refactoring-guru, code-perfection
- **Verifier verdict:** **CONFIRMED.** Listed every importer the shim must cover.

---

### L05-06 — Shared mutable state is passed around as raw primitives

- **Severity:** medium · **Category:** boundary / encapsulation
- **Smell:** Primitive Obsession, Inappropriate Intimacy, Data Clumps (`reconnecting` + `reconnect_tx` + `shutdown_tx`)
- **Locations:**
  - `src/server/daemon.rs:61-110`
  - `src/server/command_executor.rs:58-97, 867-873`
  - `src/server/obs_supervisor.rs:22-48, 214-216`
  - `src/server/snapshot_refresh.rs:32-37, 89-92`
  - `tests/server_integration.rs` 88, 124, 183, 226, 1001, 1044
- **Evidence:**
  - `obs: Arc<Mutex<Option<ObsClient>>>` is written by the supervisor (`serve`, 214 and 216) and read by the executor (`require_obs`, 867-873). Nothing names this install/clear/require protocol.
  - `config: Arc<Mutex<Config>>` is locked in **11** places: 8 in the executor (385, 435, 485, 524, 743, 762, 807, 838), 2 in the supervisor (66, 107) and 1 in the refresher (90).
  - `config_path` and the `config_file: Mutex<()>` live only in the executor. The rule "take `config_file` before `config`" is a comment (93-95), not a type.
  - `reconnecting: Arc<AtomicBool>` is stored in **5** places (obs_supervisor.rs 84, 119, 143, 262, 364) and loaded at executor:198. Its partner `reconnect_tx`/`reconnect_rx` travels separately.
  - The tests build these primitives by hand in 6 helpers.
- **Impact:** any holder can mutate any part of this state. Lock order and publish-after-write depend on discipline, and each new collaborator widens the config structs.
- **Recommendation** (one commit per type; under `src/server/shared/`):
  1. `shared/obs_link.rs`: `#[derive(Clone, Default)] pub struct ObsLink(Arc<Mutex<Option<ObsClient>>>)` with `install(&self, ObsClient)`, `clear(&self)` and `require(&self) -> Result<ObsClient>`. The body of `require` is `require_obs` verbatim, with `ObsctlError::ObsUnavailable` on `None`. The supervisor uses `install`/`clear`; the executor uses `require`. Add `impl From<Arc<Mutex<Option<ObsClient>>>> for ObsLink` for the transition.
  2. `shared/config_store.rs`: `#[derive(Clone)] pub struct ConfigStore { config: Arc<Mutex<Config>>, path: Option<PathBuf>, file_lock: Arc<Mutex<()>> }`. It provides:
     - `current() -> Config`
     - `with<R>(&self, f: impl FnOnce(&Config) -> R) -> R`
     - `projection() -> ConfigProjection`
     - `connection_settings() -> (Result<ObsConnectionParams>, ReconnectConfig)`, used by `connect_once` (106-112)
     - `require_path(&self, missing_text: &str) -> Result<&Path>`
     - `replace(&self, Config)`
     - `async fn lock_file(&self) -> MutexGuard<'_, ()>`

     Document the lock order on the type. L05-07 adds `install` and `edit_file`. **Moving `config_file` into an `Arc` shared by every clone keeps today's single-lock semantics,** because there is only one executor.
  3. `shared/supervisor_link.rs`: `#[derive(Clone)] pub struct SupervisorStatus(Arc<AtomicBool>)` with `set_reconnecting(bool)` and `is_reconnecting()` (L05-24 later swaps in a phase enum), and `#[derive(Clone)] pub struct ReconnectHandle(mpsc::Sender<()>)` with `async fn request(&self) -> Result<()>`, which maps a send failure to `ObsUnavailable` exactly as `cmd_reconnect_obs` (829-835) does.
  4. Update `CommandExecutorConfig`, `ObsSupervisorConfig` and `SnapshotRefresher::new` to take these types. `CommandExecutorConfig` drops from 10 to 7 fields (obs, config+config_path, reconnecting+reconnect_tx collapse). `SnapshotRefresher` takes `ConfigStore` (or just `ConfigProjection` via a closure).
  5. Migrate the 6 test helpers in the same commit, or keep `From` impls until L05-14.
- **Refactoring:** Encapsulate Field, Extract Class, Introduce Parameter Object
- **Target paths:** `src/server/shared/{mod,obs_link,config_store,supervisor_link}.rs`, `src/server/{daemon,command_executor,obs_supervisor,snapshot_refresh}.rs`, `tests/server_integration.rs`
- **Effort:** M · **Risk:** low to medium. Code moves under locks, and the lock order must be kept.
- **depends_on:** none
- **Verification:** `cargo test --lib server::`, `cargo test --test server_integration`, `cargo test --test architecture_boundaries` (`ObsLink` is in `server`, which may import `obs::client`)
- **Flagged by:** refactoring-guru, clean-code-guard, rust-systems-contracts
- **Verifier verdict:** **ADJUSTED.**
  - The config lock count is 11, not 12.
  - The `reconnecting` store count is 5, not 6.
  - The test construction sites are lines 88/124/183/226/1001/1044.
  - Added the `Arc` file-lock note and `connection_settings` mapped to 106-112.

---

### L05-07 — The config-file read-modify-write sequence is written three times, with three different missing-path errors

- **Severity:** medium · **Category:** duplication
- **Smell:** Duplicate Code, Shotgun Surgery
- **Locations:** `src/server/command_executor.rs` 369-411 (dump), 431-450 (reload_after_dump), 469-537 (edit_config_file), 792-817 (reload_config_from_disk)
- **Evidence:**
  - Each of `cmd_dump_config` (372-374), `edit_config_file` (476-478) and `reload_config_from_disk` (793-795) opens with `self.config_path.as_ref().ok_or_else(|| ObsctlError::ConfigInvalid(<different literal>))`. Then each takes `config_file.lock()`, loads from disk and swaps `*self.config.lock().await`.
  - `edit_config_file` and `reload_config_from_disk` then call `merge_config`; `reload_after_dump` does not (L05-08).
  - `edit_config_file` has a generic name, but its missing-path text (477) and its warning context (534) are scene-profile specific.
- **Impact:** the copies have already diverged once (L05-08).
- **Recommendation** (after L05-06):
  1. `ConfigStore::require_path(missing_text)`. Callers pass their existing literal unchanged, so the contract is kept.
  2. `async fn ConfigStore::install(&self, config: Config, state: &StateStore)`: swap memory, then `state.merge_config(&ConfigProjection::from_config(&config))`. This is the single place where a config becomes live.
  3. Move `ConfigWriteBase`, `config_write_base` and `config_file_would_change` (876-941) plus their two unit tests (1061-1116) into `config_store.rs`. Add `async fn edit_file<R>(&self, state, missing_text: &str, warn_context: &str, edit: impl FnOnce(&mut Config) -> Result<R>) -> Result<(Config, Vec<ValidationWarning>, R)>`, keeping the exact order: lock file, read base, refuse when the file is unreadable but present, edit, validate, write only if it changed, swap, merge, log warnings.
  4. `reload_config_from_disk` becomes `require_path → lock_file → load_with_warnings → install`.
  5. Do **not** change `reload_after_dump` in this commit unless L05-08 has already landed. Keep the behavior fix separate.
- **Refactoring:** Extract Method, Move Method to `ConfigStore`
- **Target paths:** `src/server/shared/config_store.rs`, `src/server/command_executor.rs` (later `commands/config_commands.rs`)
- **Effort:** M · **Risk:** low if the ordering inside `edit_file` is preserved.
- **depends_on:** L05-06
- **Verification:** `cargo test --test server_integration` (reload, dump and scene-profile tests), `cargo test --lib server::`
- **Flagged by:** refactoring-guru, clean-code-guard
- **Verifier verdict:** **CONFIRMED.** Added the generic `R` return and the move of the existing unit tests.

---

### L05-09 — OBS wire-JSON parsing is scattered across server modules (no anti-corruption layer)

- **Severity:** medium · **Category:** ddd-misplacement
- **Smell:** Duplicate Code, Feature Envy (the server knows OBS JSON keys), Divergent Change in `snapshot_refresh.rs`
- **Locations:**
  - `src/server/snapshot_refresh.rs:207-409`
  - `src/server/stats_poller.rs:63-73, 93-103`
  - `src/server/command_executor.rs:350-365, 414-424`
- **Evidence:**
  - `"outputActive"` is read in four places: `snapshot_refresh.rs:340` (`fetch_output_active`), `stats_poller.rs:64-67` (bitrate closure), `stats_poller.rs:94-97` (`output_duration_if_active`) and `command_executor.rs:354` (`toggle_output`).
  - The scene-names fetch `get_scene_list()` + `extract_resource_names(.., "scenes", "sceneName")` appears at executor 417-418 and refresh 213-214. The input-names fetch appears at executor 420-421 and refresh 242-246.
  - About 200 of the 409 lines in `snapshot_refresh.rs` are response decoding (`currentProgramSceneName`, `inputMuted`, `inputVolumeMul`, the `ListingRequest` keys). They are mixed with orchestration (39-131) and event routing (176-205).
  - `ObsStats::from_response` in `obs::state` is the precedent for typed decoding.
- **Impact:** a protocol change touches 3 files, and the orchestration is buried under JSON plumbing.
- **Recommendation:**
  1. Create `src/server/obs_gateway.rs`. It may import `obs::client`, `obs::requests` and `obs::validation`.
  2. Move these in unchanged, as `pub(crate)`: `fetch_scene_listing`, `fetch_input_states`, `fetch_input_state` (with its inner `field_or_warn`), `ListingRequest`, `fetch_listing`, `fetch_output_active`.
  3. Add `pub(crate) struct OutputStatus { active: Option<bool>, bytes: Option<u64>, duration_ms: Option<u64> }` with `fn from_response(&Value) -> Self`, plus `fn duration_if_active(&self) -> Option<u64>` that keeps the "missing active ⇒ false" rule of `output_duration_if_active`.
     - `active` is `Option`, so `toggle_output` keeps its `"toggled"` fallback and `fetch_output_active` keeps its default-false-with-warn.
     - Use it in `fetch_output_active`, the stats poller (replacing the closure at 63-73 and `output_duration_if_active`) and `toggle_output`.
     - Keep every `warn!` text byte-identical.
  4. Add `pub(crate) async fn scene_names(client) -> Result<Vec<String>>` and `input_names(client)`. Use them in `fetch_dumpable_obs_resources` and inside `fetch_scene_listing`/`fetch_input_states`.
  5. Add `pub(crate) async fn read_full_state(client, versions) -> Result<RefreshedObsState>` holding the body of `refresh_once` lines 64-87. `refresh_once` is left with: generation read, gateway call, projection, apply.
  6. Move the three `output_duration_if_active_*` tests (stats_poller.rs:109-125) to `obs_gateway` as `OutputStatus` tests.
- **Refactoring:** Extract Module (anti-corruption layer), Replace Data Value with Object (`OutputStatus`)
- **Target paths:** `src/server/obs_gateway.rs`, `src/server/snapshot_refresh.rs`, `src/server/stats_poller.rs`, `src/server/command_executor.rs` (later `commands/obs_control.rs`, `commands/config_commands.rs`)
- **Effort:** M · **Risk:** low. Preserve the degrade-not-fail semantics of each fetch exactly. Scene listing and input states fail the refresh; profiles, collections and outputs degrade.
- **depends_on:** none
- **Verification:** `cargo test --lib server::`, `cargo test --test server_integration`, `cargo test --test obs_client_integration`
- **Flagged by:** refactoring-guru, code-perfection
- **Verifier verdict:** **ADJUSTED.**
  - The stats_poller line numbers were wrong (the reviewer cited 130-175, 139-142 and 167-170, which are test-module lines). The real ones are 63-73 and 93-103.
  - `OutputStatus.active` was made `Option<bool>` so all three callers keep their distinct fallbacks.

---

### L05-10 — The connect-path refresh and the refresh worker can run concurrently; an older full refresh can overwrite a newer one and still report itself current

- **Severity:** medium · **Category:** concurrency (hypothesis)
- **Smell:** race condition, temporal coupling
- **Locations:**
  - `src/server/obs_supervisor.rs:198-212, 289-300, 320-328`
  - `src/server/state_store.rs:199-219` (`apply_full_refresh`), `458-483` (`mutate_snapshot` list arms)
  - `src/server/snapshot_refresh.rs:58-130`
- **Evidence:**
  - `attempt_connect` starts the event pump and the refresh worker (289-300) **before** `serve` runs `publish_initial_snapshot` → `refresh_until_current` (198, 320-328). That uses a **separate** `SnapshotRefresher`, so the two refreshes are not serialized.
  - A `SceneListChanged` during the initial fetch makes the pump `try_send` to the worker, which runs a second `refresh_once` concurrently.
  - `apply_full_refresh` calls `Self::broadcast`, not `commit` (line ~217), so it does not bump `generation`.
  - `mutate_snapshot` returns `false` for `SceneListChanged`, `ProfileListChanged` and `SceneCollectionListChanged`, so those events do not bump it either.
  - Result: if the initial fetch (started before the list change) finishes after the worker's fetch (started after it), it overwrites the newer list, sees `generation() == generation_before`, and reports current. Nothing refreshes again until the next list-changed event.
  - Reasoned from the code; not reproduced.
- **Impact:** a rare, stale scene, profile or collection list right after connect, lasting until the next list-changed event.
- **Recommendation** (separate behavior-fix commit, after L05-01). Pick one option:
  - **A (simplest).** Route the initial snapshot through the worker. `spawn_refresh_worker` returns the sender plus a way to await completion of a given nudge (for example a `oneshot::Sender<Result<()>>` carried in the channel message, changing `mpsc::Sender<()>` to `mpsc::Sender<RefreshRequest>`). `serve` sends one request and awaits it. The worker is serial, so refreshes cannot overlap. To keep the bounded-retry semantics of `refresh_until_current` (`MAX_REFRESH_RETRIES` and its warn text), have the worker run `refresh_until_current` for an initial request and `refresh_once` for a coalesced nudge.
  - **B.** Give `StateStore` refresh ordering: an `AtomicU64 refresh_seq`, `begin_refresh() -> RefreshTicket { generation, seq }`, and `apply_full_refresh(.., ticket)` that drops a ticket older than the last applied one and reports it as stale (returns `true`, so the caller re-fetches).
  - Either way, add a deterministic unit test for the ordering rule. With B it is fully synchronous in the `state/mod.rs` tests: apply two `RefreshedObsState` values in reverse ticket order and assert the second is rejected and the snapshot keeps the newer list.
- **Refactoring:** serialize writers through a single queue (A), or introduce a sequence token (B).
- **Target paths:** `src/server/obs_supervisor.rs`, `src/server/snapshot_refresh.rs` (later `supervisor/refresh.rs`), `src/server/state_store.rs` (later `state/mod.rs`)
- **Effort:** M · **Risk:** medium. With A, installing the client still waits on the first full refresh, which is today's latency.
- **depends_on:** L05-01
- **Verification:** the new ordering unit test, then `cargo test --test server_integration`.
- **Flagged by:** stability-patterns, doubt-driven-development
- **Verifier verdict:** **CONFIRMED** as a hypothesis. Added how option A keeps the bounded-retry warning, and the exact option-B semantics.

---

### L05-11 — `spawn_event_pump` is misplaced; wire log-target literals are duplicated; `log_obs_event` bypasses `ServerLog`

- **Severity:** medium · **Category:** code-smell / wire contract
- **Smell:** Magic String / Duplicate Code, Misplaced Function
- **Locations:**
  - `src/server/snapshot_refresh.rs:151, 176-205`
  - `src/server/obs_supervisor.rs:59`
  - `src/server/obs_event_adapter.rs:162-172`
  - `src/server/command_executor.rs:112`
  - `src/server/daemon.rs:83`
- **Evidence:**
  - `spawn_event_pump` routes events to the state store, the hub and the refresh trigger. That is event routing, not refreshing.
  - `"obsctl_rs::server::obs_supervisor"` appears 3 times (obs_supervisor.rs:59, snapshot_refresh.rs:151, obs_event_adapter.rs:169). `"obsctl_rs::server::command_executor"` (112) and `"obsctl_rs::server::daemon"` (83) appear once each.
  - `log_relay.rs:20-25` documents that clients filter on `LogEvent::target`, and `tests/server_integration.rs:1193` asserts the executor value. These strings are a wire contract.
  - `log_obs_event` calls `hub.publish_log` directly. Every other relayed message goes through `ServerLog`, which also writes tracing. So OBS event descriptions are the only relayed lines missing from the file log.
- **Impact:** a module move can change a log target by accident, which is a contract break. The file log is also inconsistent with the IPC log.
- **Recommendation:**
  1. In `src/server/log_relay.rs` add `pub(crate) mod targets { pub const DAEMON: &str = "obsctl_rs::server::daemon"; pub const SUPERVISOR: &str = "obsctl_rs::server::obs_supervisor"; pub const COMMAND_EXECUTOR: &str = "obsctl_rs::server::command_executor"; }`, with a doc line saying these are wire values that must not follow module renames. Replace the 5 literals.
  2. Add a unit test in `log_relay.rs` that asserts the three constants' exact values.
  3. Derive `Clone` on `ServerLog`. Change `log_obs_event(hub: &BroadcastHub, event)` to `log_obs_event(log: &ServerLog, event)`, calling `log.info(message)`. The event pump builds a `ServerLog::new(hub, targets::SUPERVISOR)`. **This is a behavior change:** there is one extra tracing line per OBS event in the file log, and the IPC output is unchanged. Say so in the commit message.
  4. Move `spawn_event_pump` to `src/server/supervisor/event_pump.rs`, or next to `connection_scope.rs` before the directory split.
- **Refactoring:** Replace Magic Literal with Named Constant, Move Function
- **Target paths:** `src/server/log_relay.rs`, `src/server/obs_event_adapter.rs`, `src/server/snapshot_refresh.rs`, `src/server/supervisor/event_pump.rs`
- **Effort:** S · **Risk:** low.
- **depends_on:** none (step 4 is easiest after L05-01)
- **Verification:** `cargo test --lib server::`, `cargo test --test server_integration` (target assertion at line 1193), `cargo test --test tui_session`
- **Flagged by:** refactoring-guru, code-perfection
- **Verifier verdict:** **CONFIRMED.**

---

### L05-12 — Success replies are untyped `json!` with free-form English; the CLI prints them verbatim, outside i18n

- **Severity:** medium · **Category:** api-contract (cross-lane with ipc/cli)
- **Smell:** Primitive Obsession (stringly-typed replies), inconsistent abstraction
- **Locations:**
  - `src/server/command_executor.rs` 140, 210-219, 242, 282, 293, 303, 317, 364, 587, 765, 786-789, 834, 853
  - `src/cli/client_commands.rs:213-218` (`print_result_message`)
- **Evidence:**
  - Typed wire results exist for dump, the scene profiles and server status: `DumpConfigResult`, `SetSceneProfileResult`, `SaveSceneProfileResult`, `DeleteSceneProfileResult`, `SceneProfileListing`, `ServerStatus`.
  - Every other command builds `json!({"message": format!(..)})` or an ad-hoc object: ping, obs_status, set_scene, set_profile/collection, mute/unmute/toggle, volume, toggle_stream/record, clear_scene_profile, validate, reload, reconnect, shutdown.
  - `print_result_message` prints `result["message"]` as is. So CLAUDE.md's "every message shown to a user goes through `rust_i18n::t!`" is unmet for the output of every successful proxy command.
- **Impact:** the wire shape is defined implicitly in about 15 places, the README IPC tables cannot be checked against types, and proxy-command output cannot be localized without parsing English.
- **Recommendation:**
  - **Stage 1 (no wire change):**
    1. Add `#[derive(Serialize, Deserialize)]` DTOs to `src/ipc/protocol.rs`: `MessageReply { message: String }`, `ObsStatusReply { connected, current_scene, obs_studio_version, obs_websocket_version, last_error }`, `ValidateConfigReply { valid: bool, warnings: Vec<String> }` and `ReloadConfigReply { message: String, warnings: Vec<String> }`. Use the same field names and order as the current `json!`.
    2. Return them through `serialize_result`.
    3. Pin the JSON in `server_integration` tests by asserting the **server-produced** response objects, not hand-written fixtures (CLAUDE.md).
  - **Stage 2 (public contract change; one unit):** add a structured field next to `message` (for example `action: "scene_set"`, `target`). The CLI renders it via `t!("cli.reply.scene_set", target = ..)` and falls back to `message`. In the same change, update the README IPC Protocol table, `locales/en.yml`, `contrib/locales/uk.yml`, `localization::SUPPORTED_LOCALES` (if needed), and `cli_integration` plus `server_integration`. Coordinate with the cli and ipc lanes.
- **Refactoring:** Replace Data Value with Object (typed reply DTOs)
- **Target paths:** `src/ipc/protocol.rs`, `src/server/commands/{obs_control,daemon_control,config_commands,scene_profiles}.rs`, `src/cli/client_commands.rs` (stage 2), `README.md`, `locales/en.yml`, `contrib/locales/uk.yml`
- **Effort:** M · **Risk:** stage 1 is low if the JSON is pinned; stage 2 is a public contract change.
- **depends_on:** L05-03 (easier after it)
- **Verification:** `cargo test --lib ipc::protocol`, `cargo test --test server_integration`, `cargo test --test cli_integration`
- **Flagged by:** code-review-and-quality, api-and-interface-design
- **Verifier verdict:** **ADJUSTED.**
  - The reviewer quoted the comment at 772-773 ("clients match on it") as proof that reply prose is a contract. That comment is about the `logs`-topic line `"Config reloaded"`, not the reply's `message` field, so that evidence was removed.
  - Expanded the location list to every `json!` reply.
  - Marked the finding cross-lane.

---

### L05-14 — `daemon::run` is a Long Method composition root, and the test harness copies the wiring six times, some with sleep-based readiness

- **Severity:** medium · **Category:** test-smell / composition
- **Smell:** Long Method, Duplicate Code (test fixtures), sleep-based synchronization
- **Locations:**
  - `src/server/daemon.rs:25-135`
  - `tests/server_integration.rs` 70-142, 160-200, 226-252, 1001-1060
  - `src/server/command_lanes.rs:119-137`
- **Evidence:**
  - `daemon::run` (110 lines) does all of the following: config resolution, socket prepare, hub/state creation, config seeding, 4 shared primitives, IPC bind, signal install, executor and supervisor construction, lanes, spawn and shutdown.
  - `CommandExecutor::new(CommandExecutorConfig {` occurs **8** times: daemon.rs:89, command_lanes.rs:125, and tests/server_integration.rs:88, 124, 183, 226, 1001, 1044.
  - Fixed readiness sleeps: `tokio::time::sleep(Duration::from_millis(20))` at tests 104, 140, 1017 and 1060.
  - `wait_for_ipc_available` (286-295) already polls on a condition and is used at 199 and 252.
  - CLAUDE.md forbids sleep-based readiness in test helpers.
- **Impact:** every constructor change (L05-06) has to be made 8 times, and the tests can flake on slow machines.
- **Recommendation:**
  1. Create `src/server/wiring.rs` with `pub struct DaemonInputs { pub config: Config, pub config_path: Option<PathBuf>, pub socket_path: PathBuf, pub obs: Option<ObsClient>, pub registry: ClientRegistry }` and `pub struct DaemonServices { pub hub: Arc<BroadcastHub>, pub state: StateStore, pub lanes: Arc<ExecutorLanes>, pub supervisor: ObsSupervisor, pub shutdown_tx, pub shutdown_rx }`. Add `pub async fn DaemonServices::build(inputs) -> Self`, which seeds the state with `merge_config` exactly as daemon.rs:58-60 does, before anything binds. Tests that do not want a supervisor simply do not spawn `services.supervisor`.
  2. Make `daemon::run` read as: `resolve_and_load_config(&options)?` (extract lines 27-42 into `fn resolve_and_load_config(options) -> Result<(Config, PathBuf, PathBuf), i32>`), `socket_path::prepare`, `IpcServer::bind_with_registry`, `DaemonServices::build`, spawn the supervisor, `ipc_server.run`, drain, `shut_down`. Keep the order: merge_config seeding happens **before** the IPC bind.
  3. Migrate the 6 integration helpers and the `command_lanes` test helper to `DaemonServices::build`. Replace each fixed `sleep(20ms)` readiness wait (104, 140, 1017, 1060) with `wait_for_ipc_available(&socket_path)`.
  4. After the migration, remove the transitional shims from §4.4 in one commit.
  5. `tests/server_integration.rs` is 2,759 lines. Flag a later split by command group (`server_obs_commands.rs`, `server_config_commands.rs`, `server_scene_profiles.rs`, `server_supervisor.rs`, each with the inline `mod support { .. }` pattern) to the tests lane.
- **Refactoring:** Extract Function, Introduce Factory (composition root)
- **Target paths:** `src/server/wiring.rs`, `src/server/daemon.rs`, `src/server/mod.rs`, `tests/server_integration.rs`, `src/server/command_lanes.rs`
- **Effort:** M · **Risk:** low.
- **depends_on:** L05-06
- **Verification:** `cargo test --test server_integration` (run it 5 times to check for flakes), `cargo test --lib server::command_lanes`, `cargo build --release`
- **Flagged by:** refactoring-guru, code-complete, testing-strategies
- **Verifier verdict:** **ADJUSTED.**
  - The constructor count is 8, not 9.
  - Listed the exact sleep lines.
  - Noted that `wait_for_ipc_available` is condition polling, which is acceptable.
  - Clarified the `DaemonServices` field set.

---

### L05-13 — Small duplications in the executor; a doc comment attached to the wrong function

- **Severity:** low · **Category:** duplication / docs
- **Smell:** Duplicate Code, misplaced comment
- **Locations:** `src/server/command_executor.rs` 201-207, 221-228, 761-766, 863-865, 943-965
- **Evidence:**
  - `cmd_server_status` (205-207) and `cmd_get_snapshot` (225-227) hand-write the exact mapping `serialize_result` (960-963) already provides, with the same message format.
  - `cmd_validate_config` (764) duplicates `warning_messages` (863-865).
  - The `scenes_hidden_by` doc block (943-954) runs straight into `serialize_result`'s doc (955-959), so rustdoc attaches both paragraphs to `serialize_result`, and `scenes_hidden_by` (965) has no doc.
  - `drop(snap)` at 201 is redundant: `snap` is an owned clone that is not used afterwards.
- **Recommendation:**
  1. `serialize_result(status, "server status")` and `serialize_result(snap, "snapshot")`. The messages stay byte-identical: `"failed to serialize server status: {e}"` and `"failed to serialize snapshot: {e}"`.
  2. Use `Self::warning_messages(&warnings)` in `cmd_validate_config`.
  3. Move lines 943-954 directly above `fn scenes_hidden_by`.
  4. Remove `drop(snap)` at 201.
  5. When L05-03 lands, put `serialize_result`, `warning_messages` and `log_config_warnings` in `commands/reply.rs`.
- **Refactoring:** Inline into the existing helper, Move Comment
- **Target paths:** `src/server/command_executor.rs`
- **Effort:** S · **Risk:** none.
- **depends_on:** none
- **Verification:** `cargo test --lib server::`, `cargo doc --no-deps` (check the rendered docs of both fns), clippy
- **Flagged by:** code-simplification, clean-code-guard
- **Verifier verdict:** **CONFIRMED.**

---

### L05-15 — Whole-snapshot clones for one-field reads; full-snapshot JSON serialization under the write lock on every change

- **Severity:** low · **Category:** performance (unmeasured)
- **Smell:** unnecessary copying, Feature Envy on snapshot internals
- **Locations:**
  - `src/server/command_executor.rs` 191, 211, 270-272, 562, 681
  - `src/server/state_store.rs:128-131` (`commit`), `273-287` (`broadcast`)
- **Evidence:**
  - Five places clone the whole `ObsSnapshot` (`state.snapshot()` = `read().await.clone()`), including scenes, inputs and scene_profiles with their hidden lists:
    - `cmd_server_status` to read `connected` and `last_error`.
    - `cmd_obs_status` to read 5 scalars.
    - `cmd_set_named_selection` to test membership in one `Vec`.
    - The two scene-profile commands to count hidden scenes.
  - `scene_aliases`/`audio_aliases` (145-167) already show the right pattern: project under the read guard.
  - `commit` and `broadcast` run `serde_json::to_value(snapshot)` on the whole snapshot under the write lock, for every changing event, including each `InputVolumeChanged` while a fader is dragged. The ordering rationale (269-272) is valid.
- **Recommendation:**
  1. Add projection readers next to `scene_aliases`: `connection_summary() -> ConnectionSummary { connected, last_error, current_scene, obs_studio_version, obs_websocket_version }`, `knows_name(select: fn(&ObsSnapshot) -> &[String], name: &str) -> bool`, and `scenes_hidden_by(&[String]) -> usize` (moved from the executor). Use them in the executor.
  2. Do not change broadcast-under-lock without a measurement. First add a `debug!` timing around `broadcast()`. Consider a pre-serialized `Arc<str>` or debouncing volume broadcasts only if profiling shows contention.
- **Refactoring:** Move Function (projection into `StateStore`)
- **Target paths:** `src/server/state/mod.rs`, `src/server/commands/{daemon_control,obs_control,scene_profiles}.rs`
- **Effort:** S · **Risk:** low.
- **depends_on:** L05-05 (for the destination file)
- **Verification:** `cargo test --lib server::`, `cargo test --test server_integration`
- **Flagged by:** performance-optimization, code-review-and-quality
- **Verifier verdict:** **CONFIRMED.**

---

### L05-16 — Reconnect requests queue (capacity 4, awaited send) and replay as back-to-back reconnects

- **Severity:** low · **Category:** concurrency
- **Smell:** unbounded replay of idempotent commands
- **Locations:** `src/server/daemon.rs:67`, `src/server/command_executor.rs:829-835`, `src/server/obs_supervisor.rs:247-252, 330-349`
- **Evidence:**
  - `mpsc::channel::<()>(4)`, and `cmd_reconnect_obs` does `send(()).await`.
  - `reconnect_rx` is polled only in `wait_before_retry` and `wait_for_disconnect`, not during `connect_once` or `publish_initial_snapshot` (up to 3 full refreshes). Requests sent in those windows queue up, and each one later tears down a fresh connection.
  - A 5th request blocks that client's lane.
  - The refresh channel already coalesces (capacity 1 + `try_send`, snapshot_refresh.rs:136-150).
- **Recommendation** (behavior change; flag it in the commit):
  1. Change the channel capacity to 1 (daemon.rs:67, and the test helpers).
  2. `ReconnectHandle::request` (L05-06) uses `try_send`. `TrySendError::Full` means a reconnect is already pending: return `Ok`, so the reply stays `{"message":"reconnect triggered"}`. `TrySendError::Closed` maps to `ObsUnavailable`, as today.
  3. Add a test: send `reconnect_obs` 3 times rapidly against a real supervisor and the fake OBS, and assert at most 2 new handshakes, using the fake server's connection counter (added in L05-01).
- **Refactoring:** coalesce through a capacity-1 channel
- **Target paths:** `src/server/shared/supervisor_link.rs`, `src/server/daemon.rs`, `tests/server_integration.rs`
- **Effort:** S · **Risk:** low.
- **depends_on:** L05-06, L05-01
- **Verification:** `cargo test --test server_integration`
- **Flagged by:** stability-patterns
- **Verifier verdict:** **CONFIRMED.**

---

### L05-17 — Dead or test-only surface: `ServerOptions.headless` is never read; `seed_for_tests` is public production API

- **Severity:** low · **Category:** dead-code
- **Smell:** Dead Code, Speculative Generality
- **Locations:** `src/server/options.rs:3-7`, `src/cli/router.rs:236-257`, `src/server/state_store.rs:169-184`
- **Evidence:**
  - `run_server` consumes `headless` (241) before it builds `ServerOptions` (253-256). `daemon::run` reads only `options.config_path` (27-29), and `grep '\.headless' src` finds nothing.
  - `seed_for_tests` is `pub` with no production caller; its own doc says so (169-179). It is referenced 3 times in `tests/server_integration.rs` and in the `state_store` unit tests.
- **Recommendation:**
  1. Remove `headless` from `ServerOptions` and from router.rs:253-256. Keep the CLI flag, because `run_server` still uses it.
  2. Mark `seed_for_tests` `#[doc(hidden)]`. A `test-support` cargo feature is an alternative, but `#[cfg(test)]` alone will not work, because integration tests build against the non-test lib.
- **Refactoring:** Remove Parameter
- **Target paths:** `src/server/options.rs`, `src/cli/router.rs`, `src/server/state_store.rs`
- **Effort:** S · **Risk:** none.
- **depends_on:** none
- **Verification:** `cargo build --release`, `cargo test --all-targets --all-features`, clippy
- **Flagged by:** clean-code-guard, code-simplification
- **Verifier verdict:** **CONFIRMED.**

---

### L05-18 — Connect failure logged twice to the file log; a request failure reported as a "malformed response"

- **Severity:** low · **Category:** error-handling / diagnostics
- **Smell:** duplicate side effect, misleading error message
- **Locations:** `src/server/obs_supervisor.rs:176-180`, `src/server/snapshot_refresh.rs:331-345`
- **Evidence:**
  - `record_connect_failure` does `warn!("OBS connection failed: {error}")` and then `self.log.warn(format!("OBS unavailable: {error}"))`. `ServerLog::warn` already calls `warn!` (log_relay.rs:46-49), so the file log gets two lines per failed attempt with different wording.
  - `fetch_output_active` folds `request(..).await.ok()` and a missing key into one `None`, and always logs `"Malformed {request_name} response: missing `outputActive`"`, even on a timeout or a disconnect. `fetch_listing` (299-302) already separates the two cases (`"Missing {} response"`).
- **Recommendation:**
  1. Delete the bare `warn!` at obs_supervisor.rs:177. Remove the `warn` import if it becomes unused.
  2. While moving `fetch_output_active` into `obs_gateway` (L05-09), split it: `let Ok(resp) = client.request(request).await else { warn!("Missing {request_name} response, defaulting to false"); return false; };` followed by the existing malformed check, mirroring `fetch_listing`.
- **Refactoring:** Remove Duplicate Statement, Split Conditional
- **Target paths:** `src/server/obs_supervisor.rs`, `src/server/obs_gateway.rs`
- **Effort:** S · **Risk:** none (file-log text only).
- **depends_on:** L05-09 for step 2 only
- **Verification:** `cargo test --lib server::`, `cargo test --test server_integration`
- **Flagged by:** clean-code-guard
- **Verifier verdict:** **ADJUSTED.** The dependency on L05-09 applies to step 2 only; step 1 can land immediately.

---

### L05-19 — Daemon falls back to a predictable, shared `/tmp` config path that it later rewrites

- **Severity:** low · **Category:** security
- **Smell:** insecure default
- **Locations:** `src/server/daemon.rs:27-31, 93, 238-241`; `src/config/paths.rs:4-20`
- **Evidence:**
  - `config::paths::config_path()` returns `None` only when `OBSCTL_CONFIG` is unusable **and** `directories::ProjectDirs` fails (for example, no `HOME`). In that case `fallback_config_path()` returns `/tmp/obsctl_config.yml`.
  - The daemon loads that file (33) and passes it as `config_path` to the executor (93). `dump-config` and the scene-profile edits then write the file and its `.bak` there.
  - On a multi-user host, another local user can pre-create the file and so choose the host, port and `socket_path` the daemon uses. Socket paths are still validated against relative paths and symlinks.
  - The OBS password stays in an env var and auth is challenge-response, so this is config injection, not a credential leak.
- **Recommendation:**
  1. Preferred: replace the fallback with a startup failure. Use `startup_failure(<message via t! if user-facing>, ObsctlError::ConfigInvalid(..))`, which uses the **existing** `ConfigInvalid` exit code, so no new variant or README Exit Codes row is needed. Add an `en.yml`/`uk.yml` key if the message goes through i18n.
  2. Alternative: fall back under `$XDG_RUNTIME_DIR`, but only after verifying it is owned by the current user with mode `0700`. `support::fs` already has permission helpers (`secure_permissions`, mode checks).
  3. Add a unit test for path resolution with the fallback branch forced. Inject the resolver to avoid mutating the process env, or use a serial test.
- **Refactoring:** replace the fallback with an explicit failure
- **Target paths:** `src/server/daemon.rs`, `locales/en.yml`, `contrib/locales/uk.yml`
- **Effort:** S · **Risk:** low. It affects only environments with no resolvable config directory.
- **depends_on:** none
- **Verification:** `cargo test --lib server::daemon` (new), `cargo test --test cli_integration`
- **Flagged by:** security-and-hardening
- **Verifier verdict:** **CONFIRMED.**

---

### L05-20 — Synchronous file I/O on tokio worker threads while holding async mutexes

- **Severity:** low · **Category:** performance
- **Smell:** blocking call in async context
- **Locations:** `src/server/command_executor.rs` 386-390 (dump), 486, 520 (edit), 432 (reload_after_dump), 801 (reload), 903-922 (`config_write_base`)
- **Evidence:** `load_with_warnings`, `dump_config_mod::write_backup` and `write_atomic` are `std::fs` calls made inline in async fns while the `config_file` tokio mutex is held. Config files are small, so this is normally microseconds, but a slow or networked home directory stalls a runtime worker that also serves other lanes and the supervisor.
- **Recommendation:** once the code lives in `ConfigStore` (L05-07), wrap the disk steps in `tokio::task::spawn_blocking` and keep the file lock guard held across the `.await`, so exclusion is unchanged. Map `JoinError` to `ObsctlError::Io(std::io::Error::other(..))` or the closest existing local variant. Add no new variant.
- **Refactoring:** move blocking work to the blocking pool
- **Target paths:** `src/server/shared/config_store.rs`
- **Effort:** S · **Risk:** low. `Config` must be `Send + 'static` to move into the closure; clone it.
- **depends_on:** L05-07
- **Verification:** `cargo test --test server_integration` (dump, reload and scene-profile tests)
- **Flagged by:** rust-systems-contracts, stability-patterns
- **Verifier verdict:** **ADJUSTED.**
  - Corrected the line list.
  - Named a concrete `JoinError` mapping, and checked that `ObsctlError::Io` exists (it is used at router.rs:246).

---

### L05-21 — Sentinel `""` in the refresh model; name validation re-inlined in argument parsing

- **Severity:** low · **Category:** code-smell
- **Smell:** Primitive Obsession (sentinel string), Duplicate Code (name rule inlined)
- **Locations:** `src/server/state_store.rs:566-584, 620-622, 666`; `src/server/snapshot_refresh.rs:301, 320`; `src/server/command_args.rs:87-99`
- **Evidence:**
  - `Listing.current: String`, where `""` means "OBS did not report a selection" (doc at 569). It is converted by `current_or_none` for profiles and collections, while `build_snapshot` reads `refreshed.scenes.current` raw (`current_scene: Some(current_scene.clone())`). A `Listing` with an empty current scene would publish `Some("")`.
  - `fetch_listing` manufactures the sentinel (301, 320).
  - `required_string_array` calls `trim_and_validate_token_with_max_len(raw, MAX_TARGET_TOKEN_LENGTH)`, which is exactly `domain::names::checked_name` (names.rs:78-80), and then folds with `to_ascii_lowercase()`, which is exactly `normalized_name`.
- **Recommendation:**
  1. Change `Listing.current` to `Option<String>` and `Listing::new(names, current: Option<String>)`. `fetch_listing` passes `None` where it passes `""` today. `fetch_scene_listing` passes `Some(validated)`. `build_snapshot` uses `refreshed.scenes.current.clone()`, and `active: Some(name) == current`. Delete `current_or_none`. Update the state tests that construct `Listing`.
  2. In `required_string_array`, call `checked_name(raw)` instead of the inlined helper. The error type and text are identical because `checked_name` delegates to the same function. Dedupe on `name.to_ascii_lowercase()` as today, and add a doc line saying it equals `normalized_name(raw)`. Do not use `unwrap_or_else` fallbacks.
- **Refactoring:** Replace Magic Value with Option, reuse the canonical helper
- **Target paths:** `src/server/state/refresh_model.rs`, `src/server/state/projection.rs`, `src/server/obs_gateway.rs`, `src/server/commands/args.rs`
- **Effort:** S · **Risk:** low.
- **depends_on:** L05-05, L05-09 (for the destination files)
- **Verification:** `cargo test --lib server::`, `cargo test --lib domain::names`, `cargo test --test server_integration`
- **Flagged by:** code-complete, code-perfection
- **Verifier verdict:** **ADJUSTED.** Step 2 was simplified to `checked_name`, which is the exact delegate. The reviewer's `unwrap_or_else` fallback was unnecessary.

---

### L05-22 — `StateStore` hand-builds the IPC `state` envelope and states the topic twice

- **Severity:** low · **Category:** boundary
- **Smell:** Feature Envy (wire envelope), Data Clump (topic + envelope)
- **Locations:** `src/server/state_store.rs:273-287`, `src/ipc/session.rs:36-50`, `src/ipc/protocol.rs:349-373`
- **Evidence:** `broadcast()` builds `ServerMessage::Event { topic: Topic::State, data }` and then calls `hub.publish(Topic::State, msg)`. The hub already has `publish_log` and `publish_obs_event`, which build their envelopes inside `ipc` (`ServerMessage::log_event`/`obs_event` plus `serialize_payload`). `state` is the only topic whose envelope is built outside `ipc`.
- **Recommendation:**
  1. Add `pub fn ServerMessage::state_event(data: Value) -> Self`, or a generic `try_state_event<T: Serialize>(&T) -> Result<Self, serde_json::Error>`, to `ipc/protocol.rs`. Then add `pub fn BroadcastHub::publish_state<T: Serialize>(&self, payload: &T) -> Result<(), serde_json::Error>`. Both are generic or `Value`-based, so `ipc` still imports nothing from `obs::*` and `tests/dependency_boundaries.rs` stays green.
  2. Keep today's failure behavior. `broadcast()` warns and skips on a serialization error, whereas `serialize_payload` substitutes an `_serialization_error` object. Use the `Result`-returning form and keep the warn-and-skip in `StateStore`.
  3. `StateStore::broadcast` becomes `if let Err(e) = hub.publish_state(snapshot) { warn!(..); return; } debug!(..)`.
- **Refactoring:** Move Function into an ipc envelope constructor
- **Target paths:** `src/ipc/protocol.rs`, `src/ipc/session.rs`, `src/server/state/mod.rs`
- **Effort:** S · **Risk:** low; the wire bytes are unchanged.
- **depends_on:** none
- **Verification:** `cargo test --lib ipc::`, `cargo test --lib server::`, `cargo test --test dependency_boundaries --test architecture_boundaries`, `cargo test --test tui_session`
- **Flagged by:** refactoring-guru
- **Verifier verdict:** **CONFIRMED.**

---

### L05-23 — No architecture guard protects the server-internal layering

- **Severity:** low · **Category:** build-tooling / fitness function
- **Smell:** missing fitness function
- **Locations:** `tests/architecture_boundaries.rs` (285 lines; helpers `rust_files`, `production_source`, `extract_imports`, `normalize_import`, `imports_crate_nested_module` at 53-263), `tests/dependency_boundaries.rs` (361 lines)
- **Evidence:** the existing guards cover cli/tui → `obs::client`, ipc → `obs::*`, and domain → `ipc::protocol`/`obs::client`. Nothing prevents `server/state` or `server/commands` from importing `obs::requests`, `config::loader`/`writer` or `tokio_tungstenite`. The `b011b90` split already re-mixed gateway parsing with orchestration.
- **Recommendation** (after L05-05, L05-09 and L05-06/07 land). Add tests to `tests/architecture_boundaries.rs` that reuse its existing `use`-scan helpers:
  1. `server_state_model_is_pure`: `src/server/state/{projection,reducer,refresh_model,metrics}.rs` must not import `tokio`, `crate::obs::requests`, `crate::config::loader` or `crate::config::writer`, nor `crate::obs::client` items **other than `ObsEvent`**. The reducer matches on `ObsEvent`, which is defined in `obs::client` today. Allow-list exactly `obs::client::ObsEvent`. The alternative is a cross-lane move of `ObsEvent` into an `obs::events` module, to be raised with the obs lane.
  2. `only_gateway_decodes_obs_responses`: within `src/server`, only `obs_gateway.rs` and `supervisor/**` may import `crate::obs::validation`.
  3. `only_config_store_touches_config_files`: within `src/server`, only `shared/config_store.rs` may import `crate::config::loader` or `crate::config::writer`. `daemon.rs` is the exception for `loader::load_runtime`: either allow-list it or route startup loading through `ConfigStore`/`wiring`.
  4. CLAUDE.md documents that `use`-scans miss fully-qualified paths. In the same tests, add a substring check over the production source for `crate::config::writer::` and `crate::obs::validation::` in the forbidden files.
- **Refactoring:** Add Architecture Test
- **Target paths:** `tests/architecture_boundaries.rs`
- **Effort:** S · **Risk:** none.
- **depends_on:** L05-05, L05-09, L05-07
- **Verification:** `cargo test --test architecture_boundaries`
- **Flagged by:** code-review-and-quality
- **Verifier verdict:** **ADJUSTED.**
  - As written by the reviewer, rule 1 would have failed on day one: `state/mod.rs` and `state/reducer.rs` must import `crate::obs::client::ObsEvent`. Added the allow-list.
  - Rule 3 would have failed on `daemon.rs`'s `loader::load_runtime`. Added that exception.
  - The reviewer's `get_` / `set_` builder-prefix rule was replaced with a module-level `obs::validation` rule that a `use`-scan can actually check.

---

### L05-24 — Supervisor run loop: reconnect config read twice; `reconnecting` writes spread over five sites

- **Severity:** low · **Category:** code-smell
- **Smell:** implicit state machine (boolean flag), duplicate read
- **Locations:** `src/server/obs_supervisor.rs:64-93, 101-145, 233-274, 363-370`
- **Evidence:**
  - `run` locks `config` to read `reconnect` (65-68), and `connect_once` locks it again on every pass to read the same field plus `connection` (106-112).
  - `self.reconnecting.store(..)` appears at 84, 119, 143, 262 and 364. The phase (connecting, connected, backing off, stopped) is implicit in a bool toggled at five points. The comment at 114-118 records an earlier bug in exactly this area.
  - `wait_before_retry` checks `*self.shutdown.borrow()` inside the select (257) and again after the loop (269).
- **Recommendation:**
  1. Extract `struct BackoffState { cfg: ReconnectConfig, policy: ReconnectPolicy }` with `fn new(cfg)` and `fn sync(&mut self, latest: ReconnectConfig)` (the body of 128-131). `run` builds it from the first `connect_once` read: make `connect_once` take `&mut Option<BackoffState>` and initialize it on the first pass. That removes the separate read at 65-68 without changing when settings are picked up.
  2. Replace the bool writes with `SupervisorStatus::set_phase(SupervisorPhase::{Connecting, Connected, BackingOff, Stopped})` (from L05-06). `is_reconnecting()` returns `matches!(phase, Connecting | BackingOff)`. Check the mapping against today's writes: 119 → Connecting, 143 → Connected, 84/262/364 → Stopped. Today nothing sets `true` during backoff after a failed attempt; the flag stays `true` from 119. So `BackingOff` maps to reconnecting = `true`, which keeps the `server-status.reconnecting` wire field byte-identical in every state.
  3. Split `obs_supervisor.rs` (473 lines, no in-file tests) into `supervisor/mod.rs` (`ObsSupervisor`, `run`, `connect_once`, `attempt_connect*`, `serve`, `wait_before_retry`, `wait_for_disconnect`, `stop_supervising`, `BackoffState`) and `supervisor/outcomes.rs` (`SupervisionEnd`, `ConnectOutcome`, `DisconnectReason`, `ConnectedSession`). Place `connection_scope.rs`, `event_pump.rs`, `refresh.rs` and `stats_poller.rs` beside them (§4.4).
- **Refactoring:** Replace Type Code with State enum, Extract Class (`BackoffState`), Extract Module
- **Target paths:** `src/server/supervisor/{mod,outcomes}.rs`, `src/server/shared/supervisor_link.rs`
- **Effort:** M · **Risk:** low to medium (shutdown and reconnect races). Rely on the existing supervisor integration tests.
- **depends_on:** L05-01, L05-06
- **Verification:** `cargo test --test server_integration` (supervisor tests near 204-300 and ~2501), `cargo test --lib server::`
- **Flagged by:** refactoring-guru, stability-patterns
- **Verifier verdict:** **ADJUSTED.** Added the explicit write → phase mapping, so the `reconnecting` wire field provably does not change.

---

## 6. Strengths to preserve

- **Single write path with a generation fence.** `StateStore::commit` bumps the counter under the write guard, and the doc explains why a refresh cannot miss both the write and the bump (state_store.rs:110-131).
- **Exhaustive `PolledMetrics::read_from` literal.** A new poller-owned field cannot silently stop surviving refreshes (state_store.rs:337-372).
- **Exhaustive matches with no `_ =>`** in `mutate_snapshot`, `needs_full_refresh`, `normalize_obs_event` and `describe_obs_event`. A new `ObsEvent` variant is a compile error until every projection handles it.
- **Coalescing refresh channel** (capacity 1 + `try_send`) with a `Weak` self-sender (snapshot_refresh.rs:133-174). Reuse it for reconnect (L05-16).
- **Bounded `refresh_until_current`** (`MAX_REFRESH_RETRIES`) that announces the degraded outcome instead of returning a silent `Ok`.
- **Per-connection command lanes with `LANE_DEPTH = 32`.** They keep per-client order and back-pressure only the noisy client.
- **Shutdown:** one shared deadline, it names the task that failed to stop, and it keeps exit 0 honestly (daemon.rs:152-236).
- **Typed outcome enums** `ConnectOutcome`, `DisconnectReason` and `SupervisionEnd`, which carry level, message and `last_error` together.
- **`edit_config_file` ordering:** write before swap, refuse an unreadable-but-present file, skip no-op writes, documented lock order (command_executor.rs:83-96, 469-537). Keep this exact ordering when it moves into `ConfigStore`.
- **`ConfigProjection::from_config`** is the single Config → snapshot entry, with normalization of the active-profile spelling.
- **Table-driven `NamedSelection` and `ListingRequest`.**
- **`require_obs` before target resolution,** so an unreachable daemon says `ObsUnavailable`, not not-found.
- **`startup_failure`** routes exit codes through `ObsctlError::exit_code`.
- **`command_args`** is a real pure seam with explicit caps (`MAX_HIDDEN_SCENES_PER_PROFILE` sized against `MAX_IPC_LINE_BYTES`) and unit tests.
- **Deliberate reuse of existing error variants** (`ObsRequestFailed`, `ObsUnavailable`, `ConfigInvalid`) to avoid public-contract churn, each documented at the call site. Keep this discipline in every refactor above.

---

## 7. Refuted findings appendix

None. All 24 reviewer findings survived verification. 12 were **ADJUSTED** (line numbers, counts, history claim, recommendation corrections):

- **L05-01:** stats_poller lines wrong; reference cycle added; no custom `Drop`.
- **L05-03:** 12 fields, not 11; false "grew after b011b90" claim removed.
- **L05-06:** 11 lock sites and 5 flag sites.
- **L05-08:** hard dependency on L05-07 dropped.
- **L05-09:** stats_poller lines wrong; `OutputStatus.active` is `Option`.
- **L05-12:** misread comment at 772-773 removed from the evidence.
- **L05-14:** 8 constructor sites, not 9.
- **L05-18:** step 1 no longer depends on L05-09.
- **L05-20:** line list corrected; `JoinError` mapping named.
- **L05-21:** simplified to `checked_name`.
- **L05-23:** the guard as written would fail on `ObsEvent` and on `daemon.rs`'s loader import.
- **L05-24:** explicit write → phase mapping added.

The other 12 were **CONFIRMED** unchanged in substance: L05-02, 04, 05, 07, 10, 11, 13, 15, 16, 17, 19 and 22.
