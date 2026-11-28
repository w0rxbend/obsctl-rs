# Lane X4: Rust contracts

- **Lane:** X4-rust-contracts
- **Scope:** `Cargo.toml`, `Cargo.lock`, error types in `src/`, async task lifecycle, ownership, `unsafe`, lints, clippy config.
- **Date:** 2026-11-28
- **Repo:** `/home/worxbend/Projects/obsctl-rs` (crate `obsctl-rs`, lib `obsctl_rs`, binary `obsctl`, edition 2024)
- **Reviewer:** X4 lane. **Verifier/report writer:** adversarial pass. The verifier re-opened every cited location.

## Skills applied

| Skill | How it was used |
|---|---|
| `rust-systems-contracts` | Manifest, edition and MSRV contract. Ownership before clones and mutexes. How errors reach the caller. Unsafe review. Drove X4-01/03/09/15/16 (task and handle ownership), X4-06/07 (error propagation), X4-12/13/23 (features, lints, `rust-version`), X4-18 (unsafe). Applied its rule to "match existing warning/lint policy": X4-13 is staged, not big-bang. |
| `rust-linux-apps` | Ratatui parts only. Blocking disk work on executor threads (X4-10, X4-11 logger note). Release target and native dependency train (X4-12). systemd `Restart=on-failure` interaction (X4-02). GTK/Relm4/D-Bus parts do not apply: the project has no desktop UI. |
| `clean-code-guard` (review mode) | Swallowed errors (X4-02, X4-05). Long parameter lists (X4-09). YAGNI (X4-12, X4-16). Dead code (X4-11, X4-14). Boundary handling (X4-20). |
| `code-perfection` | Every finding names a catalog smell and a treatment. Its Scala style section does not apply. |
| `refactoring-guru` | Catalog names for techniques (Move Module, Extract Class, Introduce Parameter Object, Remove Dead Code). |

**Cargo runs.** Only the reviewer lane ran cargo: `cargo clippy ... -W clippy::pedantic -W clippy::nursery`, `cargo tree -d`, and a scratch-copy `cargo check --lib` with lib modules set to `pub(crate)`. The verifier did **not** run cargo (lane rule). The verifier did not re-measure lint counts or dead-code counts from cargo output. Those numbers are marked "reviewer-measured" below. Everything else was re-checked by reading the source.

---

## 1. Summary

Counts after verification: **high 2, medium 9, low 14, refuted 0** (25 findings kept; 13 ADJUSTED, 12 CONFIRMED).

1. **High, X4-01.** `reconnect-obs` leaks the old WebSocket and 3 tasks per reconnect. A reference cycle keeps them alive: event pump → refresh worker → `ObsClient` → `req_rx` open. After that, every OBS event is applied twice and two stats pollers write stats.
2. **High, X4-02.** One transient `accept()` error (EMFILE etc.) ends the IPC accept loop. The daemon removes its socket and exits **0**, so systemd `Restart=on-failure` never restarts it.
3. **Medium, X4-03 / X4-04.** Daemon resources. The lanes `JoinSet` keeps every finished lane until shutdown (unbounded growth). Sessions never see the shutdown signal, so with a TUI connected, shutdown always burns the 5 s grace and logs "steps incomplete".
4. **Medium, X4-07 / X4-08.** DDD and layering. `ObsctlError` is a 21-variant god enum inside `domain`, carrying IPC, OBS, systemd and io vocabulary. There are two dependency cycles: `ipc → server` (ClientRegistry) and `config → ipc` (socket path policy).
5. **Medium, X4-09.** The `Arc<Mutex<Option<ObsClient>>>` + `Arc<AtomicBool>` + `Arc<Mutex<Config>>` data clump is wired by hand in 8 `CommandExecutor::new` sites. The config lock order is a comment, not a type.
6. **Medium, X4-05 / X4-10.** The CLI turns every connect error, security refusals included, into "server unavailable". The TUI does sync config I/O inside an `async fn`, and it bypasses the daemon's config file lock.
7. **Medium, X4-11 / X4-12 / X4-13.** Manifest. Unused `anyhow` and `tracing-appender`. `native-tls` pulls OpenSSL into a ws://-only binary. No `[lints]`, no `clippy.toml`, no `rust-version`, although let-chains need 1.88.
8. **Low.** Dead or test-only pub items (X4-14). Per-subscriber snapshot clone and encode (X4-15). A redundant cancel channel (X4-16). Borrowed error codes for internal faults (X4-17). A duplicated unsafe env helper (X4-18). `Result<(),()>` and String error channels (X4-19). Unredacted tracing in `ServerLog` (X4-20). Unchecked casts (X4-21, X4-25). TUI literal exit code (X4-22). Manifest feature bloat (X4-23). `ObsEvent` living inside the restricted `obs::client` (X4-24). X4-06 was downgraded to low: the startup re-wrap changes only the exit code, and no message is doubled.

---

## 2. Prior refactor assessment

Checked with `git show --stat`.

- **b011b90** ("split oversized modules"). Extracted `server/command_args.rs` (+352), `server/snapshot_refresh.rs` (+409) and `server/stats_poller.rs` (+173) from `obs_supervisor.rs` (−580) and `command_executor.rs` (−483). These are cohesive modules, a real split. But **task ownership was never modelled**. The extracted `spawn_*` free functions call `tokio::spawn` and return nothing joinable. This is the root of X4-01: the split moved code without giving the tasks an owner.
- **96a1236** ("single write path"). A real boundary improvement: `StateStore::commit` plus the generation fence, and `serve()` owns install/clear of the client. It still left the shared-state data clump threaded through daemon, executor, supervisor and test helpers (X4-09).
- **c516762 / 5ba49a8.** Removed most duplication and moved env mutation into `support::validation::test_env`. One copy was missed: `ipc/socket_path.rs` tests (X4-18). 5ba49a8 "pruned dead code", but rustc cannot report dead `pub` items while every module is `pub` from `lib.rs` (X4-14). The never-constructed `DumpConfigFailed` survived.
- **231137c.** Derived the topic and error-code tables from one source. A good contract boundary. Keep it.
- **26c7d26.** Centralised startup config resolution for the CLI. The daemon path still re-wraps typed errors (X4-06).
- **Never touched by any refactor round:** the error type itself (X4-07), dependency direction beyond `obs::client` (X4-08), and the manifest. Since 0.6.0, `Cargo.toml` changed only in release commits plus `9ba71a8` (X4-11/12/13/23).
- **Verdict.** The earlier rounds produced real file-level splits in `server/`. They did not produce ownership boundaries or layer boundaries. The next round should model ownership (`ConnectionTasks`, `ObsLink`, `SharedConfig`), cut the two cycles, and narrow errors per bounded context.

---

## 3. Proposed module split for this scope

### Before (relevant files only)

```
src/
  lib.rs                      every module `pub`
  domain/errors.rs            ObsctlError (21 variants, all contexts) + exit_code()
  obs/client.rs               ObsClient, ObsEvent, ObsSession, handshake, run_client_task, cancel channel
  ipc/unix_server.rs          accept loop (break on error), detached sessions, imports server::client_registry
  ipc/socket_path.rs          socket path policy (parse/resolve/default) + bind/cleanup/stale fs ops
  config/loader.rs            imports ipc::socket_path::resolve_server_socket_path
  server/client_registry.rs   IPC session counter
  server/daemon.rs            hand wiring of Arcs, re-wraps load errors
  server/command_executor.rs  10-field config struct, config_file lock, require_obs
  server/obs_supervisor.rs    7-field config, fire-and-forget per-connection tasks
  server/stats_poller.rs      tokio::spawn, no owner
  server/snapshot_refresh.rs  tokio::spawn x2, no owner
  server/command_lanes.rs     JoinSet never reaped until drain
Cargo.toml                    no [lints], no rust-version, unused deps, native-tls
```

### After

```
src/
  lib.rs                      cli, localization, runtime, service, support -> pub(crate)        [X4-14]
  error.rs                    NEW  ObsctlError (verbatim) + exit_code() + variant guard,
                                   + all From<DomainError|ObsError|IpcError> for ObsctlError   [X4-07]
  domain/errors.rs            DomainError {SceneNotFound, AudioInputNotFound, ProfileNotFound,
                                   SceneCollectionNotFound, AliasAmbiguous, CommandParse, InvalidAlias}
                                   (temporary shim: pub use crate::error::ObsctlError)           [X4-07 p2]
  obs/error.rs                NEW  ObsError                                                      [X4-07 p3]
  obs/events.rs               NEW  ObsEvent (moved from obs/client.rs, re-exported there)        [X4-24]
  obs/client.rs               ObsClient, handshake, run_client_task; no cancel channel;
                                   ObsSession carries the client-task AbortHandle               [X4-01, X4-16]
  ipc/error.rs                NEW  IpcError {Connect{kind,message}, Protocol, Timeout}           [X4-05, X4-07 p3]
  ipc/client_registry.rs      MOVED from server/                                                 [X4-08]
  ipc/unix_server.rs          accept back-off, session JoinSet + shutdown fan-out,
                                   ExecutorGone, (later) pre-encoded frames                    [X4-02,04,19,15]
  ipc/socket_path.rs          bind / cleanup / stale-socket fs ops only; re-exports moved policy
  support/socket_path_policy.rs NEW  SocketPathValidationError, default_socket_path,
                                   parse_server_socket_path, parse_optional_..., resolve_...,
                                   validate_socket_path, ensure_private_socket_parent,
                                   is_valid_runtime_dir                                          [X4-08]
  config/loader.rs            imports support::socket_path_policy (no ipc edge)
  server/shared.rs            NEW  ObsLink, SharedConfig (encodes file-then-config lock order)   [X4-09]
  server/wiring.rs            NEW  DaemonServices factory (daemon + test helpers)                [X4-09]
  server/connection_tasks.rs  NEW  ConnectionTasks(JoinSet<()>), dropped = aborted               [X4-01]
  server/stats_poller.rs      spawn into &mut ConnectionTasks
  server/snapshot_refresh.rs  spawn into &mut ConnectionTasks
  server/obs_supervisor.rs    ConnectedSession owns tasks; serve() drops them + aborts WS task
  server/command_lanes.rs     reap finished lanes in open_lane                                   [X4-03]
  server/daemon.rs            thin; uses DaemonServices; passes typed errors through            [X4-06]
  tui/geometry.rs             NEW  checked cell/ratio helpers                                    [X4-25]
Cargo.toml                    rust-version, [lints], dep cleanup, feature trims, test-support feature
clippy.toml                   NEW
tests/architecture_boundaries.rs  new rules (see below)
```

