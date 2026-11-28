# Lane X2-security: trust-boundary review (verified)

- Lane: X2-security (adversarial verification + report)
- Scope: all of `src/` with focus on trust boundaries: IPC (socket perms, peer creds, framing caps), config loading and env expansion, paths and symlinks, service install, OBS auth, redaction, logs.
- Date: 2026-11-28
- Baseline: HEAD `89a1e92` (v0.9.1). Prior refactor commits checked: c516762, 5ba49a8, b011b90, 2e30b98.
- Mode: read-only. No cargo was run. Every line range below was re-opened by the verifier.

## 1. Skills applied

| Skill | Applied | Notes |
|---|---|---|
| security-and-hardening | yes | Threat model: Unix socket (same-uid clients), OBS WebSocket (semi-trusted, squattable peer), config, env and locale files, systemd unit generation, logs. STRIDE mapping drives severity. Web-only controls (CORS, CSP, cookies, SQL, SSRF) do not apply. |
| security-best-practices | partly | Its references cover Python, JS/TS and Go only. Only the general rules (secure defaults, no fake success) were applied. |
| code-audit | partly | Semgrep and CodeQL not run (read-only lane). Manual source-to-sink triage done for accept loop, chmod, rename, unlink, systemctl exec, unit text, log sinks, CLI stdout. |
| rust-systems-contracts | yes | Ownership and lifetime contracts (JoinSet retention, RAII guards), tokio and tungstenite API facts, unsafe surface. |
| code-review-and-quality | yes | Five-axis rubric; god-file signal on production lines only (tests subtracted). |
| refactoring-guru, code-perfection, clean-code-guard | yes | Smell and technique naming per finding; flag arguments, dead code, duplicate code. |

## 2. Summary

Counts after verification: high 1, medium 9, low 16. Refuted 0. Adjusted 6 (X2-04, X2-05, X2-08, X2-09, X2-13, X2-18).

1. **High. X2-01.** Any `accept()` error (EMFILE, ENFILE, ENOBUFS, ECONNABORTED) breaks the IPC accept loop. The daemon then exits 0, so `Restart=on-failure` never fires. Local DoS, or a silent outage after a transient error.
2. **Medium, availability. X2-02, X2-03, X2-06.** Finished lane tasks pile up in a `JoinSet` until shutdown. Sessions have no count cap and no write timeout. The snapshot has no size bound while frames are capped at 64 KiB, so big scene-profile configs silently stop all state broadcasts.
3. **Medium, secret disclosure. X2-07, X2-08.** First-time setup echoes the OBS password and stores it in plaintext. `ServerLog` writes the unredacted message to stderr/journald and the log file; only the IPC copy is redacted.
4. **Medium, OBS boundary. X2-10.** Default tungstenite limits (64 MiB message, 16 MiB frame) and a silent auth downgrade when OBS sends no auth block although a password is configured.
5. **Medium, layering. X2-18.** `ipc` imports `server::client_registry`, `config` imports `ipc::socket_path`, `config::schema` and `config::loader` call each other, and `ipc/socket_path.rs` mixes pure path policy with daemon lifecycle. The guards do not catch any of it.
6. **Medium, god files. X2-24, X2-25.** `ipc/unix_server.rs` (540 prod lines, 5 concerns) and `support/fs.rs` (454 prod lines, 7 concerns) are the hotspots that every hardening finding edits.
7. **Medium, defense in depth. X2-04, X2-05.** No `SO_PEERCRED` check. `is_private_dir_metadata` accepts group-writable directories.
8. **Low.** Unit-file `$` escaping, executable owner check, backup collisions and fake success, flag argument in atomic write, secret policy in `support`, control-char injection into CLI text, trim of OBS names, `/tmp` fallbacks, unbounded log file and unused `tracing-appender`, duplicated guard parsers, unused `native-tls`, single-instance race, config writes owned by `CommandExecutor`.

## 3. Prior refactor assessment

Real boundaries produced:
- c516762: `obs/event_decoder.rs` (single validated decode step for OBS frames), `server/log_relay.rs` (single emit point; but it redacts only one of two sinks, X2-08), `domain/names.rs`.
- b011b90: `server/command_args.rs` is a genuine parse-at-the-boundary seam. Its `MAX_HIDDEN_SCENES_PER_PROFILE` comment (command_args.rs:57-66) claims the snapshot always fits a frame, which is false for more than one profile (X2-06).
- 2e30b98: typed `socket_parent_is_private` instead of matching error text. Good. It left the duplicated source scanners in both guard test files (X2-23).

Code moved but not separated:
- `support/fs.rs` and `support/validation.rs` were trimmed but stay grab-bags. `validation.rs` still holds config field names and password resolution (X2-17).
- `ipc/unix_server.rs` lost lines across c516762, 5ba49a8, b011b90 but still couples bind, accept, session loop, writer and handlers (X2-24).
- Socket prepare/cleanup moved from `daemon.rs` into `ipc/socket_path.rs`. That put daemon-only lifecycle into the public transport module (X2-18).

Never addressed: `ipc -> server::client_registry`, `config -> ipc::socket_path`, the `schema <-> loader` cycle, `obs::connection -> config::schema`. Guards check only `ipc -> obs` and `domain -> ipc/obs`. Extend guards (X2-23) before more splits.

No security regressions found in framing, symlink handling or atomic writes.

## 4. Proposed module split for this scope

Coordinate: the protocol god file `ipc/protocol.rs` belongs to the IPC lane. This lane only asks for a `limits` submodule inside whatever split that lane chooses. `cli/router.rs` beyond `setup.rs` belongs to the CLI lane. `server/command_executor.rs` beyond `config_file.rs` belongs to the server lane.

### Before

```
src/
  ipc/
    unix_server.rs        bind + accept + session loop + writer + handlers (1066, ~540 prod)
    socket_path.rs        path policy + daemon socket lifecycle (853)
    protocol.rs           (owned by IPC lane)
  server/
    client_registry.rs    connected-client counter (imported by ipc)
    command_executor.rs   OBS commands + config file read/modify/write + reload
    command_lanes.rs
    log_relay.rs
    daemon.rs             + /tmp config fallback
  support/
    fs.rs                 7 concerns (807, ~454 prod)
    validation.rs         generic tokens + config password policy + test env
    redaction.rs
  config/
    loader.rs             imports ipc::socket_path; owns resolve_configured_socket_path
    schema.rs             calls super::loader
    dump.rs, writer.rs
  obs/
    connection.rs         imports config::schema; connect_async default limits
  service/
    systemd_user_service.rs   unit text + quoting + systemctl runner
    installer.rs
  cli/router.rs           includes first_time_setup/prompt_line/prompt_port
  runtime/logger.rs       includes open_safe_log_file
tests/
  architecture_boundaries.rs   duplicated scanner
  dependency_boundaries.rs     duplicated scanner
```

### After

```
src/
  ipc/
    mod.rs                re-exports; unix_server and socket_path kept as shims for one change
    client_registry.rs    MOVED from server/ (X2-18)
    server/               SPLIT from unix_server.rs (X2-24)
      mod.rs
      listener.rs         IpcServer, bind, bind_with_registry, check_socket_path, run (accept loop)
      session.rs          run_session, forward_broadcast, log_frame_error, SessionControl
      writer.rs           SessionWriter, send, send_error, reject, send_oversized_fallback, err_response
      handlers.rs         handle_line, handle_command, dispatch_and_forward, handle_subscribe,
                          send_initial_state, sanitize_response_id, STATE_INIT_REQUEST_ID
    unix_server.rs        shim: pub use server::*; then deleted
    socket_path.rs        shim: pub use crate::support::socket_path::*; then deleted
  support/
    socket_path.rs        MOVED pure path policy (X2-18)
    fs/                   SPLIT from fs.rs (X2-25)
      mod.rs              facade re-exporting today's pub API
      path.rs             symlink/traversal/regular-file/socket predicates
      private_dir.rs      is_private_dir_metadata, ensure_private_dir/parent, current_uid, DirTrust (X2-05)
      temp_file.rs        TempFile, create_secure_temp_file_in
      atomic.rs           write_atomic_* (X2-16), read_file_no_follow, open_append_private_no_follow (X2-22)
      remove.rs           remove_with_type_guard
      executable.rs       InsecureExecutable, check_executable_permissions (X2-14)
      permissions.rs      secure_permissions, set_permissions_for_test
    validation.rs         generic token / env-name / path-token validation only
    redaction.rs          + strip_control_chars (X2-19)
  config/
    secrets.rs            MOVED password policy from support/validation.rs (X2-17)
    socket.rs             resolve_configured_socket_path (breaks schema<->loader cycle, X2-18)
    loader.rs, schema.rs, dump.rs, writer.rs
  domain/scene_profiles.rs  + MAX_SCENE_PROFILES, MAX_HIDDEN_SCENES_PER_PROFILE (X2-06)
  server/
    socket_lifecycle.rs   MOVED prepare/cleanup/stale-socket logic + InstanceLock (X2-18, X2-12)
    config_file.rs        EXTRACTED ConfigFile (X2-26)
    command_lanes.rs, log_relay.rs, daemon.rs
  obs/connection.rs       takes ObsConnectionParams only; bounded WebSocketConfig (X2-10)
  service/
    unit_file.rs          unit_file_content, quote_exec_path (X2-13)
    systemctl.rs          CommandRunner, SystemctlRunner, resolve_systemctl_program, validate_systemctl_binary
    installer.rs
    systemd_user_service.rs   shim, then deleted
  cli/setup.rs            first_time_setup, prompt_line, prompt_port, read_secret_line (X2-07)
  runtime/logger.rs       RedactingWriter (X2-08); file open delegated to support::fs
tests/
  support/source_scan.rs  shared scanner for both guard files (X2-23)
```

Dependency check of the proposal: `support` imports nothing from `config`, `ipc`, `server`. `support::socket_path` uses only `support::fs` and `support::validation` (verify: today `ipc/socket_path.rs` imports nothing from `server`). `config` imports `support` and `domain` only. `ipc` imports `support`, `domain` and its own modules only. `server` imports everything below it. `domain/scene_profiles.rs` stays domain-only (its module doc forbids outside imports; plain `usize` consts comply).

### Move table