**Verifier corrections to the reviewer's split:**

1. The reviewer proposed `config/socket_location.rs` for the socket path policy and called it pure, with no fs side effects. That is wrong. `default_socket_path` calls `is_valid_runtime_dir`, which calls `support::fs::ensure_private_dir` (`ipc/socket_path.rs:307-313`). `parse_server_socket_path` calls `validate_socket_path` (`:104-120`). `config/schema.rs:106` also uses `resolve_configured_socket_path` for validation. The destination is now **`src/support/socket_path_policy.rs`**: `support` is a leaf module that config and ipc may both depend on, and it already holds `fs` and `validation`.
2. The reviewer put `From<DomainError> for ObsctlError` in `domain/errors.rs`, then added a guard saying "domain must not reference `crate::error`". That contradicts itself. **All `From` impls go in `src/error.rs`.** The aggregate depends on the contexts; no context depends on the aggregate.
3. The reviewer's allow-list for `obs::client` importers inside `src/server` missed `daemon.rs` (`use crate::obs::client::ObsClient;` at line 11). It now has 5 files: `daemon.rs`, `obs_supervisor.rs`, `command_executor.rs`, `stats_poller.rs`, `snapshot_refresh.rs`.

### Responsibility per new file

| File | Responsibility |
|---|---|
| `src/error.rs` | Application-level aggregate error. The single source for `exit_code()` and `PublicErrorCode` mapping. Hosts every `From` adapter. |
| `src/domain/errors.rs` | Only pure-domain failures (target not found, ambiguous alias, parse). No io, transport or systemd variants. |
| `src/obs/error.rs` | OBS transport failures. Keeps the source error, not a String. |
| `src/ipc/error.rs` | IPC transport failures. Keeps `io::ErrorKind`, so the CLI can tell "daemon absent" apart from "unsafe path". |
| `src/obs/events.rs` | The `ObsEvent` value type: data, not transport. |
| `src/ipc/client_registry.rs` | Live IPC session counter plus drop guard. |
| `src/support/socket_path_policy.rs` | Which socket path is acceptable and what the default is. Read-only fs checks. |
| `src/server/connection_tasks.rs` | Owns the per-OBS-connection tasks. Dropping it aborts them. |
| `src/server/shared.rs` | `ObsLink` (current client + reconnecting flag) and `SharedConfig` (config, file lock, path; lock order encoded). |
| `src/server/wiring.rs` | Builds the daemon object graph once, for `daemon.rs` and the test helpers. |
| `src/tui/geometry.rs` | Checked ratio → cell conversion and midpoint helpers. |

### Move table

| Item | From | To | Finding |
|---|---|---|---|
| `ObsctlError`, `impl ObsctlError::exit_code`, test module with variant guard | `src/domain/errors.rs` | `src/error.rs` | X4-07 p1 |
| `ObsEvent` | `src/obs/client.rs:30-73` | `src/obs/events.rs` | X4-24 |
| `ClientRegistry`, `ClientGuard` (+tests) | `src/server/client_registry.rs` | `src/ipc/client_registry.rs` | X4-08 |
| `SocketPathValidationError` (+Display), `default_socket_path`, `require_absolute`, `ensure_private_socket_parent`, `validate_socket_path`, `parse_server_socket_path`, `parse_optional_server_socket_path`, `resolve_server_socket_path`, `is_valid_runtime_dir` (+their tests) | `src/ipc/socket_path.rs:11-133, 307-313` | `src/support/socket_path_policy.rs` | X4-08 |
| `config_file: Mutex<()>`, `config_path` | `CommandExecutor` (`command_executor.rs:71-97`) | `SharedConfig` in `src/server/shared.rs` | X4-09 |
| `obs`/`obs_handle` + `reconnecting` fields | `CommandExecutorConfig`, `ObsSupervisorConfig`, `SnapshotRefresher` | `ObsLink` in `src/server/shared.rs` | X4-09 |
| Hand wiring of state/hub/Arcs/channels | `server/daemon.rs:58-110`, `tests/server_integration.rs` helpers | `src/server/wiring.rs::DaemonServices` | X4-09 |
| `cancel_tx`/`cancel_rx` | `src/obs/client.rs` | deleted | X4-16 |

### Migration order

1. Manifest-only: X4-11 (a), X4-12. Trivial, independent.
2. Bug fixes, each its own commit with a test: X4-03, X4-02, X4-01.
3. Pure moves + guards: X4-24, X4-08 (keep re-export shims for one PR, then remove them).
4. Wiring: X4-09.
5. X4-04 (needs the X4-09 wiring to be readable, but not strictly required).
6. Errors: X4-06, X4-05, then X4-07 phases 1 → 4, one bounded context per PR.
7. X4-13 staged lints, then X4-25 and the cast lints.
8. Remaining lows in any order: X4-14 → X4-17, X4-15, X4-16, X4-18 → X4-23.

### New architecture guards (tests/architecture_boundaries.rs)

Extend the existing `extract_imports`/`imports_crate_nested_module` helpers (lines 204-268). Each rule gets its own `#[test]` and a self-test for grouped imports, like `thin_client_guard_catches_grouped_obs_client_imports` (line 23).

- `src/ipc` must not import `crate::server` (after X4-08 step 1).
- `src/config` must not import `crate::ipc` (after X4-08 step 2).
- Within `src/server`, only `daemon.rs`, `obs_supervisor.rs`, `command_executor.rs`, `stats_poller.rs`, `snapshot_refresh.rs` may import `obs::client` (after X4-24).
- `src/domain` must not import `crate::error` (after X4-07 phase 2 removes the shim).
- `src/tui` must not import `config::writer` (only after X4-10 step 2, if adopted).

Known limitation (CLAUDE.md): the guards match `use` statements only. Fully-qualified inline paths slip through. Reviewers must still grep `crate::server::` in `src/ipc` by hand.

---

## 4. Findings

### X4-01: Per-connection OBS tasks and the old WebSocket outlive `reconnect-obs`

- **Severity:** high. **Category:** concurrency.
- **Smell:** Temporal coupling, hidden ownership (detached tasks with no owner).
- **Locations:** `src/server/obs_supervisor.rs:191-222` (serve), `:276-302` (attempt_connect), `:330-349` (wait_for_disconnect); `src/server/stats_poller.rs:49-62`; `src/server/snapshot_refresh.rs:145-205`; `src/obs/client.rs:137-176` (handshake), `:302-351` (run_client_task).
- **Evidence:**
  - `attempt_connect` spawns three tasks and keeps no handle:
    ```rust
    spawn_stats_poller(client.clone(), self.state.clone());
    let refresh_tx = spawn_refresh_worker(self.snapshot_refresher(&client, &versions), Arc::clone(&self.hub));
    spawn_event_pump(event_rx, self.state.clone(), Arc::clone(&self.hub), refresh_tx);
    ```
  - On `DisconnectReason::ReconnectRequested`, `serve()` only does `*self.obs_handle.lock().await = None;` (line 215), and `run` hits `continue` (line 77).
  - `run_client_task` exits only when `req_rx.recv()` returns `None` (every `ObsClient` clone dropped) or the socket closes.
  - The cycle: `run_client_task` holds `event_tx` → the event pump loops on `event_rx` → the pump holds the strong `refresh_tx` → the refresh worker loops while any strong sender lives → the worker holds `SnapshotRefresher` with an `ObsClient` clone → `req_rx` never closes.
  - The stats poller holds another clone, and its requests keep succeeding because the socket is open. It breaks only on a failed request (`stats_poller.rs:58-62`).
  - `tests/server_integration.rs` has no reconnect test against a live fake OBS. Its `reconnect` hits are only channel wiring at lines 79-132 and 177-180.
- **Impact:** Each `obsctl reconnect` while OBS is up leaks one TCP connection and 3 tasks. The old pump applies every OBS event a second time (`state.apply_event`, `hub.publish_obs_event`). Two pollers call `update_stats` with separate `BitrateTracker`s, which gives jittery bitrate and double state broadcasts. The leak is unbounded over the daemon's lifetime.
- **Recommendation:** a bug fix. Ship it as its own commit, separate from refactors.
  1. Add `src/server/connection_tasks.rs`: `pub(crate) struct ConnectionTasks(tokio::task::JoinSet<()>);` with `new()` and `spawn(&mut self, fut)`. Dropping a `JoinSet` aborts its tasks.
  2. Change `spawn_stats_poller`, `spawn_refresh_worker`, `spawn_event_pump` to take `tasks: &mut ConnectionTasks` and call `tasks.spawn(...)` instead of `tokio::spawn`.
  3. Add a `tasks: ConnectionTasks` field to `ConnectedSession` (`obs_supervisor.rs:467-473`) and build it in `attempt_connect`.
  4. In `serve()`, destructure `tasks`. After `*self.obs_handle.lock().await = None;`, call `drop(tasks);` explicitly, so the abort point is visible.
  5. In `handshake` (`client.rs:163-170`), keep the `JoinHandle` of `run_client_task`. Expose its `AbortHandle` as a new `ObsSession` field (e.g. `pub task: tokio::task::AbortHandle`). Carry it in `ConnectedSession` and abort it in `serve()` on every exit path. The socket then closes even if a stray `ObsClient` clone survives in an in-flight executor command.
  6. Leave `wait_for_disconnect`'s exit semantics unchanged.
- **Technique:** Introduce owning type; Encapsulate Collection.
- **Target paths:** `src/server/connection_tasks.rs`, `src/server/obs_supervisor.rs`, `src/server/stats_poller.rs`, `src/server/snapshot_refresh.rs`, `src/obs/client.rs`, `tests/support/fake_obs_server.rs`, `tests/server_integration.rs`.
- **Effort:** M. **Risk:** Low. Aborting the refresh worker mid-fetch is safe: it publishes only through `StateStore` under its lock, and the generation fence covers stale fetches. Aborting `run_client_task` drops pending oneshots, and callers see `ObsUnavailable`, the same as a socket drop today.
- **Depends on:** none.
- **Verification:** Write a new test in `tests/server_integration.rs`. Start with the existing OBS-supervisor helper, wait until connected, and send `reconnect_obs`. Then assert, through a new explicit handle on `tests/support/fake_obs_server.rs` (a closed-connection counter or oneshot, **no sleeps**, per CLAUDE.md), that the first connection closed and exactly one is active. Run `cargo test --test server_integration` and `cargo test --lib server::`.
- **Skills:** rust-systems-contracts, clean-code-guard.
- **Verdict:** CONFIRMED. Line ranges checked. `serve` ends at 222, not 224.