| Item | From | To | Finding |
|---|---|---|---|
| `ClientRegistry` | src/server/client_registry.rs | src/ipc/client_registry.rs (+ `pub use` in server/mod.rs for tests/server_integration.rs) | X2-18 |
| `default_socket_path`, `require_absolute`, `validate_socket_path`, `parse_server_socket_path`, `parse_optional_server_socket_path`, `resolve_server_socket_path`, `is_valid_runtime_dir`, `SocketPathValidationError`, `ensure_private_socket_parent` | src/ipc/socket_path.rs (path-policy half) | src/support/socket_path.rs | X2-18 |
| `prepare`, `cleanup`, `try_remove_stale_socket`, `remove_socket_file_if_stale`, `SocketFileValidation`, `validate_socket_file_for_cleanup`, `socket_parent_is_private` | src/ipc/socket_path.rs (lifecycle half, ~135-305) | src/server/socket_lifecycle.rs | X2-18 |
| `resolve_configured_socket_path` | src/config/loader.rs:56 | src/config/socket.rs | X2-18 |
| `PasswordConfigError`, `resolve_connection_password`, `read_password_env_value` | src/support/validation.rs | src/config/secrets.rs | X2-17 |
| `MAX_HIDDEN_SCENES_PER_PROFILE` | src/server/command_args.rs:66 | src/domain/scene_profiles.rs | X2-06 |
| `open_safe_log_file` | src/runtime/logger.rs:121 | src/support/fs/atomic.rs as `open_append_private_no_follow` | X2-22 |
| `first_time_setup`, `prompt_port`, `prompt_line` | src/cli/router.rs:262-337 | src/cli/setup.rs | X2-07 |
| `unit_file_content`, `quote_exec_path` | src/service/systemd_user_service.rs:22-52 | src/service/unit_file.rs | X2-13 |
| unix_server items | src/ipc/unix_server.rs | src/ipc/server/{listener,session,writer,handlers}.rs | X2-24 |
| fs items | src/support/fs.rs | src/support/fs/*.rs | X2-25 |
| scanner helpers | tests/architecture_boundaries.rs, tests/dependency_boundaries.rs | tests/support/source_scan.rs | X2-23 |
| config read/modify/write flows | src/server/command_executor.rs:369-539, 768-827 | src/server/config_file.rs | X2-26 |

### Migration order

1. Structure and guards (pure moves): X2-23 (shared scanner + new guards marked `#[ignore]` until the move lands, or added at the step that makes them pass), X2-25, X2-24, X2-18 (steps 1, 3, 2a, 2b, 4), X2-17.
2. Availability hardening: X2-01, X2-02, X2-03.
3. Secrets and redaction: X2-08, X2-07, X2-09, X2-19.
4. Boundary limits and trust: X2-10, X2-06, X2-04, X2-05, X2-12.
5. Remaining low items: X2-13, X2-14, X2-16, X2-15, X2-20, X2-21, X2-22, X2-11, X2-26.

After each step: `cargo fmt --check && cargo clippy --all-targets --all-features -- -D warnings && cargo test --all-targets --all-features`.

## 5. Findings

### X2-01 Accept error ends the accept loop and the daemon exits 0

- Severity: high. Category: error-handling.
- Smell: Swallowed-then-terminate error handling; Switch Statements collapsed to one arm.
- Locations: src/ipc/unix_server.rs:89-113; src/server/daemon.rs:120-136; src/service/systemd_user_service.rs:33.
- Evidence:
  ```rust
  Err(e) => {
      error!("IPC accept error: {e}");
      break;
  }
  ```
  `daemon::run` then logs "IPC accept loop stopped", calls `shut_down` and returns `0` (daemon.rs:121-135, comment at 129-132 says 0 on purpose). The unit uses `Restart=on-failure` (systemd_user_service.rs:33). No session cap exists (X2-03), so a same-uid client opening connections until RLIMIT_NOFILE triggers EMFILE and kills the daemon permanently.
- Impact: local DoS or silent outage. Supervisor never restarts.
- Recommendation:
  1. In the accept-loop module (after X2-24: src/ipc/server/listener.rs; before it: src/ipc/unix_server.rs) add `enum AcceptAction { Retry(Duration), Fatal }` and pure `fn accept_error_action(err: &std::io::Error) -> AcceptAction`. Map raw OS errors EMFILE, ENFILE, ENOBUFS, ENOMEM to `Retry` with backoff starting 50 ms, doubling, capped 1 s. Map ECONNABORTED, EINTR, `WouldBlock` to `Retry(Duration::ZERO)`. Everything else `Fatal`.
  2. On `Retry`: log warn (at most once per backoff step), then `tokio::select!` `tokio::time::sleep(d)` against `shutdown.changed()`; continue. Reset backoff after a successful accept.
  3. Change `IpcServer::run` to return `enum AcceptLoopExit { Shutdown, Failed }`.
  4. In `daemon::run`, keep `0` for `Shutdown`. For `Failed`, still run `shut_down`, then return `ObsctlError::IpcConnectionFailed(..).exit_code()` (variant exists, errors.rs:18) so systemd restarts it.
  5. Unit test per error kind for `accept_error_action`.
- Technique: Extract Function; Introduce enum for typed outcome.
- Target paths: src/ipc/unix_server.rs (or src/ipc/server/listener.rs), src/server/daemon.rs.
- Effort: S. Risk: low; backoff must race shutdown.
- depends_on: X2-24 (soft; can land first in unix_server.rs).
- Verification: `cargo test --lib ipc::unix_server`; `cargo test --test server_integration`; clippy. Manual: `ulimit -n 64; obsctl server`, open 80 connections, close them, `obsctl ping` still answers.
- Flagged by: security-and-hardening, code-review-and-quality, rust-systems-contracts.
- Verdict: CONFIRMED.

### X2-18 Inverted dependencies and mixed socket module

- Severity: medium. Category: boundary-violation.
- Smell: Inappropriate Intimacy; Divergent Change (socket_path); cyclic dependency.
- Locations: src/ipc/unix_server.rs:20; src/server/client_registry.rs:1-15; src/config/loader.rs:5, 37, 46, 56; src/config/schema.rs:106; src/ipc/socket_path.rs:34-133 (policy), ~135-305 (lifecycle).
- Evidence: `use crate::server::client_registry::ClientRegistry;` in unix_server.rs:20. `use crate::ipc::socket_path::resolve_server_socket_path;` in loader.rs:5. schema.rs:106 calls `super::loader::resolve_configured_socket_path` while loader.rs:37/46 call `schema::validate`. `ClientRegistry` is a plain `Arc<AtomicUsize>` counter with no server deps, so it moves cleanly. Users of `client_registry`: server/mod.rs, command_executor.rs, daemon.rs, command_lanes.rs (tests), ipc/unix_server.rs, tests/server_integration.rs.
- Impact: server internals ripple into the public ipc module; fragile validation order; no home for socket lifecycle rules (X2-12).
- Recommendation:
  1. Move `src/server/client_registry.rs` to `src/ipc/client_registry.rs`. Add `pub mod client_registry;` in src/ipc/mod.rs. Keep `pub use crate::ipc::client_registry;` in src/server/mod.rs so tests/server_integration.rs and server modules compile unchanged; update in-crate imports to the new path.
  2. Create `src/config/socket.rs` with `resolve_configured_socket_path` (moved from loader.rs:56 with its tests at loader.rs:~160-181, which pin the `server.socket_path` error prefix text). loader.rs and schema.rs import it from `super::socket`.
  3. Create `src/support/socket_path.rs` with the pure policy items listed in the move table. Make `src/ipc/socket_path.rs` re-export them.
  4. Create `src/server/socket_lifecycle.rs` with the lifecycle items. Update `server::daemon` and `IpcServer::bind_with_registry` callers. Then delete `src/ipc/socket_path.rs` shim after updating `ipc::unix_client`, `config::loader`, CLI and TUI imports.
  5. Extend tests/dependency_boundaries.rs: `src/ipc` must not import `crate::server|crate::tui|crate::cli`; `src/config` must not import `crate::ipc|crate::server`; `src/support` must not import `crate::` modules other than `support` and `domain::errors`/`domain::result` (check actual imports first: `grep -n "use crate" src/support/*.rs`).
  6. Order: 1, 2, 3, 4, 5. Each compiles alone.
- Technique: Move Module, Extract Module, Move Function.
- Target paths: src/ipc/client_registry.rs, src/ipc/socket_path.rs, src/support/socket_path.rs, src/server/socket_lifecycle.rs, src/config/socket.rs, src/config/loader.rs, src/config/schema.rs, tests/dependency_boundaries.rs.
- Effort: M. Risk: low (pure moves).
- Verification: after each step `cargo test --all-targets --all-features`; `cargo test --test dependency_boundaries --test architecture_boundaries`.
- Flagged by: code-review-and-quality, refactoring-guru, rust-systems-contracts.
- Verdict: ADJUSTED. Added the server/mod.rs re-export (tests/server_integration.rs imports `server::client_registry`), moved the cycle break before the socket split, and qualified the `support` guard rule (support currently imports `domain::errors`; verify before forbidding).

### X2-24 ipc/unix_server.rs holds five responsibilities

- Severity: medium. Category: god-file.
- Smell: Large Class; Divergent Change.
- Locations: src/ipc/unix_server.rs:1-540 (prod), ~541-1066 (tests).
- Evidence: bind and path checks (42-81), accept loop (89-113), session loop and write task (116-194), `SessionWriter` with oversize fallback (196-275), handlers `handle_line`, `handle_command`, `dispatch_and_forward`, `handle_subscribe`, `send_initial_state`, `err_response`, `sanitize_response_id` (~315-539). X2-01, X2-03, X2-04 all land here.
- Recommendation:
  1. Create `src/ipc/server/mod.rs` declaring `listener`, `session`, `writer`, `handlers`; re-export `IpcServer`.
  2. `listener.rs`: `IpcServer`, `bind`, `bind_with_registry`, `check_socket_path`, `run`.
  3. `session.rs`: `run_session`, `forward_broadcast`, `log_frame_error`, `SessionControl`.
  4. `writer.rs`: `SessionWriter` and its methods, `err_response`.
  5. `handlers.rs`: the handlers listed above plus `STATE_INIT_REQUEST_ID`.
  6. Use `pub(super)` for cross-file items. Move each test with its item (bind tests to listener, oversize tests to writer, sanitize tests to handlers, framing/flood tests to session).
  7. Leave `src/ipc/unix_server.rs` as `pub use crate::ipc::server::*;` for one change, then update imports and delete.
- Technique: Extract Module x4, Move Function.
- Target paths: src/ipc/server/{mod,listener,session,writer,handlers}.rs, src/ipc/unix_server.rs, src/ipc/mod.rs.
- Effort: M. Risk: low.
- Verification: `cargo test --lib ipc::`; `cargo test --test ipc_integration --test server_integration --test dependency_boundaries`; clippy.
- Flagged by: code-review-and-quality, refactoring-guru.
- Verdict: CONFIRMED.

### X2-25 support/fs.rs mixes seven concerns

- Severity: medium. Category: god-file.
- Smell: Large Class (grab-bag module); Divergent Change.
- Locations: src/support/fs.rs:1-454 (prod), ~455-807 (tests).
- Evidence: path predicates (~24-141), directory trust `is_private_dir_metadata` / `ensure_private_dir` / `ensure_private_parent` (44-102), `read_file_no_follow` (~143-163), `remove_with_type_guard` (~165-222), `TempFile` and `create_secure_temp_file_in` (~224-270, ~358-404), `InsecureExecutable` / `check_executable_permissions` (272-312), `secure_permissions` (314-320), `current_uid` (~331-356), `write_atomic_with_temp_file` (406-453). X2-05, X2-14, X2-16, X2-22 each edit a different concern.
- Recommendation:
  1. Convert to directory module `src/support/fs/` with `mod.rs` re-exporting every current `pub` item (call sites unchanged).
  2. Files: `path.rs`, `private_dir.rs` (+ `current_uid`), `temp_file.rs`, `atomic.rs` (write + `read_file_no_follow`), `remove.rs`, `executable.rs`, `permissions.rs` (`secure_permissions`, `set_permissions_for_test`). Private helpers (`symlink_rejected`, `no_parent`, `not_regular_file`, `ensure_atomic_target_safe`) go to the file that uses them most, `pub(super)` where shared.
  3. Move tests with items.
  4. Separate follow-up (behavior change): cap `read_file_no_follow` at 1 MiB via `file.take(cap + 1)` and error when exceeded.
- Technique: Extract Module x7 with re-export facade.
- Target paths: src/support/fs.rs -> src/support/fs/*.rs.
- Effort: M. Risk: low.
- Verification: `cargo test --lib support::fs`; full test; clippy.
- Flagged by: refactoring-guru, code-review-and-quality, rust-systems-contracts.
- Verdict: CONFIRMED.

### X2-02 Finished lane tasks retained in JoinSet until shutdown

- Severity: medium. Category: performance / resource leak.
- Smell: Resource leak (JoinSet used as an append-only log).
- Locations: src/server/command_lanes.rs:49 (field), 71-78 (`drain`), 92-100 (`open_lane`).
- Evidence: `open_lane` does `self.lock_tasks().spawn(async move { executor.serve(rx).await });`. Only `drain()` joins, and it runs once at shutdown. A tokio `JoinSet` keeps a finished task's entry and output until joined. One entry per CLI invocation accumulates for the life of the systemd service.
- Recommendation:
  1. Add `fn reap_finished(tasks: &mut JoinSet<()>)` that loops `while let Some(done) = tasks.try_join_next() { if let Err(error) = done { warn!("A command lane ended abnormally: {error}"); } }`.
  2. In `open_lane`, take the guard once, call `reap_finished(&mut guard)`, then spawn.
  3. Keep `drain` as is (or reuse the warn text through a shared helper).
  4. Test: add `#[cfg(test)] fn live_lanes(&self) -> usize`; open N lanes, drop senders, yield until tasks finish, open one more, assert `live_lanes() == 1`.
- Technique: Extract Function.
- Target paths: src/server/command_lanes.rs.
- Effort: S. Risk: very low (`try_join_next` does not block; guard not held across await).
- Verification: `cargo test --lib server::command_lanes`; `cargo test --test server_integration`. Confirm `try_join_next` exists in the locked tokio version (`grep -n "fn try_join_next" ~/.cargo/registry/src/*/tokio-1.*/src/task/join_set.rs`).
- Flagged by: rust-systems-contracts, code-review-and-quality.
- Verdict: CONFIRMED.

### X2-03 No session cap, no write timeout, no idle timeout

- Severity: medium. Category: security (availability).
- Smell: Missing boundary limits.
- Locations: src/ipc/unix_server.rs:94-98 (spawn per accept), 116-135 (session setup, mpsc(64), write task with no timeout), ~285-295 (`forward_broadcast` awaits `writer.send`), ~395-420 (`dispatch_and_forward` spawns reply task).
- Evidence: `tokio::spawn(run_session(stream, hub, tx, registry));` with no limit. Write task `writer.write_all(msg.as_bytes()).await` with no timeout. Queue of 64 frames up to 64 KiB each (about 4 MiB per stuck reader).
- Impact: same-uid client can exhaust fds (which triggers X2-01) and pin memory.
- Recommendation:
  1. Add `MAX_IPC_SESSIONS: usize = 64` and `IPC_WRITE_TIMEOUT: Duration = 5s` next to `MAX_IPC_LINE_BYTES` (src/ipc/protocol.rs:11, or the `limits` submodule if the IPC lane splits protocol.rs).
  2. `IpcServer` holds `Arc<Semaphore>`. In the accept loop, `try_acquire_owned()`. On failure: log warn and drop the stream (no new wire message; avoids a contract change). Pass the permit into `run_session` so it drops on exit.
  3. Wrap `write_all` in `tokio::time::timeout(IPC_WRITE_TIMEOUT, ..)`; on timeout break, which ends the session.
  4. Optional later: idle timeout.
  5. README IPC Protocol section: document the session cap and write timeout in the same change.
- Technique: Introduce Parameter Object (`SessionLimits`), Extract Function.
- Target paths: src/ipc/unix_server.rs (or ipc/server/listener.rs, session.rs), src/ipc/protocol.rs, README.md.
- Effort: M. Risk: medium; cap too low refuses TUI + scripts. 64 is generous.
- depends_on: X2-24 (soft).
- Verification: unit tests with `tokio::time::pause` for timeout; MAX+1 sessions test; `cargo test --test ipc_integration --test server_integration`.
- Flagged by: security-and-hardening, code-audit.
- Verdict: CONFIRMED. Recommendation step 2 simplified to drop-on-busy so no new error frame is invented.

### X2-06 Snapshot unbounded while frames are capped at 64 KiB

- Severity: medium. Category: api-contract.
- Smell: Comment as false invariant; Shotgun Surgery (limit split between ipc and server).
- Locations: src/ipc/protocol.rs:11; src/ipc/unix_server.rs:245-274; src/server/command_args.rs:57-66, 81-83; src/obs/state.rs:32; src/config/schema.rs:226-237, 254-270.
- Evidence: `send_oversized_fallback` drops an oversized Event with only `warn!` (unix_server.rs:247). `MAX_HIDDEN_SCENES_PER_PROFILE = 128` is `pub(super)` in command_args.rs and applies only to the IPC save path. Config-loaded `hidden` lists are validated per name only (schema.rs:230-233), profile count is not capped. 3 x 128 x 256 B is about 98 KB > 65,536.
- Impact: TUI receives no state at all; `get_snapshot` errors; silent apart from a server warn.
- Recommendation:
  1. In src/domain/scene_profiles.rs add `pub const MAX_HIDDEN_SCENES_PER_PROFILE: usize = 128;` and `pub const MAX_SCENE_PROFILES: usize = 16;` (plain consts keep the module domain-only as its doc requires). command_args.rs imports instead of defining.
  2. Enforce both in `config::schema::validate_scene_profiles` and in the save-scene-profile command path (error `CommandParseError` when adding a profile past the cap). Consider warning instead of error in the first release for configs above the cap.
  3. In `send_oversized_fallback`, for `Topic::State` events, also publish a `LogEvent` at Warn on the logs topic ("state snapshot exceeds frame limit") through `BroadcastHub`, with an i18n key if user-facing.
  4. Unit test: build worst-case snapshot from the caps (also bounding scenes/inputs realistically) and assert `encode_framed` succeeds. If it does not fit with 16 profiles, lower the cap until it does.
  5. README config section + integration test in the same change.
- Technique: Move Field to domain, Introduce Assertion (size test).
- Target paths: src/domain/scene_profiles.rs, src/server/command_args.rs, src/config/schema.rs, src/ipc/unix_server.rs, README.md, locales/en.yml.
- Effort: M. Risk: medium (validation tightening).
- Verification: `cargo test --lib server::command_args`; `cargo test --lib config::schema`; `cargo test --test server_integration`.
- Flagged by: security-and-hardening, code-review-and-quality.
- Verdict: CONFIRMED.

### X2-07 First-time setup echoes and stores the OBS password in plaintext

- Severity: medium. Category: security (disclosure).
- Smell: Long Method in dispatch file; insecure default.
- Locations: src/cli/router.rs:262-297 (`first_time_setup`), 299-337 (`prompt_port`, `prompt_line`, `read_line` at 330); src/config/schema.rs:~118-125.
- Evidence: router.rs:287 `config.connection.password_env = String::new();`, 289 `config.connection.password = Some(password);`. Input via `stdin.lock().read_line(buf)` with echo on. Schema then warns "connection.password contains a plaintext password; use password_env instead" (schema.rs:123).
- Impact: password visible on streamed/recorded terminals and scrollback; setup writes a config its own validator flags.
- Recommendation:
  1. Pure move: `first_time_setup`, `prompt_port`, `prompt_line` to new `src/cli/setup.rs`; router calls `setup::first_time_setup`.
  2. Add `fn read_secret_line(..) -> io::Result<String>`: when `libc::isatty(0) == 1`, `tcgetattr`, clear `ECHO`, `tcsetattr`, read, restore via a Drop guard, print newline. Non-tty falls back to `read_line` (keeps piped-stdin tests working).
  3. Default to env-based storage: keep `password_env` (default env var name from `Config::default()`), do not write `password`, print a hint via new i18n key `cli.setup.password_env_hint` in locales/en.yml and contrib/locales/uk.yml. Offer plaintext only on explicit choice.
  4. Move host validation before the password prompt.
- Technique: Extract Module, Extract Function.
- Target paths: src/cli/router.rs, src/cli/setup.rs, locales/en.yml, contrib/locales/uk.yml.
- Effort: M. Risk: low; keep prompt i18n keys stable.
- Verification: `cargo test --test cli_integration`; unit test of config construction; clippy.
- Flagged by: security-and-hardening, rust-systems-contracts.
- Verdict: CONFIRMED.

### X2-08 ServerLog redacts only the IPC copy

- Severity: medium. Category: security (disclosure).
- Smell: Duplicate Code across sinks; Divergent Change.
- Locations: src/server/log_relay.rs:37-50 (`info`, `warn`), 67-70 (`publish`); src/runtime/logger.rs:61-110; src/ipc/protocol.rs:551-559.
- Evidence:
  ```rust
  pub fn info(&self, message: impl Into<String>) {
      let message = message.into();
      info!("{message}");
      self.publish(LogLevel::Info, message);
  }
  ```
  Only `LogEvent::new` redacts (protocol.rs:555). No redacting layer in `init_server`. CLAUDE.md requires redaction when building log lines.
- Impact: secrets inside error strings land in journald and `~/.local/share/obsctl/obsctl.log`.
- Recommendation:
  1. In `ServerLog::info` and `ServerLog::warn`: `let message = redact_message(&message.into());` (check the signature of `redact_message` in src/support/redaction.rs; it returns `String`) before both sinks. Idempotent, so `LogEvent::new` stays.
  2. In src/runtime/logger.rs add `RedactingWriter<W>` implementing `tracing_subscriber::fmt::MakeWriter`, buffering per event and writing `redact_message(line)`. Wrap stderr and file writers in `init_server` and `init_cli`.
  3. Test: capture writer, `warn!("password=hunter2")`, assert output contains the redaction marker and not `hunter2`.
- Technique: Move redaction to the single choke point; Decorator on writer.
- Target paths: src/server/log_relay.rs, src/runtime/logger.rs.
- Effort: S. Risk: low.
- Verification: `cargo test --lib runtime::logger`; `cargo test --lib server::log_relay`; `cargo test --test server_integration`.
- Flagged by: security-and-hardening, code-review-and-quality.
- Verdict: ADJUSTED. Reviewer cited log_relay.rs:262-307; the file has 72 lines, methods are at 37-50.

### X2-10 OBS WebSocket default size limits and silent auth downgrade

- Severity: medium. Category: security.
- Smell: Missing boundary limits; silent security downgrade.
- Locations: src/obs/connection.rs:38, 53; src/obs/client.rs:~208-230 (`build_identify`).
- Evidence: `tokio_tungstenite::connect_async(&params.url)` (connection.rs:53) uses default `WebSocketConfig` (tungstenite 0.24: 64 MiB message, 16 MiB frame). `build_identify` sends `authentication: None` when Hello carries no auth block, regardless of configured password (client.rs:208-213 doc and code). URL always `ws://` (connection.rs:38).
- Impact: squatting process on 127.0.0.1:4455 can spoof state, force large allocations, and obtain challenge material for offline password guessing if it sends an auth block.
- Recommendation:
  1. Use `tokio_tungstenite::connect_async_with_config(&params.url, Some(config), false)` with `max_message_size: Some(4 << 20)`, `max_frame_size: Some(1 << 20)`, rest default. Check exact field names in the 0.24 `WebSocketConfig` (fields may be non-exhaustive; build from `WebSocketConfig::default()` and assign).
  2. When a password is configured and Hello has no auth block, return a flag in `ObsSession` and have `server::obs_supervisor` log a warn through `ServerLog` (i18n key).
  3. Optional, contract change, needs user approval: `connection.require_auth`.
  4. README: state that transport is plaintext `ws://`.
- Technique: Introduce constant parameter object, Extract Function.
- Target paths: src/obs/connection.rs, src/obs/client.rs, src/server/obs_supervisor.rs, locales/en.yml, README.md.
- Effort: S. Risk: low.
- Verification: `cargo test --test obs_client_integration`; `cargo test --lib obs::client`; `cargo test --test server_integration`.
- Flagged by: security-and-hardening, code-audit.
- Verdict: CONFIRMED.

### X2-04 No SO_PEERCRED check

- Severity: low (reviewer: medium). Category: security (defense in depth).
- Smell: Single point of security control.
- Locations: src/ipc/unix_server.rs:60-80 (`bind_with_registry`: bind at 72, chmod at 74), 94 (`Ok((stream, _))`); src/support/fs.rs:314-320; src/service/systemd_user_service.rs:22-38.
- Evidence: `grep -rn peer_cred src` returns nothing. Socket created with `0777 & ~umask`, then chmod 0600. The parent is verified by `ensure_private_socket_parent` first (line 69), which requires owner = euid and no world-write, so the window only matters for a group-writable/readable configured parent (see X2-05).
- Recommendation:
  1. In the accept loop call `stream.peer_cred()`. Extract `fn peer_allowed(peer_uid: u32, own_uid: u32) -> bool { peer_uid == own_uid }`. On reject: warn with peer uid and pid, drop stream. On `peer_cred` error: reject.
  2. Add `UMask=0077` to the unit (with X2-13).
  3. Do NOT use a process-wide `libc::umask` guard around bind: the daemon runs on a multi-threaded tokio runtime and the log file may be opened by other threads, so the guard is a process-global race. Instead rely on the 0700 parent (X2-05 OwnerOnly for socket parent) plus chmod.