### X4-02: A transient `accept()` error stops the daemon with exit 0

- **Severity:** high. **Category:** error-handling.
- **Smell:** Error swallowed as normal termination.
- **Locations:** `src/ipc/unix_server.rs:89-113`; `src/server/daemon.rs:118-134`; `src/service/systemd_user_service.rs:33-34`.
- **Evidence:**
  ```rust
  Err(e) => {
      error!("IPC accept error: {e}");
      break;
  }
  ```
  `daemon::run` treats the end of the loop as a normal stop. It logs "IPC accept loop stopped", drains, removes the socket in `shut_down`, and returns `0`. The comment at 127-130 says 0 is intentional *for requested* stops. The generated unit has `Restart=on-failure` and `RestartSec=10`. EMFILE, ENFILE, ECONNABORTED and ENOMEM are transient accept(2) errors.
- **Impact:** fd exhaustion, for example from status-bar scripts or hotkeys running many CLI invocations, kills the daemon for good. It deletes its socket, and systemd reads the exit as a clean stop.
- **Recommendation:** a bug fix, in a separate commit.
  1. Add `const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(100);` in `unix_server.rs`.
  2. Extract `fn on_accept_error(err: &io::Error) -> AcceptAction` (`Retry`, `Fatal`). Keep `Retry` for all kinds at first.
  3. On `Err(e)`: `warn!`, then `tokio::select!` between `sleep(ACCEPT_ERROR_BACKOFF)` and `shutdown.changed()` (break if true), then `continue`.
  4. Optional follow-up: past N consecutive failures, return `std::io::Result<()>` from `run`. `daemon.rs` then maps it to a non-zero exit via `ObsctlError::IpcConnectionFailed(..).exit_code()`, and systemd restarts the daemon.
- **Technique:** Replace error exit with retry policy; Extract Function.
- **Target paths:** `src/ipc/unix_server.rs` (and `src/server/daemon.rs` for step 4).
- **Effort:** S. **Risk:** Low. The back-off bounds the retry loop.
- **Depends on:** none.
- **Verification:** Unit-test `on_accept_error` in the `unix_server.rs` tests (EMFILE is hard to force). Run `cargo test --lib ipc::unix_server` and `cargo test --test ipc_integration`.
- **Skills:** clean-code-guard, rust-linux-apps.
- **Verdict:** CONFIRMED.

### X4-03: ExecutorLanes `JoinSet` keeps every finished lane until shutdown

- **Severity:** medium. **Category:** concurrency, resource leak.
- **Smell:** Unbounded collection.
- **Locations:** `src/server/command_lanes.rs:40-101`.
- **Evidence:** `open_lane` (93-100) calls `self.lock_tasks().spawn(async move { executor.serve(rx).await })` for every accepted connection. Finished tasks are reaped only in `drain()` (71-78), which runs once at shutdown. A tokio `JoinSet` keeps each completed task until `join_next`/`try_join_next` is called. Every CLI proxy command opens one connection (`cli/client_commands.rs:43-51`).
- **Impact:** Memory grows without bound in a long-running daemon. A one-per-second poller adds about 86k entries per day. Shutdown `drain` walks them all.
- **Recommendation:**
  1. Add `fn reap_finished(tasks: &mut JoinSet<()>)`: `while let Some(done) = tasks.try_join_next() { if let Err(e) = done { warn!("A command lane ended abnormally: {e}"); } }`.
  2. In `open_lane`, take the guard once, call `reap_finished(&mut guard)`, then `guard.spawn(...)`.
  3. Reuse the same warning text in `drain`, through a small `fn log_lane_result(Result<(), JoinError>)`, so the string exists once.
  4. Keep the std `Mutex`: `try_join_next` does not await.
- **Technique:** Extract Function.
- **Target paths:** `src/server/command_lanes.rs`.
- **Effort:** S. **Risk:** None.
- **Depends on:** none.
- **Verification:** Write a unit test in the `command_lanes.rs` tests using `test_lanes()` (line 119). Open 3 lanes and drop their senders. Await their completion: drain-with-deadline style, or loop on `yield_now` until `try_join_next` would succeed, with no sleeps. Open a 4th lane and assert `lanes.lock_tasks().len() == 1`. Run `cargo test --lib server::command_lanes`.
- **Skills:** rust-systems-contracts.
- **Verdict:** CONFIRMED.

### X4-04: IPC sessions never see the shutdown signal

- **Severity:** medium. **Category:** concurrency.
- **Smell:** Missing cancellation propagation.
- **Locations:** `src/ipc/unix_server.rs:89-113` (accept loop), `:116-200` (`run_session`); `src/server/command_lanes.rs:59-78`; `src/server/daemon.rs:118-134, 163, 173-209`.
- **Evidence:** `tokio::spawn(run_session(stream, hub, tx, registry));` (line 98). The spawn is detached and never gets `shutdown`. `run_session` holds `command_tx` until its peer hangs up. A lane ends only when every sender is dropped. The `drain()` doc says so itself: "without one, a client that stays connected would keep the daemon here". `shut_down` then waits out `TASK_SHUTDOWN_GRACE = 5s` and logs "obsctl server shutdown finished with steps incomplete".
- **Impact:** Every SIGTERM or `shutdown-server` while a TUI is subscribed takes 5 s and logs a false "incomplete" warning. Clients get no clean close.
- **Recommendation:** a behavior change (faster, cleaner shutdown). Ship it separately.
  1. Pass `shutdown.clone()` into `run_session`. Add an arm `_ = shutdown.wait_for(|s| *s) => break` to its select loop.
  2. In `IpcServer::run`, spawn sessions into a local `JoinSet<()>`. After the accept loop ends, await it. `daemon.rs` already bounds the overall wait, so either pass a deadline or let `run` return the `JoinSet` for `shut_down` to join under the same deadline. The second option is preferred: one deadline, as today.
  3. Leave the `dispatch_and_forward` reply tasks unchanged. They hold only the writer.
- **Technique:** Introduce Parameter (shutdown receiver); Encapsulate Collection (session JoinSet).
- **Target paths:** `src/ipc/unix_server.rs`, `src/server/daemon.rs`.
- **Effort:** M. **Risk:** A client that is mid-command at shutdown can lose its reply. The 5 s timeout already behaves the same way.
- **Depends on:** none (reads better after X4-09).
- **Verification:** Write a new test in `tests/server_integration.rs`: subscribe a client to `state`, send `true` on the shutdown watch, then assert that the server task finishes within `tokio::time::timeout(1s)` and that the client reads EOF. Run `cargo test --test server_integration` and `cargo test --lib ipc::unix_server`.
- **Skills:** rust-systems-contracts, rust-linux-apps.
- **Verdict:** CONFIRMED.

### X4-05: The CLI proxy swallows the real IPC connect error

- **Severity:** medium. **Category:** error-handling.
- **Smell:** Swallowed error, error context loss.
- **Locations:** `src/cli/client_commands.rs:43-51`; `src/ipc/unix_client.rs:151-175`.
- **Evidence:**
  ```rust
  let mut client = IpcClient::connect(&self.socket_path).await.map_err(|_| {
      ObsctlError::ServerUnavailable { socket_path: ..., message: server_unavailable_hint() }
  })?;
  ```
  `IpcClient::connect` returns distinct messages: `"unsafe socket path: {error}"` (validation, line 152-156), `"socket path is not a Unix socket"` (158-161), a raw io error (162-163), and the connect io error (167-169). All of them reach the user as the "start the daemon" hint.
- **Impact:** A security refusal (symlinked or non-private socket dir) is reported as "daemon not running". The user is told to start a daemon that is already running.
- **Recommendation:** keep exit code 3 and the JSON code `SERVER_UNAVAILABLE`. `PublicErrorCode` already maps both variants to `ServerUnavailable` (`ipc/protocol.rs:827-828`). Only the message improves.
  1. Make `IpcClient::connect` keep the cause kind. Smallest option: on the final `UnixStream::connect` error, and on the `ensure_socket_file` NotFound path, return a dedicated signal. Either add the `ipc::error::IpcError::Connect { kind, message }` type from X4-07 phase 3, or, before that exists, a private helper `fn daemon_absent(kind: io::ErrorKind) -> bool` (`NotFound | ConnectionRefused`) used inside `connect` to build `ServerUnavailable` there.
  2. In `ProxyCtx::send`, replace `map_err(|_| ...)` with a match. Only the daemon-absent case becomes `ServerUnavailable { hint }`. Every other error is returned unchanged (`IpcConnectionFailed`, exit 3).
  3. Messages are user-facing. If the hint text changes, it must go through `rust_i18n::t!` (`server_unavailable_hint` already does).
- **Technique:** Replace a catch-all `map_err` with a discriminating match.
- **Target paths:** `src/cli/client_commands.rs`, `src/ipc/unix_client.rs`.
- **Effort:** S. **Risk:** The message text changes on non-NotFound paths. Exit code and JSON code do not. Check the README examples.
- **Depends on:** none (cleaner with X4-07 phase 3).
- **Verification:** Add a new `tests/cli_integration.rs` case where the socket path points at a regular file in a private tempdir: stderr contains "not a Unix socket", exit 3. The existing `server_status_without_server_exits_3` must still pass. Run `cargo test --test cli_integration`.
- **Skills:** clean-code-guard.
- **Verdict:** CONFIRMED.

### X4-07: `ObsctlError` is a god error enum living in `domain`