- Technique: Extract Function.
- Target paths: src/ipc/unix_server.rs (or ipc/server/listener.rs), src/service/systemd_user_service.rs.
- Effort: S. Risk: low; root clients get rejected (document).
- depends_on: X2-24 (soft).
- Verification: `cargo test --lib ipc::unix_server` (peer_allowed tests; bound socket mode 0o600); `cargo test --test ipc_integration --test server_integration`.
- Flagged by: security-and-hardening, code-audit, rust-systems-contracts.
- Verdict: ADJUSTED. Severity lowered: parent dir is already verified private before bind. Removed the process-global `umask` RAII guard step (unsafe under multi-threaded runtime).

### X2-05 is_private_dir_metadata accepts group-writable directories

- Severity: medium. Category: security.
- Smell: Primitive Obsession (bare mode check); misleading name.
- Locations: src/support/fs.rs:44-60 (`mode & 0o002 == 0 && uid == current_uid()` at 53), 62-86, 88-102; callers in src/ipc/socket_path.rs, src/config/loader.rs, src/config/dump.rs:186, src/runtime/logger.rs:112-119.
- Evidence: only world-write is checked. A user-owned 0770 or 0775 dir passes as "private".
- Impact: on a multi-user host with a custom `server.socket_path` or config dir that is group-writable, a group member can replace the socket or config.
- Recommendation:
  1. In `support/fs/private_dir.rs` (after X2-25) add `pub enum DirTrust { OwnerOnly, NoForeignWrite }`. OwnerOnly: `mode & 0o077 == 0`. NoForeignWrite: `mode & 0o022 == 0`. Both require owner = euid and non-symlink dir.
  2. Socket parent and runtime dir: OwnerOnly (daemon creates them 0700 via `ensure_private_parent`, so default installs keep passing; XDG_RUNTIME_DIR is 0700 by spec).
  3. Config, backup, log dirs: NoForeignWrite, but in the first release report group-write as a `ValidationWarning` (user-private-group umask 002 makes `~/.config/obsctl` 0775). Tighten later.
  4. Keep `ensure_private_dir(path)` as a wrapper around `ensure_dir_trust(path, DirTrust::OwnerOnly)`; migrate call sites one at a time.
  5. README: document directory permission rules; add integration tests in the same change. Needs user approval (changes accepted environments).
- Technique: Replace Primitive with Object; Parameterize Function.
- Target paths: src/support/fs.rs (fs/private_dir.rs), src/ipc/socket_path.rs, src/config/loader.rs, src/config/dump.rs, src/runtime/logger.rs, README.md.
- Effort: M. Risk: medium.
- depends_on: X2-25.
- Verification: `cargo test --lib support::fs`; `cargo test --lib ipc::socket_path` (0o770 parent rejected); `cargo test --lib config::loader` (0o775 warns); `cargo test --test server_integration --test cli_integration`.
- Flagged by: security-and-hardening, code-audit.
- Verdict: ADJUSTED. Clarified that the runtime dir from XDG is 0700 by spec, so OwnerOnly is safe there.