- **Severity:** medium. **Category:** ddd-misplacement.
- **Smell:** Large Class (god enum), Divergent Change, Inappropriate Intimacy (domain knows the transports).
- **Locations:** `src/domain/errors.rs:1-108`; `src/ipc/protocol.rs:821-847`; `src/obs/client.rs` (String-wrapping `map_err` sites); `src/ipc/unix_client.rs:151-175`.
- **Evidence:** 21 variants in `domain::errors` cover:
  - IPC transport: `IpcConnectionFailed`, `IpcProtocolError`, `IpcTimeout`, `ServerUnavailable`.
  - OBS transport: `ConnectionFailed`, `AuthenticationFailed`, `ObsUnavailable`, `RequestTimeout`, `ObsRequestFailed`.
  - Config: `ConfigNotFound`, `ConfigInvalid`.
  - systemd: `ServiceInstallFailed`.
  - `Io(#[from] std::io::Error)`.
  - Real domain failures: `SceneNotFound`, `AudioInputNotFound`, `ProfileNotFound`, `SceneCollectionNotFound`, `AliasAmbiguous`, `CommandParseError`.

  Counted by the verifier: 13 exact `map_err(|e| ObsctlError::X(e.to_string()))` sites (obs/client.rs 3, ipc/codec.rs 2, config/writer.rs 2, service/installer.rs 2, plus 1 each in obs/connection.rs, config/loader.rs, service/systemd_user_service.rs, ipc/unix_client.rs). There are 78 `ObsctlError::X(...to_string())` constructions in all. Each drops `io::ErrorKind` and the source chain.
- **Impact:** Domain is not a pure inner layer. Callers cannot branch on causes (the root of X4-05). Every new IPC or OBS failure edits the domain module.
- **Recommendation:** keep the flat `ObsctlError` and every Display string unchanged. It is the source for `PublicErrorCode` and exit codes. Narrow what each context returns. One PR per phase:
  - **Phase 1 (S):** `git mv src/domain/errors.rs src/error.rs`. Add `pub mod error;` in `lib.rs`. In `domain/mod.rs`, replace `pub mod errors;` with `pub mod errors { pub use crate::error::*; }` as a shim, because tests import `obsctl_rs::domain::errors` (`tests/obs_client_integration.rs`, `tests/ipc_integration.rs`). Keep `domain::result` pointing at the same type. Update the CLAUDE.md sentence that names `src/domain/errors.rs` as the location of the `OBSCTL_ERROR_VARIANT_COUNT` guard.
  - **Phase 2 (M):** create the real `domain::errors::DomainError { SceneNotFound(String), AudioInputNotFound(String), ProfileNotFound(String), SceneCollectionNotFound(String), AliasAmbiguous(String), CommandParse(String), InvalidAlias(String) }`. Make `domain::{aliases,names,parser,volume,scene_profiles}` return it. Put `impl From<DomainError> for ObsctlError` **in `src/error.rs`**, mapping 1:1 with identical text (`InvalidAlias` → `ConfigInvalid`). Callers that use `?` compile unchanged.
  - **Phase 3 (M):** add `obs::error::ObsError` and `ipc::error::IpcError` (`Connect { kind: io::ErrorKind, message: String }`, `Protocol(String)`, `Timeout { seconds }`). Their `From` impls also go in `src/error.rs`, with identical Display. Keep `ipc` free of `obs` imports (existing guard).
  - **Phase 4:** remove the phase-1 shim. Extend `tests/dependency_boundaries.rs` with "src/domain must not import `crate::error`".
- **Technique:** Move Module; Extract Type per bounded context; Introduce `From` adapters.
- **Target paths:** `src/error.rs`, `src/domain/errors.rs`, `src/domain/mod.rs`, `src/lib.rs`, `src/obs/error.rs`, `src/ipc/error.rs`, `tests/dependency_boundaries.rs`, `CLAUDE.md`.
- **Effort:** L. **Risk:** No public contract change if Display and the mapping are preserved. Many call sites are touched in phases 2-3. Do one context per PR.
- **Depends on:** none. Feeds X4-05.
- **Verification:** `cargo test --all-targets --all-features` per phase. Both variant-count guards (in `error.rs` and in `ipc/protocol.rs`) stay green. Add one unit test per `From` impl asserting that `ObsctlError::from(x).to_string()` and `PublicErrorCode::from_obsctl_error(..)` are unchanged.
- **Skills:** rust-systems-contracts, clean-code-guard, code-perfection.
- **Verdict:** ADJUSTED. Corrected the counts (reviewer said 31 sites, obs/client.rs 8, unix_client 7, 4 test files; verified 13 exact sites, 78 total, 2 test files). Moved the `From` impls to `src/error.rs` so the phase-4 guard does not contradict phase 2.

### X4-08: Dependency cycles `ipc → server` and `config → ipc`

- **Severity:** medium. **Category:** boundary-violation.
- **Smell:** Inappropriate Intimacy, cyclic dependency.
- **Locations:** `src/ipc/unix_server.rs:20`; `src/server/client_registry.rs:1-36`; `src/config/loader.rs:5, 56-61`; `src/config/schema.rs:106`; `src/ipc/socket_path.rs:11-133, 307-313`.
- **Evidence:** `use crate::server::client_registry::ClientRegistry;` in `unix_server.rs:20`, while `server/daemon.rs` imports `ipc::unix_server`. `ClientRegistry` is an `Arc<AtomicUsize>` counter with a drop guard: pure IPC session bookkeeping. `config/loader.rs:5` has `use crate::ipc::socket_path::resolve_server_socket_path;`. The current guards forbid only `ipc → obs::*` and `cli/tui → obs::client`.
- **Impact:** The layering is not acyclic. `ipc` cannot be reasoned about or tested without `server`. The guards give false confidence.
- **Recommendation:**
  1. `git mv src/server/client_registry.rs src/ipc/client_registry.rs`. Add `pub mod client_registry;` to `ipc/mod.rs` and remove it from `server/mod.rs`. Optionally keep `pub use crate::ipc::client_registry;` in `server/mod.rs` for one PR. Update the imports in `server/daemon.rs:14`, `server/command_executor.rs:43`, `server/command_lanes.rs:113` (tests), `ipc/unix_server.rs:20`, `tests/server_integration.rs:32`.
  2. Create `src/support/socket_path_policy.rs`. Move into it: `SocketPathValidationError` + Display, `default_socket_path`, `require_absolute`, `ensure_private_socket_parent`, `validate_socket_path`, `parse_server_socket_path`, `parse_optional_server_socket_path`, `resolve_server_socket_path`, `is_valid_runtime_dir`, plus the matching tests. `ipc/socket_path.rs` keeps `ensure_socket_file`, `prepare`, `cleanup`, the stale-socket logic, and `pub use crate::support::socket_path_policy::*;` for one PR. Point `config/loader.rs:5` at `crate::support::socket_path_policy`.
  3. Extend `tests/architecture_boundaries.rs` with two rules and self-tests: `src/ipc` must not import `crate::server`; `src/config` must not import `crate::ipc`.
- **Technique:** Move Module; Move Function.
- **Target paths:** `src/ipc/client_registry.rs`, `src/support/socket_path_policy.rs`, `src/ipc/socket_path.rs`, `src/config/loader.rs`, `tests/architecture_boundaries.rs`.
- **Effort:** M. **Risk:** Pure moves, and the shims keep paths compiling. The `XDG_RUNTIME_DIR` tests move with the functions, so use the shared env helper (X4-18).
- **Depends on:** X4-18 is convenient but not required.
- **Verification:** `cargo test --test architecture_boundaries --test dependency_boundaries`, `cargo test --lib ipc:: config:: support::`, `cargo test --test server_integration`. Grep `rg 'crate::server' src/ipc` and `rg 'crate::ipc' src/config`: both must be empty, including inline paths.
- **Skills:** clean-code-guard.
- **Verdict:** ADJUSTED. The destination changed from `config/socket_location.rs` to `support/socket_path_policy.rs`, because the functions read the filesystem and are not pure. The move now includes the helpers they need (`validate_socket_path`, `is_valid_runtime_dir`, `require_absolute`, `ensure_private_socket_parent`). Exact import sites were added.

### X4-09: Shared daemon state passed around as a data clump

- **Severity:** medium. **Category:** code-smell.
- **Smell:** Data Clumps, Long Parameter List (10-field struct), Shotgun Surgery.
- **Locations:** `src/server/daemon.rs:58-110`; `src/server/command_executor.rs:58-114, 867-873`; `src/server/obs_supervisor.rs:22-61`; `src/server/snapshot_refresh.rs:31-53`; `src/server/command_lanes.rs:119-137`; `tests/server_integration.rs:70-250`.
- **Evidence:**
  - `obs: Arc<Mutex<Option<ObsClient>>>`, `reconnecting: Arc<AtomicBool>` and `config: Arc<Mutex<Config>>` always travel together.
  - `CommandExecutorConfig` has 10 pub fields, `ObsSupervisorConfig` 7.
  - `CommandExecutor::new` is called 8 times in total (verified with grep).
  - The lock-order invariant ("always taken before `config`") lives only in the doc comment on `config_file` (`command_executor.rs:83-96`).
  - `require_obs` (867-873) locks a tokio Mutex only to clone a cheap handle.
- **Impact:** Adding one shared field touches the daemon, the executor, the supervisor and every test construction. The lock order is not enforced by types.
- **Recommendation:**
  1. Create `src/server/shared.rs`:
     - `pub struct ObsLink { client: tokio::sync::Mutex<Option<ObsClient>>, reconnecting: AtomicBool }` with `async fn install(&self, ObsClient)`, `async fn clear(&self)`, `async fn current(&self) -> Option<ObsClient>`, `fn set_reconnecting(&self, bool)`, `fn is_reconnecting(&self) -> bool`. Keep the tokio Mutex in this step. Switching to `std::sync::RwLock` is an optional follow-up commit, and only after confirming no guard is held across `.await` (the clippy `await_holding_lock` lint from X4-13 checks this).
     - `pub struct SharedConfig { file: tokio::sync::Mutex<()>, config: tokio::sync::Mutex<Config>, path: Option<PathBuf> }` with `async fn read<R>(&self, f: impl FnOnce(&Config) -> R) -> R` and a `with_file_lock` API that takes the file lock, then the config lock, so the order is encoded.
  2. In `CommandExecutorConfig`, `ObsSupervisorConfig` and `SnapshotRefresher`, replace the fields with `Arc<ObsLink>` and `Arc<SharedConfig>`. Move `config_file` and `config_path` out of `CommandExecutor` into `SharedConfig`.
  3. Create `src/server/wiring.rs` with `pub struct DaemonServices { state, hub, obs: Arc<ObsLink>, config: Arc<SharedConfig>, registry, reconnect_tx, shutdown_tx, ... }` and a constructor returning `(DaemonServices, ObsSupervisor, CommandExecutor)`. Use it in `daemon.rs`, the `command_lanes.rs` test helper and the `tests/server_integration.rs` helpers.
- **Technique:** Introduce Parameter Object, Extract Class (`ObsLink`, `SharedConfig`), Introduce Factory (`DaemonServices`).
- **Target paths:** `src/server/shared.rs`, `src/server/wiring.rs`, `src/server/daemon.rs`, `src/server/command_executor.rs`, `src/server/obs_supervisor.rs`, `src/server/snapshot_refresh.rs`, `src/server/command_lanes.rs`, `tests/server_integration.rs`.
- **Effort:** M. **Risk:** Medium, because many constructors change. Behavior is preserved if the lock kinds stay the same.
- **Depends on:** X4-08 (ClientRegistry path) is convenient.
- **Verification:** `cargo test --lib server::`, `cargo test --test server_integration`. Afterwards `rg 'Arc<Mutex<Option<ObsClient>>>' src tests` returns nothing.
- **Skills:** rust-systems-contracts, code-perfection, clean-code-guard.
- **Verdict:** ADJUSTED. The tokio-to-std lock change is now an optional follow-up, so the main step is strictly behavior-preserving. The `command_lanes.rs` helper was added to the call sites.

### X4-10: TUI does blocking config I/O in an async fn and bypasses the daemon's file lock

- **Severity:** medium. **Category:** concurrency.
- **Smell:** Fake async; Inappropriate Intimacy (the TUI owns config persistence).
- **Locations:** `src/tui/actions.rs:154-156, 674-691, 1310-1326`; `src/server/command_executor.rs:83-96`.
- **Evidence:** `async fn persist_theme_choice(config_path: Option<&Path>, theme_id: &str) -> String` contains no `.await`. It calls `loader::load_or_default(path)` and `writer::write_atomic(&config, path)`: synchronous std::fs reads and writes plus an fsync, on the TUI's tokio thread. The daemon serialises its own config rewrites through `config_file: Mutex<()>`, but that lock is in-process only.
- **Impact:** The UI stalls during the write. A theme change that races a daemon scene-profile save or dump can lose one of the two edits.
- **Recommendation:**
  1. Behavior-preserving now: make it `fn persist_theme_choice(..) -> String` (sync). At line 155, run it with `tokio::task::spawn_blocking(move || persist_theme_choice(path.as_deref(), &id))` and await the `JoinHandle`. Map a `JoinError` to the existing `tui.actions.theme_applied_save_failed` i18n key. Clone the path and id into owned values first.
  2. Follow-up, optional, a public contract change shipped as one unit: an IPC command `set_ui_theme { theme }`, executed by the daemon under `SharedConfig`'s file lock (X4-09). Per CLAUDE.md it must touch `ipc::protocol::COMMANDS`/`ServerCommand`, the executor match, the README IPC Protocol table and integration tests together. Then drop the TUI's `config::writer` import and add the guard "src/tui must not import `config::writer`".
- **Technique:** Move blocking work off the executor; later Move Function to the daemon.
- **Target paths:** `src/tui/actions.rs` (step 1); `src/ipc/protocol.rs`, `src/server/command_executor.rs`, `README.md`, `tests/architecture_boundaries.rs` (step 2).
- **Effort:** S (step 1), M (step 2). **Risk:** Step 2 is a wire-contract change.
- **Depends on:** step 2 depends on X4-09.
- **Verification:** Step 1: adapt `persist_theme_choice_writes_theme_id_and_preserves_other_config` and `persist_theme_choice_without_path_reports_in_memory_only` (`actions.rs:1310-1326`) to the sync function, then run `cargo test --lib tui::actions`. Step 2: `cargo test --test server_integration --test architecture_boundaries`.
- **Skills:** rust-linux-apps, clean-code-guard.
- **Verdict:** ADJUSTED. Step 1 now names the i18n key for the `JoinError` path. Step 2 is marked optional. Effort is split per step.

### X4-11: Unused dependencies `anyhow` and `tracing-appender`

- **Severity:** medium. **Category:** build-tooling.
- **Smell:** Dead Code (dependency).
- **Locations:** `Cargo.toml:24` (`tracing-appender = "0.2"`), `Cargo.toml:30` (`anyhow = "1"`); `src/runtime/logger.rs:79-92`.
- **Evidence:** `rg 'anyhow|tracing_appender' src tests` returns zero hits (verified). `logger.rs:81` uses `.with_writer(std::sync::Mutex::new(file))`, a blocking write under one global mutex.
- **Impact:** Compile time and supply-chain surface for nothing.
- **Recommendation:**
  1. Delete `anyhow = "1"`.
  2. Delete `tracing-appender = "0.2"` (option a, the default).
  3. Optional separate perf change (option b), only with a measurement: re-add `tracing-appender`, wrap the file in `tracing_appender::non_blocking(file)`, return the `WorkerGuard` from `init_server`, and hold it in `cli::router::run_server` until `daemon::run` returns.
- **Technique:** Remove Dead Code.
- **Target paths:** `Cargo.toml`, `Cargo.lock`.
- **Effort:** S. **Risk:** None for (a).
- **Depends on:** none.
- **Verification:** `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-targets --all-features`.
- **Skills:** rust-systems-contracts, clean-code-guard.
- **Verdict:** ADJUSTED. The evidence now rests on the grep. The reviewer's quoted "cargo unused dependency" warning was not re-verified, because the verifier did not run cargo.

### X4-12: The tokio-tungstenite `native-tls` feature pulls in OpenSSL, though only ws:// is used

- **Severity:** medium. **Category:** build-tooling.
- **Smell:** Speculative Generality.
- **Locations:** `Cargo.toml:13`; `src/obs/connection.rs:38`; `src/obs/client.rs:113-119`.
- **Evidence:** `tokio-tungstenite = { version = "0.24", features = ["native-tls"] }`. The URL is always `format!("ws://{}:{}", config.host, config.port)` (`connection.rs:38`). The only `wss` in `src` is a redaction test string (`support/redaction.rs:291`). Reviewer-measured: `cargo tree` shows openssl → native-tls → tokio-native-tls → tokio-tungstenite.
- **Impact:** Building needs libssl-dev. The release binary needs a matching libssl at runtime. The supply chain is larger.
- **Recommendation:**
  1. Change it to `tokio-tungstenite = "0.24"`. `MaybeTlsStream` (used in the `WsSink`/`WsStream` aliases) exists without TLS features, with only the `Plain` variant.
  2. If wss is wanted later, add `rustls-tls-webpki-roots` behind an explicit feature, together with a real caller.
- **Technique:** Remove feature.
- **Target paths:** `Cargo.toml`, `Cargo.lock`.
- **Effort:** S. **Risk:** None. No TLS code path exists.
- **Depends on:** none.
- **Verification:** `cargo tree -i openssl-sys` finds no match; `cargo test --test obs_client_integration --test server_integration`; `cargo build --release && ldd target/release/obsctl | grep -c ssl` prints 0.
- **Skills:** rust-linux-apps, rust-systems-contracts.
- **Verdict:** ADJUSTED. Line 12 → 13.

### X4-13: No `[lints]` table, `clippy.toml` or `rust-version`

- **Severity:** medium. **Category:** build-tooling.
- **Smell:** Missing quality gate.
- **Locations:** `Cargo.toml:1-5` (package; no `rust-version`, no `[lints]`); no `clippy.toml` or `rust-toolchain` file in the repo root (verified); `src/cli/router.rs:239-243` (let-chain).
- **Evidence:** `run_server` uses `if let Some(ref path) = config_path && !path.exists() && !headless && let Err(error) = ...`. Let-chains need Rust 1.88 (edition 2024). Reviewer-measured with pedantic+nursery: about 1008 lib warnings. The largest clusters: `unreadable_literal` 364 (all in `tui/theme.rs`), `must_use_candidate` about 189, `cast_*` about 110 (TUI widgets), `missing_errors_doc` 81. `too_many_lines`: `tui/actions.rs:234` (204 lines), `:476` (107), `:804` (103), `tui/widgets/header.rs:12` (110), `tui/widgets/scene_profile.rs:261` (119). `unused_async`: `tui/actions.rs:677` (matches X4-10). The verifier did not re-run these counts.
- **Impact:** The only gate (`-D warnings` on default lints) cannot see this smell evidence. Contributors on older toolchains get confusing errors.
- **Recommendation:** staged, matching the existing lint policy (rust-systems-contracts).
  1. Add `rust-version = "1.88"` to `[package]`. Check it with `cargo +1.88 check --all-targets`.
  2. Add a `[lints]` table:
     ```toml
     [lints.rust]
     unsafe_code = "deny"
     unsafe_op_in_unsafe_fn = "deny"
     [lints.clippy]
     undocumented_unsafe_blocks = "deny"
     unwrap_used = "deny"
     expect_used = "warn"
     await_holding_lock = "deny"
     large_futures = "warn"
     redundant_closure_for_method_calls = "warn"
     match_wildcard_for_single_variants = "warn"
     needless_pass_by_value = "warn"
     manual_let_else = "warn"
     uninlined_format_args = "warn"
     unused_async = "warn"
     too_many_lines = "warn"
     cast_possible_wrap = "warn"
     ```
     The `[lints]` table applies to **all targets**, integration tests included. Add `#[allow(unsafe_code)]` with a SAFETY comment on: `support/fs.rs` `current_uid` (line ~349); `support/validation.rs` `test_env::set_or_remove` (line 72-80); `tests/obs_client_integration.rs:561, 573`, or remove those sites first with X4-18. Remove the `ipc/socket_path.rs:341-350` sites through X4-18 before turning on `unsafe_code = "deny"`.
     Add `#[allow(clippy::expect_used, reason = "...")]` on `ipc/protocol.rs:299` and `:793` (const-table invariants).
  3. Add `clippy.toml`: `allow-unwrap-in-tests = true`, `allow-expect-in-tests = true`, `too-many-lines-threshold = 80`, `too-many-arguments-threshold = 5`.
  4. Turn `warn` lints into gate failures one module per commit, fixing each module first. With `-D warnings` every `warn` becomes an error, so either fix all hits in the same commit that adds the lint, or add the lint only when its hit count is zero. Run `cargo clippy --fix` for `redundant_closure_for_method_calls` and `uninlined_format_args`. Enable `cast_*` for `src/tui` only after X4-25.
  5. Do **not** enable `must_use_candidate`, `missing_errors_doc` or `unreadable_literal` crate-wide. They are noise for a binary crate.
  6. If nursery is ever enabled, mark the intentional broadcast-under-write-guard sites in `state_store.rs` with `#[expect(clippy::significant_drop_tightening, reason = "...")]`.