### X2-09 redact_json_value unused in production; message redaction repeated

- Severity: low. Category: dead-code.
- Smell: Dead Code; Duplicate Code.
- Locations: src/support/redaction.rs; src/cli/client_commands.rs:121, 127, 132, 255; src/ipc/protocol.rs:555, 648.
- Evidence: production callers outside redaction.rs use only `redact_message`. `redact_json_value` appears only in tests.
- Recommendation:
  1. Decide the owner. Recommended: do NOT redact all `Response.result` values blindly. Keys like `password_env` (holds an env var name, not a secret) would match the `password` key rule and change `--json` output, a public contract. Instead apply `redact_json_value` only where a result can carry config values (dump/get-config style responses), at construction in `server::command_executor`.
  2. Keep server-side `ErrorPayload` / `LogEvent` redaction.
  3. In client_commands.rs keep one redaction in `report` (covers local errors that never crossed IPC). In `print_envelope` (line 255) add a comment naming the local-error reason or drop it if `report` always runs first; verify call paths.
  4. If no structured payload needs it, delete `redact_json_value` and update CLAUDE.md in the same change.
- Technique: Consolidate Duplicate Conditional Fragments; Move Function to boundary.
- Target paths: src/server/command_executor.rs, src/cli/client_commands.rs, src/support/redaction.rs, CLAUDE.md.
- Effort: S. Risk: low.
- Verification: `cargo test --lib support::redaction`; `cargo test --test cli_integration` (--json unchanged).
- Flagged by: clean-code-guard, security-and-hardening.
- Verdict: ADJUSTED. Original step 1 (redact every Response.result in SessionWriter) would alter `--json` output for keys such as `password_env`; narrowed.

### X2-11 native-tls feature unused

- Severity: low. Category: build-tooling.
- Smell: Speculative Generality.
- Locations: Cargo.toml:13; src/obs/connection.rs:38.
- Evidence: `tokio-tungstenite = { version = "0.24", features = ["native-tls"] }`; only URL builder is `format!("ws://{}:{}", ..)`.
- Recommendation: drop the feature (`tokio-tungstenite = "0.24"`). Keep `MaybeTlsStream` aliases in obs/client.rs (enum exists without TLS). Adding wss is a separate contract change, only on user request. Check release.yml does not install libssl solely for this; simplify if so.
- Technique: Remove Dead Code.
- Target paths: Cargo.toml, Cargo.lock, .github/workflows/release.yml (check).
- Effort: S. Risk: very low.
- Verification: `cargo build --release`; full test; `cargo tree -i native-tls` empty.
- Flagged by: rust-systems-contracts, security-and-hardening.
- Verdict: CONFIRMED.

### X2-12 No single-instance lock; stale probe races

- Severity: low. Category: concurrency.
- Smell: TOCTOU race; Temporal Coupling.
- Locations: src/ipc/socket_path.rs:~144-168 (`prepare`), ~214-241 (`try_remove_stale_socket`, `_ => remove_socket_file_if_stale(path)` at 240), ~176-188 (`cleanup`); src/server/daemon.rs:44-82.
- Evidence: probe treats timeout and any connect error as stale; bind happens later. Two daemons started together can both remove and bind; `cleanup` unlinks whatever socket is at the path.
- Recommendation:
  1. In `src/server/socket_lifecycle.rs` (after X2-18) add `pub struct InstanceLock(File)`: open `<socket_path>.lock` with create, mode 0600, `O_NOFOLLOW`, inside the verified private parent; `libc::flock(fd, LOCK_EX | LOCK_NB)`; EWOULDBLOCK maps to the existing "live server is already running" error.
  2. `prepare()` acquires the lock first and returns it; `daemon::run` keeps it alive until after `shut_down`.
  3. With the lock held, remove any existing socket without the probe (keep the probe only for a log hint).
  4. `cleanup(&InstanceLock, ..)` signature enforces ordering.
- Technique: Introduce RAII guard; Replace heuristic with lock.
- Target paths: src/server/socket_lifecycle.rs, src/server/daemon.rs.
- Effort: M. Risk: low.
- depends_on: X2-18.
- Verification: unit test (second acquire fails); `cargo test --test server_integration`.
- Flagged by: security-and-hardening, rust-systems-contracts.
- Verdict: CONFIRMED.

### X2-13 systemd unit `$` escaping, lossy paths, no hardening directives

- Severity: low. Category: security.
- Smell: Incorrect escaping.
- Locations: src/service/systemd_user_service.rs:22-52 (`.replace('$', "\\$")` at 48, `to_string_lossy` at 43), test `unit_file_escapes_exec_path_with_dollar` at 226; src/service/installer.rs:~95-139.
- Evidence: systemd documents `$$` as the literal dollar in `ExecStart`; `\$` is not in its escape list.
- Recommendation:
  1. Map `$` to `$$`; update the pinned test. Before merging, confirm with `systemd-analyze --user verify` on a unit whose path contains `$`.
  2. `validate_service_exec_path`: reject non-UTF-8 paths (`to_str().is_none()`) with `ServiceInstallFailed` (i18n message); use the `&str` afterwards in `quote_exec_path`.
  3. Add to `[Service]`: `UMask=0077`, `NoNewPrivileges=yes`, `LockPersonality=yes`, `RestrictRealtime=yes`, `SystemCallArchitectures=native`. Do not add namespace-based directives.
  4. Extract `unit_file_content` and `quote_exec_path` to `src/service/unit_file.rs`; systemctl runner to `src/service/systemctl.rs`; keep `systemd_user_service.rs` as a shim then delete.
- Technique: Substitute Algorithm, Extract Module.
- Target paths: src/service/systemd_user_service.rs, src/service/unit_file.rs, src/service/systemctl.rs, src/service/installer.rs.
- Effort: S. Risk: low (existing units unchanged until reinstall).
- Verification: `cargo test --lib service::`; manual `systemd-analyze --user verify`.
- Flagged by: security-and-hardening, code-audit.
- Verdict: ADJUSTED. Added a manual systemd verification step before changing the pinned test, since the exact parse result of `\$` was not executed.

### X2-14 Executable trust ignores owner and parent directory

- Severity: low. Category: security.
- Smell: Comment/code mismatch.
- Locations: src/support/fs.rs:272-312; call sites with exhaustive matches in src/service/installer.rs and src/service/systemd_user_service.rs.
- Evidence: doc says "only its owner can have changed it"; `check_executable_permissions` checks exec bit, `0o022`, `0o7000` only. No uid check, no parent check.
- Recommendation:
  1. Add `InsecureExecutable::ForeignOwner` (uid not in {0, current_uid()}) and `WritableParent`.
  2. Add `check_executable_location(path)`: `symlink_metadata` of parent; require `mode & 0o022 == 0`, or sticky bit with root owner.
  3. Update both exhaustive matches with i18n messages.
  4. Test via a small `ModeOwner { mode, uid, is_dir }` struct the pure function takes.
- Technique: Extend enum; Introduce Parameter Object.
- Target paths: src/support/fs.rs (fs/executable.rs), src/service/installer.rs, src/service/systemd_user_service.rs, locales/en.yml.
- Effort: S. Risk: low.
- depends_on: X2-25.
- Verification: `cargo test --lib support::fs`; `cargo test --lib service`; `cargo test --lib cli::router`.
- Flagged by: security-and-hardening, code-audit.
- Verdict: CONFIRMED.

### X2-15 dump-config backups collide, fake success, never pruned