- **Technique:** Introduce a lint policy.
- **Target paths:** `Cargo.toml`, `clippy.toml`.
- **Effort:** M. **Risk:** Adding every lint at once breaks the `-D warnings` gate, so do it in stages.
- **Depends on:** X4-18 (unsafe sites); X4-25 (cast lints).
- **Verification:** After each stage: `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test --all-targets --all-features`.
- **Skills:** rust-systems-contracts, code-perfection.
- **Verdict:** ADJUSTED. Added the integration-test unsafe sites that `[lints]` would hit, and a note that `warn` lints fail under `-D warnings`. Marked the lint counts as reviewer-measured.

### X4-06: Daemon startup re-wraps a typed load error as `ConfigInvalid`, which changes the exit code

- **Severity:** low (reviewer said medium). **Category:** error-handling.
- **Smell:** Error classification loss; Primitive Obsession (`Result<(), String>`).
- **Locations:** `src/server/daemon.rs:33-46, 147-150`; `src/config/loader.rs:14-38`; `src/ipc/socket_path.rs:135-170`.
- **Evidence:**
  ```rust
  Err(e) => return startup_failure(format!("Failed to load config: {e}"), ObsctlError::ConfigInvalid(e.to_string())),
  ```
  `e` is already an `ObsctlError`. `loader` returns `ObsctlError::Io(e)` for a non-NotFound read error (`loader.rs:28-33`), which `exit_code()` maps to 1. The daemon re-wraps it as `ConfigInvalid`, which maps to 2. `startup_failure` (147-150) logs only `message` and uses `classification` **only for `exit_code()`**. So no message is doubled, contrary to the reviewer's claim.
- **Impact:** For the same unreadable-but-present config, `obsctl server` exits 2 while the error's own classification is 1.
- **Recommendation:**
  1. `daemon.rs:35-39`: change to `Err(e) => return startup_failure(format!("Failed to load config: {e}"), e),`.
  2. Leave `socket_path::prepare -> Result<(), String>` as it is. Its doc (`socket_path.rs:135-143`) documents the String as deliberate, and the `IpcConnectionFailed` classification gives the correct exit 3. Converting it to a typed enum is optional and belongs to X4-07 phase 3.
  3. Note the exit code change (unreadable config: 2 → 1) in the changelog. Check the README Exit Codes table and update it in the same change if the table lists this case.
- **Technique:** Remove re-wrapping.
- **Target paths:** `src/server/daemon.rs`.
- **Effort:** S. **Risk:** One user-visible exit code changes, only for an existing config file that cannot be read.
- **Depends on:** none.
- **Verification:** Add a `tests/cli_integration.rs` case: a config file with mode 000 in a private dir, then compare the `obsctl server` exit code with the documented one. Skip it when running as root. Run `cargo test --test cli_integration`.
- **Skills:** rust-systems-contracts, clean-code-guard.
- **Verdict:** ADJUSTED. Severity medium → low. Dropped the "doubling messages" claim. Dropped the mandatory `SocketPrepareError` step because it is a documented design choice and the classification is already correct.

### X4-14: Dead or test-only items in the production API, hidden by `pub` modules

- **Severity:** low. **Category:** dead-code.
- **Smell:** Dead Code; Speculative Generality.
- **Locations:** `src/lib.rs:1-11`; `src/domain/errors.rs:68-69`; `src/obs/protocol.rs:7, 11, 12, 45`; `src/server/options.rs:4-7`; `src/tui/model.rs:390, 492`; `src/support/redaction.rs:11-40`; `src/server/state_store.rs:180`.
- **Evidence (verifier-checked subset):**
  - `DumpConfigFailed` is constructed only in test modules (`errors.rs:230`, `protocol.rs:1945`).
  - `OPCODE_REIDENTIFY`, `OPCODE_REQUEST_BATCH`, `OPCODE_REQUEST_BATCH_RESPONSE` and `IdentifiedData` are referenced only at their definitions.
  - `ServerOptions.headless` is never read in `src/server` (the router uses its local `headless`, `router.rs:239-243`).
  - `TuiModel.server_status` is only initialised (`model.rs:492`) and never read.
  - `redact_json_value` and `is_secret_key` are not used outside `support/redaction.rs`, although CLAUDE.md says they are applied to IPC payloads.
  - `seed_for_tests` is `pub` in production (`state_store.rs:180`).
  - Tests import only `obsctl_rs::{config,domain,ipc,obs,server,tui}`. Never `cli`, `localization`, `runtime`, `service`, `support`.
  - Reviewer-measured total from the scratch `pub(crate)` experiment: 19 items.
- **Impact:** rustc `dead_code` analysis is effectively off for `pub` modules, so dead code piles up unseen. Test hooks ship in the API.
- **Recommendation:**
  1. `lib.rs`: change `pub mod cli; localization; runtime; service; support;` to `pub(crate) mod`. `lib::run` stays `pub`. Fix any `private_interfaces` warnings by narrowing signatures.
  2. Re-grep each item for use in `tests/`, then delete: the three opcodes, `IdentifiedData`, `ServerOptions.headless` (and its construction at `router.rs:253-256`), `TuiModel.server_status` (plus its init at `model.rs:492`), and the remaining items rustc reports after step 1.
  3. `DumpConfigFailed`: decide in X4-17 first, then delete or repurpose it. Deleting it needs these edits together: variant, `exit_code` arm, the guard in `errors.rs`, `PublicErrorCode::from_obsctl_error` arm (`protocol.rs:844`), the guard (`protocol.rs:1267`) and the test cases (`errors.rs:230`, `protocol.rs:1945`). No wire impact: `PublicErrorCode` is unchanged.
  4. `redact_json_value`: keep it only if a payload path will call it. Otherwise gate it `#[cfg(test)]` or delete it, and fix the CLAUDE.md sentence in the same commit.
  5. Test hooks used by integration tests (`seed_for_tests`, `IpcServer::bind`, `clear_snapshot`, `widgets::connection::render`): add `[features] test-support = []` and the dev-dependency `obsctl-rs = { path = ".", features = ["test-support"] }`, then gate them with `#[cfg(any(test, feature = "test-support"))]`.
- **Technique:** Remove Dead Code; Reduce Visibility.
- **Target paths:** `src/lib.rs`, `src/obs/protocol.rs`, `src/server/options.rs`, `src/cli/router.rs`, `src/tui/model.rs`, `src/support/redaction.rs`, `src/server/state_store.rs`, `Cargo.toml`, `CLAUDE.md`.
- **Effort:** M. **Risk:** The self-dev-dependency feature must not leak into `cargo build --release`. Verify both builds.
- **Depends on:** X4-17 (for `DumpConfigFailed`).
- **Verification:** `cargo check --lib` shows no `dead_code` warnings; `cargo test --all-targets --all-features`; `cargo clippy --all-targets --all-features -- -D warnings`; `cargo build --release`.
- **Skills:** clean-code-guard, code-perfection, rust-systems-contracts.
- **Verdict:** CONFIRMED (subset verified by grep; the full list of 19 is reviewer-measured).

### X4-15: The state broadcast deep-clones and re-serialises the whole snapshot per subscriber

- **Severity:** low. **Category:** performance.
- **Smell:** Clone-heavy API.
- **Locations:** `src/server/state_store.rs:263-279`; `src/ipc/session.rs:11-42`; `src/ipc/unix_server.rs:283-299`; `src/server/command_executor.rs:190-228`.
- **Evidence:** `StateStore::broadcast` builds a `serde_json::Value` under the write guard. The `BroadcastHub` channels carry `ServerMessage`. `broadcast::Receiver::recv` clones the value per receiver, and `forward_broadcast` → `writer.send(&msg)` encodes it again per session. `cmd_server_status` and `cmd_obs_status` clone the whole snapshot to read 2-5 fields.
- **Impact:** O(subscribers × snapshot size) work per state change. Small today.
- **Recommendation:**
  1. Encode once in `BroadcastHub::publish`: change the channel payload to `PublishedFrame { topic, frame: Arc<str> }`, built with `codec::encode_framed`.
  2. Add `SessionWriter::send_frame(&Arc<str>)`, which writes the bytes as they are. Move the `MAX_IPC_LINE_BYTES` check to publish time, keeping the rejection text identical.
  3. Add `StateStore::read<R>(&self, f: impl FnOnce(&ObsSnapshot) -> R) -> R` and use it in `cmd_server_status` and `cmd_obs_status`.
  4. Do this only with a measurement (performance-optimization rule). The `ServerMessage` wire bytes must not change.
- **Technique:** Encode once, share via `Arc`.
- **Target paths:** `src/ipc/session.rs`, `src/ipc/unix_server.rs`, `src/server/state_store.rs`, `src/server/command_executor.rs`.
- **Effort:** M. **Risk:** The size-limit rejection moves from per-session to publish time.
- **Depends on:** none.
- **Verification:** The state assertions in `tests/server_integration.rs` and `cargo test --lib ipc::` pass. Add a test that two subscribers receive byte-identical frames.
- **Skills:** rust-systems-contracts.
- **Verdict:** CONFIRMED. Added the "measure first" gate.

### X4-16: The OBS client uses a second channel only to drop timed-out pending entries

- **Severity:** low. **Category:** code-smell.
- **Smell:** Middle Man; Speculative Generality.
- **Locations:** `src/obs/client.rs:83-111, 157-176, 302-338`.
- **Evidence:** `cancel_tx: mpsc::Sender<String>` (line 87). On timeout: `let _ = self.cancel_tx.send(request_id).await;` (110). This is an awaited send on a bounded (64) channel, while the client task may itself be blocked in `dispatch_message(..., &event_tx).await`. The third select arm (325-329) only does `pending.remove(&id)`.
- **Impact:** Extra moving parts, and a possible stall on the timeout path.
- **Recommendation:**
  1. Remove `cancel_tx`/`cancel_rx` and the select arm.
  2. In `run_client_task`, before `pending.insert(id, reply)`, prune with `pending.retain(|_, tx| !tx.is_closed());`. `tokio::sync::oneshot::Sender::is_closed()` turns true once the requester's receiver was dropped by the timeout.
  3. The timeout branch of `request` simply returns `Err(ObsctlError::RequestTimeout)`.
  4. A late reply for a pruned id is already ignored by `dispatch_message`.