- Severity: low. Category: error-handling.
- Smell: Fake success return; Primitive Obsession (seconds timestamp as id).
- Locations: src/config/dump.rs:174-216; src/server/command_executor.rs:~369-412.
- Evidence: `if !config_path.exists() { return Ok(config_path.with_extension("yml.bak")); }` returns a path that was never written. Name `{stem}.{secs}.bak.yml` with `allow_overwrite = true` (line 210).
- Recommendation:
  1. Return `Result<Option<PathBuf>>`; `None` when nothing to back up; executor logs "no previous config to back up" (i18n).
  2. Use millisecond timestamp plus a counter; write with create-new semantics (X2-16 `write_atomic_create_new`); bump counter on `AlreadyExists`.
  3. Retention: keep newest 10 `{stem}.*.bak.yml`, remove older via `remove_with_type_guard`.
  4. Tests: two backups within one second both survive; missing config gives `None`; retention keeps 10.
- Technique: Replace Return Value with Option; Extract Function (`prune_backups`).
- Target paths: src/config/dump.rs, src/server/command_executor.rs, README.md (if backup naming documented).
- Effort: S. Risk: low.
- depends_on: X2-16.
- Verification: `cargo test --lib config::dump`; `cargo test --test server_integration`.
- Flagged by: clean-code-guard, code-review-and-quality.
- Verdict: CONFIRMED.

### X2-16 write_atomic_with_temp_file flag argument, racy no-overwrite, no dir fsync

- Severity: low. Category: code-smell.
- Smell: Flag Argument; Dead Code; Duplicate Code.
- Locations: src/support/fs.rs:406-453; callers src/service/installer.rs:36-41, src/config/writer.rs:19, src/config/dump.rs:210.
- Evidence: all three callers pass `true`. The `false` branch (check then rename) is test-only and non-atomic. No parent `sync_all` after rename. installer.rs:38-39 repeats `flush`/`sync_all` already done at fs.rs:428-429.
- Recommendation:
  1. Split into `write_atomic_replace(path, prefix, mode, write)` and `write_atomic_create_new(..)` (no-overwrite via `std::fs::hard_link(tmp, path)` then remove tmp). Delete the bool.
  2. After rename/link, on unix `File::open(parent)?.sync_all()`.
  3. Remove redundant flush/sync in installer closure.
  4. Retarget existing tests.
- Technique: Remove Flag Argument (Split Function).
- Target paths: src/support/fs.rs, src/service/installer.rs, src/config/writer.rs, src/config/dump.rs.
- Effort: S. Risk: very low.
- depends_on: X2-25.
- Verification: `cargo test --lib support::fs`; `cargo test --lib service::installer`; `cargo test --lib config`.
- Flagged by: code-perfection, refactoring-guru, rust-systems-contracts.
- Verdict: CONFIRMED.

### X2-17 Secret policy in support::validation; obs depends on config::schema

- Severity: low. Category: ddd-misplacement.
- Smell: Feature Envy; Inappropriate Intimacy.
- Locations: src/support/validation.rs (PasswordConfigError, resolve_connection_password, read_password_env_value); src/obs/connection.rs:3-7, 32-35; src/config/schema.rs:~114-125; src/cli/router.rs:~276.
- Evidence: obs/connection.rs imports `config::model::ConnectionConfig`, `config::schema::validate_connection_config`, `support::validation::resolve_connection_password`. Support module holds config field names.
- Recommendation:
  1. Create `src/config/secrets.rs`; move the three items with their tests. Keep `pub use crate::config::secrets::{..}` in support::validation for one change, then update callers (schema.rs, obs/connection.rs, cli/router.rs) and remove the shim. Note: after the shim is removed, `support` no longer imports `config`.
  2. Move `ObsConnectionParams::from_config` into `server::obs_supervisor` (or a `config::obs_params` fn) so `obs::connection` takes only `ObsConnectionParams { url, password, timeouts }` and stops importing config.
  3. Guard in tests/dependency_boundaries.rs: `src/obs` must not import `crate::config::schema`.
  4. Check `MAX_PASSWORD_LENGTH` and `test_env` usage in obs/connection.rs tests (lines 89-90) and move/adjust imports.
- Technique: Move Function; Extract Module.
- Target paths: src/support/validation.rs, src/config/secrets.rs, src/obs/connection.rs, src/config/schema.rs, src/cli/router.rs, src/server/obs_supervisor.rs, tests/dependency_boundaries.rs.
- Effort: M. Risk: low.
- Verification: `cargo test --lib config`; `cargo test --lib obs::connection`; `cargo test --test dependency_boundaries`.
- Flagged by: code-review-and-quality, refactoring-guru.
- Verdict: CONFIRMED.

### X2-19 CLI text output prints untrusted strings with control characters

- Severity: low. Category: security.
- Smell: Missing output encoding at trust boundary.
- Locations: src/obs/client.rs:390 (`ObsRequestFailed(comment)`); src/ipc/protocol.rs:640-652; src/cli/client_commands.rs:115-135.
- Evidence: OBS `comment` is passed through unvalidated, only redacted, and printed via `eprintln!`. JSON mode escapes; TUI drops control graphemes (ratatui).
- Recommendation:
  1. Add `pub fn strip_control_chars(s: &str) -> Cow<'_, str>` in src/support/redaction.rs (replace control chars except `\n` with U+FFFD). Idempotent.
  2. Apply in `ErrorPayload` and `LogEvent` constructors next to `redact_message`.
  3. Apply in `client_commands::report` for local errors.
  4. Test: OSC 52 sequence becomes inert.
- Technique: Extract Function; Move to boundary.
- Target paths: src/support/redaction.rs, src/ipc/protocol.rs, src/cli/client_commands.rs.
- Effort: S. Risk: very low.
- Verification: `cargo test --lib support::redaction`; `cargo test --lib ipc::protocol`; `cargo test --test cli_integration`.
- Flagged by: security-and-hardening, code-audit.
- Verdict: CONFIRMED.

### X2-20 OBS names trimmed; one bad name fails the whole refresh

- Severity: low. Category: error-handling.
- Smell: Primitive Obsession (one sanitizer for two trust sources).
- Locations: src/obs/validation.rs:4, 53-82; src/obs/requests.rs:35-38; src/obs/event_decoder.rs (name fields); src/server/snapshot_refresh.rs (`?` propagation).
- Evidence: `trim_and_validate_token_with_max_len(name, MAX_TARGET_TOKEN_LENGTH)` used for OBS-sourced names and outgoing request names; duplicates return Err.
- Recommendation:
  1. Add `validate_obs_name(raw: &str) -> Result<&str, ..>` in obs/validation.rs: control chars and length checks, no trim.
  2. Use it in `collect_unique_names`, event_decoder name fields, `requests::validate_name`. User input keeps trimming via `domain::names`.
  3. In `collect_unique_names`, skip invalid entries and duplicates, return the valid subset plus the rejected count; caller logs warn via `ServerLog`.
  4. Fake OBS fixture with `"Intro "` and an over-long name; assert snapshot contents and that `set_scene "Intro "` round-trips. Alias matching keeps `domain::names::normalized_name`.
- Technique: Split Function by trust source; Replace Exception with partial result.
- Target paths: src/obs/validation.rs, src/obs/requests.rs, src/obs/event_decoder.rs, src/server/snapshot_refresh.rs, tests/support/fake_obs_server.rs.
- Effort: M. Risk: medium (matching semantics).
- Verification: `cargo test --lib obs::validation`; `cargo test --test obs_client_integration --test server_integration`.
- Flagged by: security-and-hardening, code-review-and-quality.
- Verdict: CONFIRMED.

### X2-21 Predictable /tmp fallbacks

- Severity: low. Category: security.
- Smell: Dead Code (unworkable fallback); insecure default.
- Locations: src/ipc/socket_path.rs:33-43; src/server/daemon.rs:238-241.
- Evidence: `PathBuf::from(format!("/tmp/obsctl-{uid}/obsctl.sock"))`; `fallback_config_path` returns `/tmp/obsctl_config.yml`, whose parent `/tmp` is world-writable and therefore always fails the private-parent check.
- Recommendation:
  1. Socket: after XDG_RUNTIME_DIR, try `~/.local/state/obsctl/obsctl.sock` (created 0700) before `/tmp/obsctl-{uid}`; log a warn when `/tmp` is used. CLI, TUI and daemon share `default_socket_path`, so they stay consistent.
  2. Config: remove `fallback_config_path`; when no config path resolves, fail with `ObsctlError::ConfigNotFound` (variant exists, errors.rs:6).
  3. README: document socket resolution order in the same change.