- **Technique:** Inline Channel; Replace explicit cancel with an ownership signal.
- **Target paths:** `src/obs/client.rs`.
- **Effort:** S. **Risk:** Low. Pending map memory is bounded by in-flight requests plus timed-out ones until the next insert.
- **Depends on:** none.
- **Verification:** `cargo test --lib obs::client`, `cargo test --test obs_client_integration`, including the timeout tests. Add a test: time out one request, then issue another, and assert the late reply for the first is ignored.
- **Skills:** rust-systems-contracts, clean-code-guard.
- **Verdict:** CONFIRMED.

### X4-17: Internal failures borrow OBS error codes

- **Severity:** low. **Category:** api-contract.
- **Smell:** Misleading names; Primitive Obsession in the error taxonomy.
- **Locations:** `src/server/command_executor.rs:200-208, 221-228, 829-835, 846-859, 958-962`; `src/domain/errors.rs:68-69`; `src/ipc/protocol.rs:843-846`.
- **Evidence:** Serialisation failures map to `ObsRequestFailed("failed to serialize ...")` in three places (`cmd_server_status`, `cmd_get_snapshot`, `serialize_result`). Comments say "a truthful new error variant would be a change to the public IPC contract". Closed reconnect and shutdown channels return `ObsUnavailable`. Meanwhile `DumpConfigFailed` already maps to the existing `PublicErrorCode::ServerError` (exit 1) and is never constructed.
- **Impact:** Clients see `OBS_REQUEST_FAILED`/`OBS_UNAVAILABLE` (exit 4) for daemon-internal faults.
- **Recommendation:** a public contract change. Ship it as one unit per CLAUDE.md.
  1. Rename `DumpConfigFailed(String)` to `Internal(String)` with `#[error("internal error: {0}")]`. It keeps mapping to the existing `ServerError` wire code, so no new code is needed. That undercuts the rationale in the existing comments.
  2. Use it at the 5 sites listed above. Update the comments.
  3. Update both variant guards, the README Exit Codes / IPC Error Codes rows if they list causes, and add `server_integration` assertions where possible.
  4. If the contract change is rejected, just delete `DumpConfigFailed` (X4-14 step 3).
- **Technique:** Rename Variant; Replace a borrowed code with an intent-revealing one.
- **Target paths:** `src/domain/errors.rs` (or `src/error.rs` after X4-07), `src/ipc/protocol.rs`, `src/server/command_executor.rs`, `README.md`.
- **Effort:** S. **Risk:** These rare failures change code (→ `SERVER_ERROR`) and exit code (4 → 1). Document it.
- **Depends on:** none. X4-14 depends on this decision.
- **Verification:** `cargo test --lib domain::errors ipc::protocol`, `cargo test --test server_integration --test cli_integration`.
- **Skills:** clean-code-guard, rust-systems-contracts.
- **Verdict:** ADJUSTED. Added the third site (`serialize_result`, `command_executor.rs:958-962`) and fixed the line ranges. Reversed the dependency direction: X4-14 depends on X4-17, not the other way round.

### X4-18: A duplicated env-mutation helper with undocumented unsafe blocks; a false safety claim in an integration test

- **Severity:** low. **Category:** duplication.
- **Smell:** Duplicate Code.
- **Locations:** `src/ipc/socket_path.rs:330-353`; `src/support/validation.rs:37-80`; `tests/obs_client_integration.rs:557-574`.
- **Evidence:** `with_xdg_runtime_dir_os` takes `test_env_lock`, then hand-rolls save/set/restore with four `unsafe { env::set_var/remove_var }` blocks and no SAFETY comments. `support::validation::test_env::with_env_var_os` does exactly this, and its doc says it exists because the helper "used to be copy-pasted into eight test modules". `tests/obs_client_integration.rs:560` says `// Safety: single-threaded test`, but libtest runs tests on parallel threads.
- **Impact:** The missed dedupe can drift. The integration test's SAFETY claim is false.
- **Recommendation:**
  1. Replace the body of `with_xdg_runtime_dir_os` with `crate::support::validation::test_env::with_env_var_os("XDG_RUNTIME_DIR", value, f)`. Keep the `Path` wrapper.
  2. In `tests/obs_client_integration.rs`, stop mutating the process env if possible. Otherwise wrap the test in a file-local `static ENV_LOCK: Mutex<()>`, and rewrite the SAFETY comment to state the real invariant: no other test in this binary reads `TEST_OBS_PW_RESOLVE`, and the lock serialises writers.
  3. After X4-13 adds `undocumented_unsafe_blocks = "deny"`, every remaining site needs a SAFETY comment.
- **Technique:** Inline Function into the shared helper.
- **Target paths:** `src/ipc/socket_path.rs`, `tests/obs_client_integration.rs`.
- **Effort:** S. **Risk:** None.
- **Depends on:** none.
- **Verification:** `cargo test --lib ipc::socket_path`, `cargo test --test obs_client_integration`. `rg 'unsafe \{ (std::)?env::' src tests` then hits only `support/validation.rs`, and `tests/` if step 2 keeps env mutation.
- **Skills:** code-perfection, rust-systems-contracts.
- **Verdict:** CONFIRMED. Clarified that the socket_path copy does take the shared lock, so its risk is drift, not a race.

### X4-19: `Result<(), ()>` and a `String` error channel across async boundaries

- **Severity:** low. **Category:** code-smell.
- **Smell:** Primitive Obsession.
- **Locations:** `src/ipc/unix_server.rs:390-396`; `src/tui/app.rs:218-219, 237, 438, 449`; `src/tui/actions.rs:39`.
- **Evidence:** `dispatch_and_forward(...) -> Result<(), ()>`. The TUI IPC channel is `mpsc::Sender<std::result::Result<ServerMessage, String>>` in 5 places, and the forwarder sends `Err(e.to_string())` (`app.rs:449`). `std::result::Result` has to be spelled out because `domain::result::Result` shadows it.
- **Impact:** The TUI cannot tell "daemon gone" from "protocol error" without inspecting strings.
- **Recommendation:**
  1. Define `pub(crate) struct ExecutorGone;` in `ipc/unix_server.rs`. Return `Result<(), ExecutorGone>`.
  2. Add `pub(crate) type IpcFeed = std::result::Result<ServerMessage, ObsctlError>;` in `tui/session.rs` and use it at the 5 sites. Convert to text only where the log or status line is built, with the same `e.to_string()` message.
- **Technique:** Replace Primitive with Type; Introduce Type Alias.
- **Target paths:** `src/ipc/unix_server.rs`, `src/tui/app.rs`, `src/tui/actions.rs`, `src/tui/session.rs`, `src/tui/event_applier.rs`.
- **Effort:** S. **Risk:** None. Messages do not change.
- **Depends on:** none.
- **Verification:** `cargo test --lib tui:: ipc::unix_server`, `cargo test --test tui_session`.
- **Skills:** code-perfection, clean-code-guard.
- **Verdict:** ADJUSTED. Dropped the "flag argument" part: `cmd_set_mute(&args, muted: bool)` (`command_executor.rs:149-150, 285`) passes a data value straight through to OBS `SetInputMute.inputMuted`. It does not switch behavior, so it is not a Flag Argument smell.

### X4-20: `ServerLog` sends the unredacted message to tracing and redacts only the IPC copy

- **Severity:** low. **Category:** security (defense in depth).
- **Smell:** Inconsistent boundary handling.
- **Locations:** `src/server/log_relay.rs:36-50`; `src/ipc/protocol.rs:551-559`; `src/runtime/logger.rs` (no redaction layer, verified with grep).
- **Evidence:** `info!("{message}")` and `warn!("{message}")` log the raw text. `publish` then builds `LogEvent::new`, which calls `redact_message`. CLAUDE.md: "Use `support::redaction` ... when building log lines and IPC payloads".
- **Impact:** A future message that carries a secret would reach the 0600 log file in clear, while clients see it redacted.
- **Recommendation:**
  1. In `ServerLog::info` and `warn`, compute `let message = redact_message(message.into());` once and use it for both tracing and `publish`. Redaction is idempotent, so the second pass inside `LogEvent::new` is harmless.
  2. Add a unit test in `log_relay.rs`: subscribe to the hub's `logs` topic, call `info("password=hunter2")`, and assert the published message does not contain `hunter2`.
- **Technique:** Move redaction to a single entry point.
- **Target paths:** `src/server/log_relay.rs`.
- **Effort:** S. **Risk:** None.
- **Depends on:** none.
- **Verification:** `cargo test --lib server::log_relay support::redaction`.
- **Skills:** clean-code-guard.
- **Verdict:** CONFIRMED.

### X4-21: `reconnect_policy` casts `u32 → i32` with possible wrap

- **Severity:** low (nit). **Category:** code-smell.
- **Smell:** Primitive Obsession (unchecked casts).
- **Locations:** `src/runtime/reconnect_policy.rs:62-76`.
- **Evidence:** `self.config.multiplier.powi(self.attempts as i32)` (line 63). `attempts` grows by `saturating_add(1)` forever when `endless` is set. Past `i32::MAX`, the exponent goes negative and the delay collapses. Raw `as f64` and `as u64` casts sit at lines 62-64 and 73-74.
- **Impact:** Theoretical. It needs 2³¹ attempts, which at a 10 s ceiling is centuries. Still, it is the only wrap-capable cast in non-UI code.
- **Recommendation:**
  1. `let exponent = i32::try_from(self.attempts).unwrap_or(i32::MAX);`.
  2. Optionally stop incrementing `attempts` once `backoff_topped_out` is set. Guard this with a unit test proving identical delays for attempts < 64 (use `jitter_ms = 0`).
  3. Use `f64::from(u32)` where the source is `u32`.
- **Technique:** Replace cast with checked conversion.
- **Target paths:** `src/runtime/reconnect_policy.rs`.
- **Effort:** S. **Risk:** None.
- **Depends on:** none.
- **Verification:** `cargo test --lib runtime::reconnect_policy`.
- **Skills:** rust-systems-contracts.
- **Verdict:** CONFIRMED (flagged as nit-level).

### X4-22: The TUI failure exit code is a literal `1`

- **Severity:** low. **Category:** error-handling.
- **Smell:** Magic Number.
- **Locations:** `src/cli/router.rs:353-359`; `src/tui/app.rs:146`.
- **Evidence:** `Err(e) => { eprintln!("{}", t!("cli.tui.error", error = e)); 1 }`. `tui::app::run` returns `Result<i32>`, an `ObsctlError` that has `exit_code()`. The neighbouring code uses `error.exit_code()` (`router.rs:350-351`).
- **Impact:** A `ConfigInvalid` surfaced by the TUI exits 1 instead of 2.
- **Recommendation:** replace `1` with `e.exit_code()`. Check the README Exit Codes table and document any change.
- **Technique:** Replace Magic Number with a classification call.
- **Target paths:** `src/cli/router.rs`.
- **Effort:** S. **Risk:** The exit code changes for non-Io TUI failures.
- **Depends on:** none.
- **Verification:** `cargo test --lib cli::router`, `cargo test --test cli_integration`.
- **Skills:** clean-code-guard.
- **Verdict:** CONFIRMED.

### X4-23: Manifest bloat (tokio `full`, test-only `time` macros, duplicate rand trains, deprecated serde_yaml)

- **Severity:** low. **Category:** build-tooling.
- **Smell:** Speculative Generality (unused features).
- **Locations:** `Cargo.toml:12, 17, 26-27, 43`.
- **Evidence:**
  - `tokio = { features = ["full"] }`. The verifier found no `tokio::fs`, `tokio::process` or stdin usage in `src`.
  - `time` has the `macros` feature, used only by `ipc/protocol.rs:912` inside `#[cfg(test)]`.
  - `rand = "0.8"` is used at `support/fs.rs:369` (`rand::random()`) and `runtime/reconnect_policy.rs:73` (`thread_rng().gen_range`). `Cargo.lock` holds both rand 0.8.6 and 0.9.5.
  - `serde_yaml` 0.9 is deprecated, and rust-i18n also pulls it in.
- **Impact:** Longer builds, a larger dependency tree.
- **Recommendation:**
  1. `tokio = { version = "1", features = ["rt-multi-thread", "macros", "net", "io-util", "signal", "sync", "time"] }`. If `cli::client_commands` uses `new_current_thread`, check whether `rt` is also needed (it is implied by `rt-multi-thread`). The dev-dependency keeps `test-util` plus the same list.
  2. `time`: keep `serde` in `[dependencies]` and move `macros` to `[dev-dependencies] time = { version = "0.3", features = ["macros"] }`.
  3. Upgrade rand to 0.9: `rand::rng().random_range(..)`. `rand::random()` is unchanged. Two call sites.
  4. serde_yaml: track only. A migration risks config compatibility with Crystal obsctl (commit 8250acc), so do not bundle it with anything.
- **Technique:** Trim features; upgrade a dependency.
- **Target paths:** `Cargo.toml`, `Cargo.lock`, `src/runtime/reconnect_policy.rs`, `src/support/fs.rs`.
- **Effort:** S. **Risk:** A missing tokio feature shows up as a compile error, so it is safe to iterate.
- **Depends on:** none.
- **Verification:** `cargo build`, `cargo build --release`, `cargo test --all-targets --all-features`; `cargo tree -d` shrinks.
- **Skills:** rust-systems-contracts, rust-linux-apps.
- **Verdict:** CONFIRMED.

### X4-24: `ObsEvent` lives inside the restricted `obs::client` module

- **Severity:** low. **Category:** boundary-violation.
- **Smell:** Inappropriate Intimacy.
- **Locations:** `src/obs/client.rs:30-73`; `src/server/state_store.rs:15`; `src/server/obs_event_adapter.rs:3`; `src/server/snapshot_refresh.rs:11`; `src/server/obs_supervisor.rs:13`; `src/obs/event_decoder.rs`; `src/obs/connection.rs`.
- **Evidence:** `pub enum ObsEvent` is a value type defined in `obs/client.rs`, the transport module CLAUDE.md marks restricted. `state_store.rs` and `obs_event_adapter.rs` import `obs::client` only to get `ObsEvent`.
- **Impact:** No guard can say "only the transport users import `obs::client`".
- **Recommendation:**
  1. Create `src/obs/events.rs`. Move `ObsEvent` (with its derives) there. Register it in `obs/mod.rs`. Add `pub use crate::obs::events::ObsEvent;` in `obs/client.rs` so old paths, including `tests/obs_client_integration.rs`, still compile.
  2. Update `server/state_store.rs`, `server/obs_event_adapter.rs`, `obs/event_decoder.rs` and `obs/connection.rs` to import `obs::events::ObsEvent`. Change the grouped imports in `snapshot_refresh.rs` and `obs_supervisor.rs` to take `ObsEvent` from `events`.
  3. Extend `tests/architecture_boundaries.rs`: within `src/server`, only `daemon.rs`, `obs_supervisor.rs`, `command_executor.rs`, `stats_poller.rs` and `snapshot_refresh.rs` may import `obs::client`.
- **Technique:** Move Type (Extract Module).
- **Target paths:** `src/obs/events.rs`, `src/obs/mod.rs`, `src/obs/client.rs`, `src/server/state_store.rs`, `src/server/obs_event_adapter.rs`, `src/obs/event_decoder.rs`, `tests/architecture_boundaries.rs`.
- **Effort:** S. **Risk:** None, thanks to the re-export.
- **Depends on:** none.
- **Verification:** `cargo test --test architecture_boundaries --test dependency_boundaries --test obs_client_integration`, `cargo test --lib obs:: server::`.
- **Skills:** clean-code-guard.
- **Verdict:** ADJUSTED. Added `daemon.rs` to the allow-list (it imports `ObsClient`) and added `obs/connection.rs` as an importer.

### X4-25: Unchecked numeric casts in TUI geometry and animation code

- **Severity:** low. **Category:** code-smell.
- **Smell:** Primitive Obsession; Duplicate Code.
- **Locations:** `src/tui/widgets/splash.rs`, `src/tui/widgets/audio.rs`, `src/tui/anim.rs`, `src/tui/widgets/chrome.rs`, `src/tui/widgets/stats.rs`; contrast with `src/tui/widgets/scene_profile.rs:111-130`.
- **Evidence:** Verifier count of `as (u16|usize|f32|f64|u32|i32|u64)`: splash 13, audio 10, anim 8, chrome 5, stats 5. The reviewer's broader regex gave 20/15/13/9/6. `scene_profile.rs:128-130` (`share`) documents a real past overflow bug (`937 * 70` in u16) and uses the checked style. Two styles coexist. Note: `audio.rs:480` `(top + bottom) / 2.0` is a **float** midpoint and cannot meaningfully overflow, so the reviewer's "can overflow" claim was dropped.
- **Impact:** Truncation and sign bugs at extreme sizes are hard to spot. Ratio-to-cells logic is duplicated.
- **Recommendation:**
  1. Add `src/tui/geometry.rs` with `cells_of(ratio: f32, total: u16) -> u16` (clamp 0..=1, round, saturating), `ratio(part: usize, whole: usize) -> f32`, and move `share(total, percent)` from `scene_profile.rs` there. Each helper must reproduce the current formula exactly.
  2. Replace casts one module per commit (audio, chrome, splash, anim, stats). Use the `TestBackend` buffer tests in `tests/tui_widget_rendering.rs` to prove identical output. Cover the connected, disconnected, empty and error states and the ASCII mode, per CLAUDE.md.
  3. Then enable the clippy `cast_*` lints for `src/tui` (X4-13 step 4).
- **Technique:** Extract Function into a geometry module.
- **Target paths:** `src/tui/geometry.rs`, `src/tui/mod.rs`, the widget files above.
- **Effort:** M. **Risk:** Rounding differences. Keep the exact formulas.
- **Depends on:** none. X4-13's cast lints depend on this.
- **Verification:** `cargo test --test tui_widget_rendering`, `cargo test --lib tui::` after each module.
- **Skills:** code-perfection, rust-linux-apps.
- **Verdict:** ADJUSTED. Fixed the cast counts, dropped the float-midpoint overflow claim, and moved `share` into the helper module.

---

## 5. Strengths to preserve

- Shutdown joins its background tasks under one shared deadline and names the task that missed it (`server/daemon.rs:152-236`). No fire-and-forget at that level.
- Connect attempts and backoff sleeps race the shutdown watch (`obs_supervisor.rs:230-266`), so SIGTERM interrupts a stalled connect.
- The refresh worker holds a `Weak` sender, so it does not keep its own channel open (`snapshot_refresh.rs:140-176`). Correct ownership reasoning. X4-01 completes it rather than replacing it.
- `StateStore` bumps a generation counter under the write guard, which fences stale full refreshes. Broadcasting under the lock keeps subscriber order and is documented (`state_store.rs:263-268`).
- The std `Mutex` in `ExecutorLanes` is never held across `.await`, is documented, and recovers from poisoning with a stated rationale (`command_lanes.rs:44-90`).
- `FrameReader` owns partial frames, so the `select!` read branch is cancel-safe.
- Channels are bounded. Per-connection lanes give per-client backpressure (`LANE_DEPTH`).
- There is exactly one production `unsafe` block (`libc::geteuid`, `support/fs.rs:349`) with a SAFETY comment. Env mutation is confined to a locked test helper with a SAFETY comment (`support/validation.rs:37-80`).
- Production code has zero `unwrap()`. The two `expect()`s guard const-table invariants (`ipc/protocol.rs:299, 793`).
- Variant guards (exhaustive match) on `ObsctlError` and `PublicErrorCode` keep the contract tables in sync. Keep them through X4-07.
- `231137c` derived the topic and error-code tables from one source.
- `ConnectionConfig` has a manual `Debug` that redacts the password.
- Edition-2024 idioms are already in use (let-chains, the acknowledged unsafe env API).

---

## 6. Refuted findings appendix

No finding was refuted outright. Partial claims dropped during verification:

| Id | Dropped claim | Reason |
|---|---|---|
| X4-06 | "doubling messages" | `startup_failure` logs only `message`. `classification` is used only for `exit_code()` (`daemon.rs:147-150`). |
| X4-06 | mandatory typed `SocketPrepareError` | `prepare`'s String return is a documented design choice (`socket_path.rs:135-143`), and its classification already yields the correct exit 3. Now optional, under X4-07. |
| X4-08 | socket path policy is "pure, no fs side effects" | It calls `validate_socket_path` and `ensure_private_dir`. The destination changed to `support/`. |
| X4-19 | `cmd_set_mute(.., bool)` is a Flag Argument | The bool is the data value sent to OBS `SetInputMute`, not a behavior switch. |
| X4-25 | `audio.rs:480` manual midpoint "can overflow" | It is an f32/f64 midpoint, not an integer one. |
| X4-07 | "31 sites", "4 test files" | Verified 13 exact-pattern sites (78 total String wraps) and 2 test files. |