- Technique: Remove Dead Code; Replace magic path with policy.
- Target paths: src/ipc/socket_path.rs (support/socket_path.rs after X2-18), src/server/daemon.rs, README.md.
- Effort: S. Risk: medium (socket path contract).
- depends_on: X2-18.
- Verification: `cargo test --lib ipc::socket_path`; `cargo test --test server_integration --test cli_integration`.
- Flagged by: security-and-hardening.
- Verdict: CONFIRMED.

### X2-22 Unbounded log file; tracing-appender unused; file open outside support::fs

- Severity: low. Category: build-tooling.
- Smell: Speculative Generality; Divergent Change.
- Locations: Cargo.toml:24; src/runtime/logger.rs:112-150 (`prepare_log_parent`, `open_safe_log_file`).
- Evidence: `tracing-appender = "0.2"` declared; no `tracing_appender` use in src. Log opened append-only, no rotation.
- Recommendation:
  1. Move `open_safe_log_file` to `support::fs` (atomic.rs) as `open_append_private_no_follow`, with tests.
  2. Implement size cap: on open, if length > 10 MiB, rename to `obsctl.log.1` (replace previous) using guarded helpers. Drop `tracing-appender` (its own opener does not apply `O_NOFOLLOW`/0600 guarantees without verification).
  3. Guard (X2-23) against fs mutation APIs outside `src/support/fs*`.
- Technique: Move Function; Remove Dead Code.
- Target paths: Cargo.toml, src/runtime/logger.rs, src/support/fs.rs.
- Effort: M. Risk: low.
- depends_on: X2-25.
- Verification: `cargo test --lib runtime::logger`; `cargo test --lib support::fs`; `cargo tree -i tracing-appender` empty.
- Flagged by: rust-systems-contracts, security-and-hardening.
- Verdict: CONFIRMED.

### X2-23 Duplicated scanners in guard tests; no security guards

- Severity: low. Category: test-smell.
- Smell: Duplicate Code.
- Locations: tests/architecture_boundaries.rs (helpers ~53-285); tests/dependency_boundaries.rs (helpers ~93-361).
- Evidence: both define `rust_files`, `collect_rust_files`, `production_source`, `strip_comments`, `skip_line_comment`, `skip_block_comment`, `strip_cfg_test_modules`, `matching_brace_end`, `skip_string_literal`, `skip_char_literal`, `extract_imports`, `normalize_import`, `is_keyword_at`, `is_ident_char`, `relative_path`.
- Recommendation:
  1. Create `tests/support/source_scan.rs` with the shared helpers. Include via `#[path = "support/source_scan.rs"] mod source_scan;` in each guard file (inline-support convention).
  2. Delete duplicates.
  3. New guards: (a) outside `src/support/fs*`, production source must not contain `OpenOptions`, `set_permissions`, `remove_file`, `fs::rename`, `File::create`, `fs::write(` (substring scan; lands after X2-22 or with an allow-list for logger.rs until then); (b) `tokio_tungstenite` only under `src/obs`; (c) layering rules from X2-17/X2-18.
  4. Grep first for any other existing mutation uses outside support/fs (e.g. `config/paths.rs`, `service`), and allow-list or move them.
- Technique: Extract Module (shared test support).
- Target paths: tests/architecture_boundaries.rs, tests/dependency_boundaries.rs, tests/support/source_scan.rs.
- Effort: S. Risk: very low.
- depends_on: X2-22 (for guard (a) only).
- Verification: `cargo test --test architecture_boundaries --test dependency_boundaries`.
- Flagged by: code-review-and-quality, refactoring-guru.
- Verdict: CONFIRMED.

### X2-26 Config writes spread over CommandExecutor and CLI; lock in-process only

- Severity: low. Category: god-type.
- Smell: Large Class; Divergent Change; Shotgun Surgery.
- Locations: src/server/command_executor.rs:96, 113, 369-412 (dump, lock at 383), 469-539 (`edit_config_file`, lock at 483), ~768-827 (reload); src/cli/router.rs:~172-192, 262-297.
- Evidence: `config_file: Mutex<()>` is a tokio mutex inside the daemon; CLI `init`/setup write the same file with no shared lock.
- Recommendation:
  1. Extract `src/server/config_file.rs`: `pub struct ConfigFile { path: PathBuf, lock: Mutex<()> }` with `read_base`, `edit(F)` returning `(Config, Vec<ValidationWarning>)` (broadcast stays in executor), `replace_with_backup`, `reload`. Keep the documented write-before-swap ordering of `edit_config_file` exactly.
  2. `CommandExecutor` holds `Option<ConfigFile>`.
  3. Follow-up: advisory `flock` on `<config>.lock` in `config::writer` used by both `ConfigFile` and CLI init/setup.
  4. Coordinate with the server lane that owns the wider `command_executor.rs` split.
- Technique: Extract Class; Move Method.
- Target paths: src/server/command_executor.rs, src/server/config_file.rs, src/config/writer.rs, src/cli/router.rs.
- Effort: L. Risk: medium.
- depends_on: X2-16.
- Verification: `cargo test --lib server::command_executor`; `cargo test --test server_integration --test cli_integration`.
- Flagged by: refactoring-guru, code-review-and-quality.
- Verdict: CONFIRMED.

## 6. Strengths to preserve

- `FrameReader` caps while reading (`take(budget)`), cancellation-safe, tested against endless input (src/ipc/codec.rs).
- `encode_framed` caps outgoing frames; oversized Response becomes `IPC_PROTOCOL_ERROR` with the same id (src/ipc/unix_server.rs:245-274).
- Strict payload allow-listing: bounded ids and command names, unknown arg keys rejected, token validator on string args, hidden list cap (src/server/command_args.rs).
- `sanitize_response_id` re-validates and matches response ids.
- `remove_with_type_guard`: rename-then-recheck delete with restore (src/support/fs.rs).
- Atomic writes: `create_new` 0600 temp, drop guard, `sync_all`, destination re-check; reads with `O_NOFOLLOW` and ancestor symlink checks.
- `current_uid` uses `geteuid` with documented rationale.
- `SystemctlRunner`: no shell, cleared env, fixed PATH, allow-listed absolute binaries, permission check; control chars rejected in exec path.
- Debug impls redact passwords (`ConnectionConfig`, `ObsConnectionParams`) with tests.
- Idempotent, Unicode-safe redaction at `ErrorPayload` and `LogEvent` construction.
- `shutdown_server` gated by `server.allow_remote_shutdown` (default false).
- Hardened env reading with safe fallbacks; `OBSCTL_CONFIG` rejects relative and symlinked paths.
- OBS handshake bounded by timeout; pending requests cancelled; names validated at decoder.
- Bounded per-connection lanes (depth 32).
- No reachable daemon panic from client input found; `unsafe` limited to `geteuid` and test env mutation, each with SAFETY comments.

## 7. Refuted findings appendix

None refuted. All 26 reviewer findings had evidence in the code. Six were adjusted (X2-04 severity and umask step removed; X2-05 clarification; X2-08 line numbers; X2-09 narrowed to avoid a `--json` contract change; X2-13 manual verification step; X2-18 re-export shim, ordering and guard qualification).

## Not checked / risks

- No cargo run; no test executed. tungstenite `WebSocketConfig` field names and tokio `try_join_next` availability must be confirmed against Cargo.lock versions before coding.
- systemd parse behavior of `\$` not executed; X2-13 step 1 requires `systemd-analyze` confirmation.
- X2-03, X2-05, X2-06, X2-21 change accepted behavior and README tables; they need user approval and must ship as one contract unit.
