# Lane L04-ipc: deep review of `src/ipc/*.rs`

- **Lane:** L04-ipc
- **Scope:** `src/ipc/codec.rs` (352), `src/ipc/mod.rs` (6), `src/ipc/protocol.rs` (2079), `src/ipc/session.rs` (208), `src/ipc/socket_path.rs` (853), `src/ipc/unix_client.rs` (585), `src/ipc/unix_server.rs` (1066). Also covers the code these files reach into: `src/server/client_registry.rs`, `src/server/state_store.rs::broadcast`, `src/server/command_executor.rs` (reply building), `src/server/daemon.rs` (socket lifecycle), and `tests/{architecture,dependency}_boundaries.rs`.
- **Date:** 2026-11-28
- **Commit reviewed:** `89a1e92` (main, clean tree)
- **Mode:** read-only. No code edited. No cargo run in this lane. Every claim was re-checked against the source by the verifier (grep / sed / git show).

Production vs test lines (the `#[cfg(test)]` line marks where tests start):

| File | Production | Tests |
|---|---|---|
| protocol.rs | 1-905 (905) | 906-2079 (1173) |
| unix_server.rs | 1-541 (541) | 542-1066 (525) |
| socket_path.rs | 1-314 (314) | 315-853 (539) |
| unix_client.rs | 1-346 (346) | 347-585 (239) |
| codec.rs | 1-146 (146) | 147-352 (206) |
| session.rs | 1-134 (134) | 135-208 (74) |

### Skills applied

Reviewer pass loaded and applied:
- `refactoring-guru`: each finding names a smell and the smallest technique. Behavior changes are split out from refactors.
- `rust-systems-contracts`: port typing, error contracts, cargo test targets for verification.
- `api-and-interface-design`: Hyrum's law on wire strings, additive transitions behind `pub use` facades, typed accessors.
- `clean-code-guard`: dead branches, fake-success fallback, `Result<(), ()>`, redundant guards.
- `code-perfection`: smell gate (Data Clumps, Long Parameter List, Middle Man, Primitive Obsession).
- `code-complete`: routine size and parameters, defensive checks only at trust boundaries.
- `code-review-and-quality` / `code-review`: five axes, evidence-backed findings, PLAUSIBLE marking for findings not reproduced.
- `security-and-hardening`: Unix-socket trust boundary, frame caps, deletion-path checks, local DoS.
- `performance-engineering`: used only to require measurement before L04-22.

Skills that do not apply, with the reason:
- `frontend-ui-engineering`, `frontend-design`, `frontend-dev-guidelines`: no UI in `src/ipc`.
- `security-best-practices`: covers Python/JS/Go only. Its transferable parts are covered by `security-and-hardening`.
- `architecture-review`: needs the Ontoly CLI/MCP, which is not in this repo. Dependency direction was checked by hand with grep instead.
- `rust-linux-apps`: GTK/Ratatui lifecycle. Not used in `src/ipc`.
- `workflow-authoring`, `planning-and-task-breakdown`: they shape the orchestration and the migration order in section 4. They do not produce findings.
- Web-specific parts of `security-and-hardening` (CORS, cookies, headers, SSRF, LLM) do not apply to a Unix-socket daemon.

The verifier did not reload skills. It re-opened every cited line range and tried to refute each finding.

---

## 2. Summary

Counts after verification: **high 2, medium 9, low 15, refuted 0.** 26 findings survive (19 CONFIRMED, 7 ADJUSTED). 1 reviewer finding (L04-05) is merged as a sub-step of L04-04 but stays listed.

1. **High: `protocol.rs` is a god file (L04-01).** It holds 905 production lines across 8 independent wire concerns, plus a single 1173-line test module. Split it into `src/ipc/protocol/` behind a path-stable `pub use` facade. **Verifier correction:** the architecture guard strips only *inline* `#[cfg(test)] mod tests { ... }` blocks. A separate `wire_tests.rs` that imports `crate::obs::state` would fail `ipc_modules_do_not_import_obs_implementation_modules`. So golden wire tests must stay inline in `protocol/mod.rs`.
2. **High: the transport imports daemon internals (L04-02).** `unix_server.rs:20` does `use crate::server::client_registry::ClientRegistry`, which creates a server -> ipc -> server cycle. No guard covers it. Move `ClientRegistry` into `ipc` and add a guard.
3. **Medium: wire envelope and port typing.** `ServerMessage::Response` is rebuilt by hand at about 8 production sites (L04-03). `CommandDispatch.reply` carries a whole `ServerMessage`, which forces `sanitize_response_id` and the "malformed state-init" defensive paths (L04-04). `BroadcastHub::publish(topic, msg)` states the topic twice (L04-12).
4. **Medium: one real availability bug (L04-06).** The accept loop `break`s on the first `accept()` error (EMFILE etc.). The daemon then exits 0, and `Restart=on-failure` does not restart it.
5. **Medium: `unix_server.rs` handler data clump (L04-07), split socket policy (L04-08), `socket_path.rs` holds three responsibilities with `Result<(), String>` errors (L04-09), and session.rs is misnamed (L04-27, low).**
6. **Medium (PLAUSIBLE): session receivers are created eagerly (L04-15).** Pre-subscribe backlog gets replayed. The ordering of the initial snapshot is not enforced.
7. **Medium: the architecture guards are copy-pasted across two test files, cover only `use` lines, and have no ipc -> server/tui/cli rule (L04-26).**
8. **Low: API surface and hygiene (L04-10, 11, 13, 14, 16-25).** Middle-man wrappers, stringly-typed errors, the undocumented `_serialization_error` payload, test smells, and history-narrative comments.

Every refactor is path-stable: `crate::ipc::protocol::X`, `crate::ipc::socket_path::X`, `crate::ipc::unix_server::IpcServer`, and `crate::ipc::session::X` keep compiling throughout. No refactor changes wire JSON. Behavior changes (L04-06, 13, 15, 20b, 21, 22) are isolated and need maintainer approval.

---

## 3. Prior refactor assessment

IPC-scoped history (`git log -- src/ipc`):
- `d6e599d` made the command vocabulary a single published table (`COMMANDS` / `CommandSpec`).
- `f4623a5` split the line handler.
- `9493c4e` gave the client one frame sender and one skip budget.
- `57b0bbf` and `23c292c` built the cancellation-safe `FrameReader` and cap-while-reading.
- `231137c` derived the topic and error-code tables from one source, and moved socket lifecycle from `server::daemon` into `ipc::socket_path`.
- `2980e62` added per-connection command lanes.
- `9ba71a8` added the client whole-exchange timeout.

Broad rounds:
- `c516762` deduplicated `unix_server` (`SessionWriter`, `forward_broadcast`, `reject`) and `unix_client`.
- `5ba49a8` and `2e30b98` were small or cosmetic for ipc.
- `b011b90` ("split oversized modules") **added** 239 lines to `protocol.rs`. It moved the reply DTOs out of `command_executor`: the right owner, at the wrong granularity. It split nothing in ipc. Verified with `git show --stat b011b90`: `src/ipc/protocol.rs | 239 +++`.
- `96a1236`, `26c7d26`, `d10cb6f`, `64156bb`, `1d71ff0` did not touch `src/ipc`.

**Verdict:** the earlier rounds produced real improvements *inside* files: single-source tables, correctness fixes with strong tests, and named helpers. They did **not** produce module boundaries:
- `protocol.rs` became the dumping ground for every wire concern.
- `socket_path.rs` gained a third responsibility (daemon lifecycle), while bind-time policy stayed in `unix_server` (two homes for one policy).
- `session.rs` contains no session logic.
- The `ipc -> server::client_registry` import (dates to `70c6e13`) survived every round because no guard catches it.

This plan keeps all earlier work (the tables, `FrameReader`, `SessionWriter`, `Awaiting` / `UnmatchedFrames`, socket lifecycle) and only relocates it.

---

## 4. Proposed module split for `src/ipc`

### Before

```
src/ipc/
  mod.rs
  codec.rs          146 prod / 206 test
  protocol.rs       905 prod / 1173 test   <- god file
  session.rs        134 prod / 74 test     <- hub + port + per-session set, misnamed
  socket_path.rs    314 prod / 539 test    <- location + policy + lifecycle
  unix_client.rs    346 prod / 239 test
  unix_server.rs    541 prod / 525 test    <- bind policy + accept + session loop + writer + handlers
src/server/client_registry.rs              <- imported by ipc (wrong direction)
```

### After

```
src/ipc/
  mod.rs                 module decls only (+ broadcast, dispatch, client_registry)
  codec.rs               framing only, unchanged except `encode` doc/visibility (L04-19)
  protocol/              Published Language. Deps: serde, serde_json, time, tracing,
                         crate::domain::errors, crate::support::{redaction, validation}
    mod.rs               `mod` decls + `pub use` of every formerly-pub item
                         + inline `#[cfg(test)] mod tests { ... }` with the cross-type golden wire tests
                           (the only place that may import crate::obs::state, because the guard strips it)
    limits.rs            MAX_IPC_LINE_BYTES, MAX_IPC_REQUEST_ID_BYTES, MAX_COMMAND_NAME_BYTES, MAX_SUBSCRIBE_TOPICS
    envelope.rs          ClientMessage, ServerMessage (+ obs_event, log_event, later state_event/success/failure/into_outcome),
                         private serialize_payload
    command.rs           RENAME_FROM, ServerCommand, CommandSpec, COMMANDS, private TARGET/NONE/RENAME, CommandPayload
    topic.rs             TOPIC_*, Topic, SubscribeTopicsError, normalize_subscribe_topics
    token.rs             validate_ipc_request_id, validate_command_name, private validate_bounded_token
    events.rs            InputMeterLevel, ObsEventPayload, LogLevel, LogEvent
    replies.rs           DumpConfigResult, Set/Save/DeleteSceneProfileResult, SceneProfileEntry, SceneProfileListing
    error_code.rs        ErrorPayload, ErrorCodeSpec, ERROR_CODES, PublicErrorCode, public_error_code,
                         exit_code_for_public_error_code   (only protocol file importing domain::errors)
  broadcast.rs           BROADCAST_CAPACITY, BroadcastHub
  dispatch.rs            CommandDispatch, CommandLanes (+ impls), later CommandOutcome (L04-04)
  session.rs             transitional shim: pub use super::broadcast::*; pub use super::dispatch::*;  -> deleted later
  client_registry.rs     ClientRegistry, ClientGuard (moved from src/server, L04-02)
  unix_client.rs         stays one file (cohesive, 346 prod lines)
  unix_server/
    mod.rs               IpcServer {bind, bind_with_registry, run}, accept loop, STATE_INIT_REQUEST_ID, SessionControl
    connection.rs        run_session, forward_broadcast, log_frame_error, SessionSubscriptions
    handlers.rs          SessionContext + handle_line/handle_command/handle_subscribe/send_initial_state/dispatch_and_forward
    writer.rs            SessionWriter (send, send_error, reject, send_oversized_fallback)
  socket_path/
    mod.rs               pub use location::*; pub use policy::*; pub use lifecycle::{prepare, cleanup};
    location.rs          SocketPathValidationError, default_socket_path, is_valid_runtime_dir,
                         parse_server_socket_path, parse_optional_server_socket_path, resolve_server_socket_path
    policy.rs            require_absolute, ensure_private_socket_parent, validate_socket_path, ensure_socket_file,
                         socket_parent_is_private, check_socket_path + bind_private_listener (L04-08)
    lifecycle.rs         prepare, cleanup, try_remove_stale_socket, remove_socket_file_if_stale,
                         SocketFileValidation, validate_socket_file_for_cleanup
```

**Verifier correction (applies to every split in this lane):** `tests/dependency_boundaries.rs::strip_cfg_test_modules` (lines 159-190) strips only text that matches `#[cfg(test)]` followed by `mod tests {`. Therefore:
- Every new submodule keeps its tests as an inline `#[cfg(test)] mod tests { ... }`, named exactly `tests`.
- Do not use `#[cfg(test)] mod wire_tests;` pointing at a separate file. The guard would scan that file as production code.
- The reviewer's original `protocol/wire_tests.rs` is dropped. Those tests stay inline in `protocol/mod.rs`.

**Verifier correction (L04-19):** `MAX_IPC_LINE_BYTES` stays in `protocol/limits.rs`. It is a published wire limit; tests import it as `obsctl_rs::ipc::protocol::MAX_IPC_LINE_BYTES` at `tests/ipc_integration.rs:248`, and `src/server/command_args.rs:63` doc-links it. Moving it into codec and re-exporting it from protocol would make protocol depend on codec, which inverts the direction stated below.

### Responsibility per file and dependency direction

`protocol/*` <- `codec` <- {`broadcast`, `dispatch`} <- {`unix_server/*`, `unix_client`}. `socket_path/*` depends only on `support`. `client_registry` depends on std only. Nothing in `src/ipc` imports `server`, `tui`, `cli`, or `obs` (enforced after L04-02 / L04-26). Inside `protocol`, `error_code.rs` is the only importer of `domain::errors`. `events.rs` and `error_code.rs` import `support::redaction`. `token.rs` imports `support::validation`.

### Move table

| Item | From | To |
|---|---|---|
| `MAX_IPC_LINE_BYTES`, `MAX_IPC_REQUEST_ID_BYTES`, `MAX_COMMAND_NAME_BYTES`, `MAX_SUBSCRIBE_TOPICS` | protocol.rs:10-16 | protocol/limits.rs |
| `ClientMessage` | protocol.rs:18-23 | protocol/envelope.rs |
| `CommandPayload` + impl, `RENAME_FROM`, `ServerCommand`, `CommandSpec`, `TARGET`/`NONE`/`RENAME`, `COMMANDS`, `impl ServerCommand`, `Display` | protocol.rs:25-329 | protocol/command.rs |
| `ServerMessage` + impl, `serialize_payload` | protocol.rs:331-373 | protocol/envelope.rs |
| `SubscribeTopicsError`, `normalize_subscribe_topics` | protocol.rs:375-461 | protocol/topic.rs |
| `validate_bounded_token`, `validate_ipc_request_id`, `validate_command_name` | protocol.rs:463-482 | protocol/token.rs |
| `InputMeterLevel`, `ObsEventPayload`, `LogLevel`, `LogEvent` | protocol.rs:484-565 | protocol/events.rs |
| reply DTOs | protocol.rs:567-632 | protocol/replies.rs |
| `ErrorPayload` ... `exit_code_for_public_error_code` | protocol.rs:634-865 | protocol/error_code.rs |
| `TOPIC_*`, `Topic` | protocol.rs:867-904 | protocol/topic.rs |
| `BROADCAST_CAPACITY`, `BroadcastHub` | session.rs:8-76 | broadcast.rs |
| `CommandDispatch`, `CommandLanes`, 2 impls | session.rs:78-119 | dispatch.rs |
| `SessionSubscriptions` | session.rs:121-133 | unix_server/connection.rs (private) |
| `ClientRegistry`, `ClientGuard` | server/client_registry.rs | ipc/client_registry.rs |
| `check_socket_path` + bind policy body | unix_server.rs:42-54, 69-75 | socket_path/policy.rs |
| `SessionWriter` | unix_server.rs:196-275 | unix_server/writer.rs |
| `run_session`, `forward_broadcast`, `log_frame_error` | unix_server.rs:116-194, 277-313 | unix_server/connection.rs |
| `handle_line` ... `sanitize_response_id` | unix_server.rs:315-540 | unix_server/handlers.rs |
| location / policy / lifecycle groups | socket_path.rs (see L04-09) | socket_path/{location,policy,lifecycle}.rs |

### Migration order (one commit per step, build and tests green after each)

1. L04-02: registry move + new guard.
2. L04-01: protocol split (pure moves).
3. L04-27: session split.
4. L04-09: socket_path split. Then L04-08: bind policy move.
5. L04-07: unix_server split.
6. Small API work: L04-03 (constructors), L04-12, L04-14, L04-11, L04-16, L04-17, L04-18, L04-19, L04-23, L04-24, L04-25 (inside the move commits).
7. L04-04: `CommandOutcome` port. This removes `sanitize_response_id`, so L04-05 becomes moot.
8. L04-26: guard tooling.
9. Behavior changes, each approved and committed alone: L04-06, L04-15, L04-20 (part b), L04-21, L04-13, L04-22 (measure first).

---

## 5. Findings

Ordered by severity, then ID.

### L04-01: `protocol.rs` is a god file. Eight unrelated wire concerns sit in 905 production lines plus 1173 test lines

- **Severity:** high. **Category:** god-file.
- **Smell:** Large Class / Divergent Change.
- **Locations:** `src/ipc/protocol.rs`:
  - 10-16: limits
  - 18-23 and 331-373: envelope
  - 25-329: command vocabulary
  - 375-461 and 867-904: topics
  - 463-482: token validation
  - 484-565: event payloads
  - 567-632: reply DTOs
  - 634-865: error taxonomy
  - 906-2079: tests
- **Evidence:** `#[cfg(test)]` is at line 906. The file imports `crate::domain::errors::ObsctlError` (line 6), which only the error-code section uses, and `redact_message` (line 7), which only `LogEvent` and `ErrorPayload` use. Each of these touches a different region of the file:
  - Adding a command edits 105-129 and 149-292.
  - Adding an error code edits 668-770 and 824-848.
  - Adding an event edits 492-529.
  - Reply DTOs (567-632) were appended by `b011b90`.
- **Impact:** every wire change lands in one 2k-line file. Reviewers cannot see which part of the Published Language changed. A failing test in the 1173-line test module does not point to the concern.
- **Recommendation** (pure moves, no renames, no signature changes):
  1. `git mv src/ipc/protocol.rs src/ipc/protocol/mod.rs`. Build stays green.
  2. Create the following files one at a time. Each is its own commit with `cargo test --lib ipc::protocol` green. Each new file has its own inline `#[cfg(test)] mod tests { use super::*; ... }`.
     - `limits.rs`: the four constants.
     - `token.rs`: `validate_bounded_token` (private), `validate_ipc_request_id`, `validate_command_name`, and their tests near 2064-2078.
     - `topic.rs`: `TOPIC_STATE`/`TOPIC_EVENTS`/`TOPIC_LOGS`, `Topic` + impl, `SubscribeTopicsError` + impl, `normalize_subscribe_topics`, and the topic/normalize tests (around 1968-2062).
     - `command.rs`: `RENAME_FROM`, `ServerCommand`, `CommandSpec`, private `TARGET`/`NONE`/`RENAME`, `COMMANDS`, `impl ServerCommand` + `Display`, `CommandPayload` + impl, plus tests `_server_command_variant_guard`, `every_command_has_a_spec*`, `command_payload_constructors*`, `save_scene_profile_*`, `parse_rejects_unknown_command_names` (around 1107-1244).
     - `events.rs`: `InputMeterLevel`, `ObsEventPayload`, `LogLevel`, `LogEvent`, and the ObsEventPayload variant guard (around 1086-1105) plus the LogEvent-specific tests.
     - `replies.rs`: the six reply DTOs, the `assert_keys` helper, and the DTO key tests (around 914-1084).
     - `error_code.rs`: `ErrorPayload`, `ErrorCodeSpec`, `ERROR_CODES`, `PublicErrorCode` (all impls, private `from_obsctl_error`), `Display`, `public_error_code`, `exit_code_for_public_error_code`, and the error-code mapping tests (around 1711-1766, 1796-1966, including the `OBSCTL_ERROR_VARIANT_COUNT` table that CLAUDE.md names).
     - `envelope.rs`: `ClientMessage`, `ServerMessage` + impl, private `serialize_payload`.
  3. The cross-type golden wire tests stay in the inline `#[cfg(test)] mod tests` of `protocol/mod.rs`. These are `assert_wire_json`, `fixed_log_event`, `command_request_wire_json_is_stable`, `subscribe_request_*`, `success_response_*`, `error_response_*_all_public_error_codes`, `state_event_wire_json_is_stable`, `obs_event_wire_json_covers*`, `log_event_wire_json_*`, and `log_event_round_trips*`. **Do not** move them into a separate `wire_tests.rs` file: it imports `crate::obs::state` (current line 909), and the guard only strips inline `#[cfg(test)] mod tests {` blocks.
  4. `protocol/mod.rs` keeps only `mod` declarations and `pub use limits::*; pub use envelope::*; pub use command::*; pub use topic::*; pub use token::*; pub use events::*; pub use replies::*; pub use error_code::*;`. Private items (`serialize_payload`, `validate_bounded_token`, `TARGET`/`NONE`/`RENAME`) stay file-private, so glob re-exports do not leak them.
  5. Cross-file references use `super::`. For example, `topic.rs` needs `super::{envelope::ServerMessage, error_code::{ErrorPayload, PublicErrorCode}, limits::MAX_SUBSCRIBE_TOPICS}`, and `token.rs` needs `super::limits`.
  6. Move the two misplaced redaction tests out (L04-24), not into a protocol file.
- **Technique:** Extract Module behind a path-stable facade.
- **Target paths:** `src/ipc/protocol/{mod,limits,envelope,command,topic,token,events,replies,error_code}.rs`.
- **Effort:** M. **Risk:** low. Serde attributes travel with the types, so wire JSON cannot change. If a `pub use` is missed, the compiler catches it.
- **Depends on:** none.
- **Verification:**
  - Run `cargo test --lib ipc::` and `cargo test --test ipc_integration --test server_integration --test cli_integration --test tui_session --test tui_widget_rendering` before and after. The golden test bodies must be unchanged (empty diff of their bodies).
  - Run `cargo test --test dependency_boundaries --test architecture_boundaries`. The domain guard still matches the `crate::ipc::protocol::` prefix, and the ipc->obs guard must still pass, which proves the tests stayed inline.
  - Run `cargo clippy --all-targets --all-features -- -D warnings` and `cargo fmt --check`.
  - Acceptance: no file under `src/ipc/protocol/` has more than about 300 production lines, and `git diff --stat` shows nothing outside `src/ipc/`.
- **Skills:** refactoring-guru, code-perfection, api-and-interface-design, rust-systems-contracts.
- **Verdict:** ADJUSTED. Line ranges confirmed. The separate `wire_tests.rs` was replaced by inline tests in `mod.rs`, because the guard's stripper (`tests/dependency_boundaries.rs:159-190`) would flag a separate file's `use crate::obs::state`. `MAX_IPC_LINE_BYTES` stays in `limits.rs` (see L04-19).

### L04-02: The transport imports daemon internals: `ipc::unix_server` depends on `server::client_registry`

- **Severity:** high. **Category:** boundary-violation.
- **Smell:** Inappropriate Intimacy. The dependency points outward (ipc -> server) and forms a module cycle.
- **Locations:**
  - `src/ipc/unix_server.rs:20, 26, 57-65, 116-122`
  - `src/server/client_registry.rs:1-57`
  - importers `src/server/mod.rs:1`, `src/server/daemon.rs:14`, `src/server/command_executor.rs:43`, `src/server/command_lanes.rs:113` (tests), and `tests/server_integration.rs:32`
  - `tests/dependency_boundaries.rs:6-19`
- **Evidence:** `use crate::server::client_registry::ClientRegistry;` (unix_server.rs:20). `run_session` calls `registry.register()` (line 122). `ClientRegistry` is an `Arc<AtomicUsize>` counter with an RAII `ClientGuard`, and it has no server dependency. The only ipc guard (`ipc_modules_do_not_import_obs_implementation_modules`) checks `obs` only.
- **Impact:** creates a module cycle (server -> ipc -> server). ipc cannot be reasoned about or reused without the daemon. It violates the layering in CLAUDE.md.
- **Recommendation:**
  1. Create `src/ipc/client_registry.rs`. Move `ClientRegistry`, `ClientGuard`, and the `register_and_drop` test verbatim. Add `pub mod client_registry;` to `src/ipc/mod.rs`.
  2. Replace the body of `src/server/client_registry.rs` with `pub use crate::ipc::client_registry::{ClientGuard, ClientRegistry};`, so the server importers and `tests/server_integration.rs:32` compile unchanged.
  3. Change `unix_server.rs:20` to `use crate::ipc::client_registry::ClientRegistry;`.
  4. In a follow-up commit, migrate `daemon.rs:14`, `command_executor.rs:43`, `command_lanes.rs:113`, and `tests/server_integration.rs:32` to the ipc path. Then delete `src/server/client_registry.rs` and `pub mod client_registry;` in `src/server/mod.rs`.
  5. Add a test `ipc_modules_do_not_import_server_tui_or_cli` to `tests/dependency_boundaries.rs`. Mirror lines 6-19 with a matcher `imports_crate_module(i,"server") || imports_crate_module(i,"tui") || imports_crate_module(i,"cli") || imports_package_module(i,"obsctl_rs","server") || ...` for the same three modules.
- **Technique:** Move Class + transitional re-export + fitness function.
- **Target paths:** `src/ipc/client_registry.rs`, `src/ipc/mod.rs`, `src/server/client_registry.rs`, `src/server/mod.rs`, `src/server/{daemon,command_executor,command_lanes}.rs`, `tests/server_integration.rs`, `tests/dependency_boundaries.rs`.
- **Effort:** S. **Risk:** low. Pure move; the Relaxed-atomics semantics are unchanged.
- **Depends on:** none.
- **Verification:**
  - `cargo test --lib ipc::client_registry ipc::unix_server`.
  - `cargo test --test dependency_boundaries`. The new test fails before step 3 and passes after.
  - `cargo test --test server_integration`, because `get_server_status` reports the client count.
  - clippy with `-D warnings`.
- **Skills:** refactoring-guru, api-and-interface-design.
- **Verdict:** ADJUSTED. Confirmed. Added the importer the reviewer missed: `tests/server_integration.rs:32`.

### L04-03: `ServerMessage::Response` is a data clump rebuilt by hand. There are no canonical constructors and no decoder

- **Severity:** medium. **Category:** duplication.
- **Smell:** Data Clumps / Duplicate Code / Primitive Obsession. `ok: bool` + `Option` result + `Option` error permits `ok: true` together with `error: Some`.
- **Locations:**
  - `src/ipc/protocol.rs:333-346` (definition) and 393-403 (`to_protocol_response`)
  - `src/ipc/unix_server.rs:251-259` (oversized fallback), 455-460 (subscribe ack), 499-506 (private `err_response`)
  - `src/server/command_executor.rs:171-187`
  - decoders in `src/cli/client_commands.rs:81-100` and `src/tui/daemon.rs:205-220`
  - `src/ipc/unix_client.rs:313-326`
- **Evidence:** `err_response` (unix_server.rs:499) is private. The same failure shape is therefore rebuilt in protocol.rs:394-402, unix_server.rs:251-259, and command_executor.rs:180-185. Success responses are built inline at command_executor.rs:172-177 and unix_server.rs:455-460. Client-side interpretation of `ok`/`result`/`error` is duplicated in client_commands.rs:82-100 and tui/daemon.rs:206-220 (`reply_payload`). `unix_client::subscribe` needs an unreachable `_ =>` arm (lines 323-325).
- **Impact:** every reply path re-derives the envelope. The invariant `ok == error.is_none()` is not enforced. Clients duplicate interpretation.
- **Recommendation:**
  1. Step A, additive, in `protocol/envelope.rs`:
     - `pub fn success(id: impl Into<String>, result: Option<Value>) -> Self`
     - `pub fn failure(id: impl Into<String>, code: PublicErrorCode, message: impl AsRef<str>) -> Self`. It must call `ErrorPayload::new`, which redacts.
     - `pub fn into_outcome(self) -> Option<Result<Option<Value>, ErrorPayload>>`. Returns `None` for `Event`.
  2. Step B: change `err_response` to call `ServerMessage::failure`, inline it at its callers, and delete it. Replace protocol.rs:394-402, unix_server.rs:251-259 and 455-460, and command_executor.rs:172-185 with the constructors.
  3. Step C: rewrite `client_commands.rs:81-100` and `tui/daemon.rs::reply_payload` on top of `into_outcome()`. Keep the existing `t!` keys and the `cli.client.unexpected_event` path (the `None` case).
  4. Step D (optional, its own commit, high churn): extract `pub struct Response { id, ok, result, error }` and make the variant `Response(Response)`. Serde internally tagged newtype-over-struct produces identical JSON. The golden tests `success_response_wire_json_is_stable` and `error_response_wire_json_covers_all_public_error_codes` guard it.
- **Technique:** Replace Constructor with Factory Function, then Extract Type.
- **Target paths:** `src/ipc/protocol/envelope.rs`, `src/ipc/protocol/topic.rs`, `src/ipc/unix_server/{handlers,writer}.rs`, `src/server/command_executor.rs`, `src/cli/client_commands.rs`, `src/tui/daemon.rs`.
- **Effort:** M. **Risk:** low for steps A-C, since field values are identical. Step D touches many match sites.
- **Depends on:** L04-01.
- **Verification:** `cargo test --lib ipc:: server::command_executor`. `cargo test --test cli_integration --test ipc_integration --test server_integration` (the `--json` envelope and exit codes are unchanged). Golden tests are unchanged.
- **Skills:** refactoring-guru, api-and-interface-design, clean-code-guard.
- **Verdict:** CONFIRMED.

### L04-04: The `CommandDispatch` reply carries a whole `ServerMessage`, so the session must police the id and variant of its own executor's answer

- **Severity:** medium. **Category:** api-contract.
- **Smell:** Primitive Obsession at a port. Illegal states are representable: the executor can reply with an `Event` or a wrong id.
- **Locations:**
  - `src/ipc/session.rs:79-83`
  - `src/ipc/unix_server.rs:390-422` (`dispatch_and_forward`), 471-497 (`send_initial_state`), 508-540 (`sanitize_response_id`), tests 860-890 and 955
  - `src/server/command_executor.rs:129, 169-188`
  - `tests/ipc_integration.rs:86-99` (line 95)
  - `tests/cli_integration.rs:367-381` (line 381)
  - `src/server/command_lanes.rs` (test fakes)
- **Evidence:** `pub reply: oneshot::Sender<ServerMessage>` (session.rs:82). Because the executor could return any `ServerMessage` with any id, `unix_server` needs `sanitize_response_id`, which handles wrong variant, id mismatch, and a malformed id. `send_initial_state` must unwrap `Response { ok: true, result: Some(data) }` and otherwise log `"Ignoring malformed state-init response"` (lines 481-494). The executor already computes `Result<Value>` and wraps it only at 171-187.
- **Impact:** three runtime error paths and the synthetic `"state-init"` id exist only to defend against shapes the type system could exclude.
- **Recommendation:**
  1. In `dispatch.rs` (or `session.rs` if L04-27 has not landed), add `pub type CommandOutcome = Result<Option<Value>, ErrorPayload>;` and change `reply` to `oneshot::Sender<CommandOutcome>`. Keep the `id` field, because executor logs use it.
  2. `CommandExecutor` sends `Ok(Some(data))` or `Err(ErrorPayload::new(public_error_code(&e), e.to_string()))`.
  3. In `unix_server`, `dispatch_and_forward` builds `ServerMessage::success` / `failure(request_id, ...)` (L04-03). `send_initial_state` maps `Ok(Some(data))` to `ServerMessage::state_event(data)` (L04-12) and keeps the best-effort drop for everything else. Delete `sanitize_response_id` and its unit tests (`sanitize_response_id_requires_matching_request_id`, `sanitize_response_id_rejects_non_response_message`, and any test asserting `"response id mismatch"` or `"malformed command handler response"`). They test a state that becomes impossible. This also resolves L04-05.
  4. Update the fake executors: `tests/ipc_integration.rs:95`, `tests/cli_integration.rs:381`, the `command_lanes` tests, and `unix_server.rs:955`.
  5. This is an internal Rust API, not the wire, so the README does not change.
- **Technique:** Change port type / Replace Data Value with typed outcome.
- **Target paths:** `src/ipc/dispatch.rs`, `src/ipc/unix_server/handlers.rs`, `src/server/command_executor.rs`, `src/server/command_lanes.rs`, `tests/ipc_integration.rs`, `tests/cli_integration.rs`.
- **Effort:** M. **Risk:** medium. It touches server code and test fakes. Wire output is identical for valid executors.
- **Depends on:** L04-03, L04-12.
- **Verification:** `cargo test --lib ipc:: server::`. `cargo test --test ipc_integration --test cli_integration --test server_integration`. `grep -rn sanitize_response_id src` is empty afterwards.
- **Skills:** api-and-interface-design, refactoring-guru, rust-systems-contracts.
- **Verdict:** ADJUSTED. Confirmed. Added the dependency on L04-12 (`state_event`) and the exact names of the tests to delete.

### L04-06: The accept loop breaks on the first accept error. The daemon then exits 0 and systemd does not restart it

- **Severity:** medium. **Category:** error-handling (a bug, not a refactor).
- **Smell:** fail-stop on a transient error.
- **Locations:** `src/ipc/unix_server.rs:89-113`, `src/server/daemon.rs:121-135`, `src/service/systemd_user_service.rs:33-34`.
- **Evidence:** `Err(e) => { error!("IPC accept error: {e}"); break; }` (lines 100-103). `daemon.rs:121` awaits `ipc_server.run(...)`, logs `"IPC accept loop stopped"`, runs `shut_down`, and returns `0` (line 134). The comment there explicitly avoids a non-zero exit. The unit has `Restart=on-failure`. EMFILE, ENFILE, ECONNABORTED, ENOBUFS, and ENOMEM from `accept(2)` are transient. Any same-user process that holds connections up to RLIMIT_NOFILE (there is no cap, see L04-21) ends the daemon permanently, with a success exit code.
- **Impact:** loss of local availability.
- **Recommendation:** a separate bug-fix commit, test first.
  1. Extract `fn accept_error_is_transient(e: &io::Error) -> bool`. It is true for `ErrorKind::ConnectionAborted` and for `raw_os_error()` in `{libc::EMFILE, ENFILE, ENOBUFS, ENOMEM}`, or the numeric constants if `libc` is not already a dependency. Check `Cargo.toml` first. Unit-test the classification.
  2. On a transient error: `warn!` and back off for 100 ms. The backoff is `tokio::time::sleep`, raced inside the same `select!` against `shutdown.changed()` so shutdown stays responsive. Then continue.
  3. On a fatal error: change `run` to return `std::io::Result<()>`. In `daemon.rs`, map `Err` to a non-zero exit code (after the same `shut_down` tidy-up), so systemd restarts it. The shutdown-signal path still returns 0.
  4. Log lines use `tracing` only. Any new user-facing text goes through `t!`.
- **Technique:** Classify errors / introduce retry with backoff.
- **Target paths:** `src/ipc/unix_server/mod.rs` (or `unix_server.rs` before L04-07), `src/server/daemon.rs`.
- **Effort:** S. **Risk:** an intended behavior change. A wrong classification could busy-loop; the backoff bounds it.
- **Depends on:** none.
- **Verification:** the new unit test. `cargo test --test server_integration` (the signal shutdown still exits 0).
- **Skills:** security-and-hardening, code-review, rust-systems-contracts.
- **Verdict:** CONFIRMED.

### L04-07: The session handlers thread the same (subs, command_tx, writer) triple through five free functions, and the dispatch helper returns `Result<(), ()>`

- **Severity:** medium. **Category:** code-smell.
- **Smell:** Data Clumps / Long Parameter List. A behavior-selecting closure parameter.
- **Locations:** `src/ipc/unix_server.rs:116-194` (`run_session`, 78 lines), 315-337 (`handle_line`), 340-379 (`handle_command`), 390-422 (`dispatch_and_forward`), 427-468 (`handle_subscribe`, 5 params), 471-497 (`send_initial_state`).
- **Evidence:** the signatures were checked. `dispatch_and_forward(command_tx, writer, request_id, payload, on_reply) -> Result<(), ()>`. Its closure contract ("`None` drops the reply") is prose-only (lines 381-389). The 541 production lines mix bind policy, accept loop, session loop, writer, handlers, and sanitization.
- **Impact:** a new message type means another 4-5 parameter function. The responsibilities change for different reasons.
- **Recommendation** (each step a pure, buildable move):
  1. `git mv src/ipc/unix_server.rs src/ipc/unix_server/mod.rs`. `crate::ipc::unix_server::IpcServer` is unchanged.
  2. `unix_server/writer.rs`: `SessionWriter` with `send`, `send_error`, `reject`, `send_oversized_fallback`, and the `oversized_*` tests. Mark items `pub(super)`.
  3. `unix_server/connection.rs`: `run_session`, `forward_broadcast`, `log_frame_error`, and `SessionSubscriptions` (moved from session.rs, L04-27). Keep the `select!` cancellation-safety comment (lines 145-148) verbatim. Keep `SessionControl` and `STATE_INIT_REQUEST_ID` in `mod.rs` as `pub(super)`, or in `connection.rs`.
  4. `unix_server/handlers.rs`: `pub(super) struct SessionContext<'a> { subs: &'a mut SessionSubscriptions, command_tx: &'a mpsc::Sender<CommandDispatch>, writer: &'a SessionWriter }` with methods `handle_line(&mut self, &str)`, `handle_command`, `handle_subscribe`, and `send_initial_state`. `dispatch_and_forward` returns `Result<(), LaneClosed>`, where `struct LaneClosed;` is a unit struct. Keep the closure until L04-04 removes the need for it. Move the handler and sanitize tests with it.
  5. `mod.rs` keeps `IpcServer { bind, bind_with_registry, run }` and the integration-style tests (bind, accept, split frames).
  6. All tests stay in inline `#[cfg(test)] mod tests` blocks.
- **Technique:** Introduce Parameter Object -> Extract Class; Extract Module.
- **Target paths:** `src/ipc/unix_server/{mod,connection,handlers,writer}.rs`.
- **Effort:** M. **Risk:** low.
- **Depends on:** L04-02 (import path), L04-27 (`SessionSubscriptions` move; optional).
- **Verification:** `cargo test --lib ipc::unix_server` (including `command_split_around_a_broadcast_is_reassembled` and `oversized_unterminated_frame_drops_the_client`). `cargo test --test ipc_integration --test server_integration`.
- **Skills:** refactoring-guru, code-complete, code-perfection.
- **Verdict:** CONFIRMED.

### L04-08: Socket-file policy has two homes. `IpcServer::bind` re-implements checks that live in `socket_path`

- **Severity:** medium. **Category:** ddd-misplacement.
- **Smell:** Shotgun Surgery / Feature Envy (unix_server envies socket_path).
- **Locations:** `src/ipc/unix_server.rs:42-54` (`check_socket_path`), 61-81 (`bind_with_registry`); `src/ipc/socket_path.rs:58-61, 63-98, 144-168`; `src/server/daemon.rs:44-46, 71`.
- **Evidence:** the daemon runs `socket_path::prepare` (daemon.rs:44), which calls `ensure_private_socket_parent`, then `validate_socket_path`, then stale removal. Then `bind_with_registry` (unix_server.rs:69-75) runs `check_socket_path` (validate), `ensure_private_socket_parent`, `check_socket_path` again, `UnixListener::bind`, `ensure_socket_file`, and `fs::secure_permissions(0o600)`. Import styles are mixed: line 47 uses inline `crate::ipc::socket_path::validate_socket_path`, line 70 uses inline `crate::ipc::socket_path::ensure_private_socket_parent`, and line 18 has a `use` for `ensure_socket_file`.
- **Impact:** policy can drift. The transport file owns filesystem security rules.
- **Recommendation:**
  1. In `socket_path/policy.rs`, add `pub fn bind_private_listener(path: &Path) -> std::io::Result<tokio::net::UnixListener>`. Its body is exactly unix_server.rs:69-75, keeping both `check_socket_path` stages and their prefixes `"unsafe socket path"` and `"unsafe socket path after directory preparation"`, plus the TOCTOU comment from lines 66-68.
  2. Move `check_socket_path` there as a private function.
  3. `bind_with_registry` becomes `let listener = socket_path::bind_private_listener(path)?; Ok(Self { listener, hub, registry })`. Remove the now-unused `fs` and `ensure_socket_file` imports.
  4. Keep the `bind_rejects_*` tests calling `IpcServer::bind`, since they exercise the public path.
  5. Do not remove the double check.
- **Technique:** Move Function.
- **Target paths:** `src/ipc/socket_path/policy.rs`, `src/ipc/unix_server/mod.rs`.
- **Effort:** S. **Risk:** low. Error strings and order are preserved.
- **Depends on:** L04-09.
- **Verification:** `cargo test --lib ipc::unix_server ipc::socket_path`. `cargo test --test server_integration`.
- **Skills:** refactoring-guru, security-and-hardening.
- **Verdict:** CONFIRMED.

### L04-09: `socket_path.rs` mixes location resolution, path-safety policy, and daemon socket lifecycle. Lifecycle errors are pre-formatted Strings

- **Severity:** medium. **Category:** god-file.
- **Smell:** Divergent Change / Primitive Obsession (stringly-typed errors).
- **Locations:** `src/ipc/socket_path.rs`:
  - location: 10-43, 104-133, 307-313
  - policy: 45-102, 201-204
  - lifecycle: 135-199, 206-305
  - also `src/server/daemon.rs:44-46`
- **Evidence:** the three callers have disjoint needs:
  - `config/loader.rs:5` uses only `resolve_server_socket_path`.
  - `unix_client.rs:13-14` and `unix_server.rs:18,47,70` use only policy functions.
  - `daemon.rs:44,191` uses only `prepare` and `cleanup`.

  `prepare` returns `Result<(), String>` (line 144). Its doc (lines 139-143) admits the String is the log message. `daemon.rs:45` then wraps it in `ObsctlError::IpcConnectionFailed(message.clone())`.
- **Impact:** three reasons to change in one file. Callers cannot branch on the failure kind without string matching.
- **Recommendation:**
  1. `git mv src/ipc/socket_path.rs src/ipc/socket_path/mod.rs`.
  2. `location.rs`: `SocketPathValidationError` + `Display`, `default_socket_path`, `is_valid_runtime_dir`, `parse_server_socket_path`, `parse_optional_server_socket_path`, `resolve_server_socket_path`, and their tests (env/XDG/fallback/parse tests, roughly 319-442, 514-537, 554-655, 693-701). Keep the env-lock helper used by those tests inside this file's test module.
  3. `policy.rs`: `require_absolute` (`pub(super)`), `ensure_private_socket_parent`, `validate_socket_path`, `ensure_socket_file`, `socket_parent_is_private` (`pub(super)`), and their tests (around 444-512, 539-552, 657-691, 847-852).
  4. `lifecycle.rs`: `prepare`, `cleanup`, `try_remove_stale_socket`, `remove_socket_file_if_stale`, `SocketFileValidation`, `validate_socket_file_for_cleanup`, and the `stale_socket_check_*` / `cleanup_*` tests (around 703-845).
  5. `mod.rs`: `mod location; mod policy; mod lifecycle; pub use location::*; pub use policy::*; pub use lifecycle::{prepare, cleanup};`. Tests stay inline in each file.
  6. In a separate commit, add `pub enum SocketPrepareError { UnsafeParent { path: PathBuf, source: io::Error }, InvalidPath { path: PathBuf, source: io::Error }, Occupied(String) }`. Its `Display` must produce byte-identical text to lines 146-149 (`"Refusing to use socket path {}: {error}"`), 153-156 (`"Invalid socket path {}: {error}"`), and 164 (`"Socket path occupied by live server: {error}"`). `prepare` returns it. `daemon.rs:44-45` uses `let message = error.to_string();`. Keep `try_remove_stale_socket` returning `String`, or a typed error with identical `Display`, because the `stale_socket_check_*` tests compare strings.
- **Technique:** Extract Module x3; Replace Error Code with typed enum.
- **Target paths:** `src/ipc/socket_path/{mod,location,policy,lifecycle}.rs`, `src/server/daemon.rs`.
- **Effort:** M. **Risk:** low. The typed error must keep the exact text.
- **Depends on:** none.
- **Verification:** `cargo test --lib ipc::socket_path`. `cargo test --test server_integration --test config_compatibility`.
- **Skills:** refactoring-guru, code-complete, rust-systems-contracts, security-and-hardening.
- **Verdict:** CONFIRMED. Line ranges were rounded where test boundaries shift. The implementer should move tests by which function they call, not by line number.

### L04-12: `BroadcastHub::publish(topic, msg)` lets the topic argument disagree with `msg.topic`. State events are hand-built in two places

- **Severity:** medium. **Category:** api-contract.
- **Smell:** Duplicate Code / illegal state representable.
- **Locations:** `src/ipc/session.rs:36-50`; `src/server/state_store.rs:273-287`; `src/ipc/unix_server.rs:486-489`; `src/ipc/protocol.rs:348-373`.
- **Evidence:** the hub has `publish_log` and `publish_obs_event` but no `publish_state`. `state_store.rs:281-285` builds `ServerMessage::Event { topic: Topic::State, data }` and calls `hub.publish(Topic::State, msg)`, which states the topic twice. `unix_server.rs:486-489` builds the same event. `grep` shows `state_store.rs:285` is the only external `publish(` caller. On a serialization failure, `state_store` drops with a warn (lines 276-278), while `protocol::serialize_payload` emits a marker payload (see L04-13).
- **Impact:** a wrong topic argument silently routes to the wrong subscribers. There are two encoders of the state envelope.
- **Recommendation:**
  1. In `protocol/envelope.rs`, add `pub fn state_event(data: Value) -> Self { Self::Event { topic: Topic::State, data } }`.
  2. In `broadcast.rs` (or session.rs), add `pub fn publish_state(&self, data: Value) { self.publish(Topic::State, ServerMessage::state_event(data)) }`.
  3. Change `state_store.rs:281-285` to `hub.publish_state(data)` and `unix_server.rs:486-489` to `ServerMessage::state_event(data)`.
  4. Make `publish` private. ObsSnapshot serialization stays in `state_store`, because ipc may not import `obs::state`.
- **Technique:** Introduce intention-revealing method; Hide Method.
- **Target paths:** `src/ipc/protocol/envelope.rs`, `src/ipc/broadcast.rs`, `src/server/state_store.rs`, `src/ipc/unix_server/handlers.rs`.
- **Effort:** S. **Risk:** low.
- **Depends on:** L04-01.
- **Verification:** `cargo test --lib server::state_store ipc::`. `cargo test --test server_integration --test ipc_integration`.
- **Skills:** api-and-interface-design, refactoring-guru.
- **Verdict:** CONFIRMED.

### L04-15 (PLAUSIBLE): Each session subscribes to all three broadcast channels at connect time. Pre-subscribe backlog is replayed, and initial-state ordering is not enforced

- **Severity:** medium. **Category:** concurrency.
- **Smell:** temporal coupling / three near-identical select branches.
- **Locations:** `src/ipc/unix_server.rs:137-141, 172-188, 448-465, 470-497`; `src/ipc/session.rs:8, 57-75`.
- **Evidence:** `state_rx`, `events_rx`, and `logs_rx` are created at session start (lines 138-140) whether or not the client ever subscribes. Branches are gated by `if subs.contains(..)` (lines 172, 178, 184). A `tokio::broadcast` receiver buffers everything sent after its creation (capacity 64). So messages published between connect and subscribe are delivered after the subscribe ack: up to 64 old logs/events plus a `Lagged` warn. The initial snapshot is fetched through the command lane and sent from a spawned task (lines 411-419), while broadcasts are forwarded by the loop. A snapshot read at time T can therefore be written after a broadcast published after T. CLAUDE.md says the snapshot is pushed "before any change events"; the code does not enforce that. Not reproduced: current clients subscribe right after connect, which narrows the window.
- **Impact:** possible stale or reordered state on clients.
- **Recommendation** (a separate behavior-change commit, test first):
  1. Replace the eager receivers with `[Option<broadcast::Receiver<ServerMessage>>; 3]` indexed by `Topic`, filled by `hub.subscribe(topic)` in `handle_subscribe` when the topic is newly added. `SessionContext` (L04-07) needs `&BroadcastHub` for that.
  2. Use three branches of the form `res = recv_opt(&mut rxs[i]), if rxs[i].is_some()`, or one helper that is pending when the slot is `None`.
  3. For ordering, subscribe the state receiver before dispatching `GetSnapshot`. Then either route the initial snapshot through the session loop (await the reply in-loop and skip state broadcasts until it is written), or document in the README IPC section that clients must tolerate an older snapshot. The maintainer decides; record it in the README in the same commit.
- **Technique:** Replace eager initialization with lazy; Consolidate Duplicate Conditional Fragments.
- **Target paths:** `src/ipc/unix_server/{connection,handlers}.rs`, README IPC section.
- **Effort:** M. **Risk:** a behavior change. Clients lose pre-subscribe messages (none are known to rely on them).
- **Depends on:** L04-07.
- **Verification:** new test: connect, publish 5 logs through the hub, subscribe to logs, and assert none of the 5 arrive (use explicit readiness, not sleep). `cargo test --test server_integration --test ipc_integration --test tui_session`.
- **Skills:** code-review, rust-systems-contracts, performance-engineering.
- **Verdict:** CONFIRMED as PLAUSIBLE. The backlog half is certain from tokio broadcast semantics. The reorder half is not reproduced.

### L04-26: The architecture guards parse only `use` lines, do not cover ipc -> server/tui/cli, and duplicate about 200 lines of scanner helpers across two test files

- **Severity:** medium. **Category:** build-tooling.
- **Smell:** Duplicate Code (test tooling) / incomplete fitness function.
- **Locations:** `tests/architecture_boundaries.rs:53-285`; `tests/dependency_boundaries.rs:6-19, 97-361`.
- **Evidence:** `diff` of `architecture_boundaries.rs:72-280` against `dependency_boundaries.rs:116-356` shows the same `strip_comments` / `strip_cfg_test_modules` / `extract_imports` / `normalize_import` / `imports_*` helpers. The only difference is which matchers each file defines. CLAUDE.md says the guards miss fully qualified inline paths. No rule catches the L04-02 violation. `strip_cfg_test_modules` recognizes only `#[cfg(test)] ... mod tests {` (lines 159-190), which constrains every split in this lane.
- **Impact:** new boundary rules cost a copy-paste each. Scanner fixes must be made twice.
- **Recommendation:**
  1. Create `tests/support/source_scan.rs` with the shared helpers (`workspace_root`, `rust_files`, `production_source`, `strip_comments`, `strip_cfg_test_modules`, `matching_brace_end`, `extract_imports`, `normalize_import`, `imports_crate_module`, `imports_package_module`, `imports_*nested*`, `relative_path`, `disallowed_imports`).
  2. Include it in both files with the repo's existing pattern: `mod support { #[allow(dead_code)] pub mod source_scan; }` (as in `tests/server_integration.rs:6-9`), then `use support::source_scan::*;`. The reviewer's `#[path]` suggestion is replaced to match CLAUDE.md.
  3. Add `fn inline_paths(source: &str, prefixes: &[&str]) -> Vec<String>`. It scans the stripped production source for `crate::obs::`, `crate::server::`, `crate::tui::`, `crate::cli::`, and `obsctl_rs::{obs,server,...}::` tokens on non-`use` lines.
  4. Add these tests:
     - `ipc_does_not_reference_obs_inline`
     - `ipc_modules_do_not_import_server_tui_or_cli` (if not already added by L04-02)
     - `ipc_protocol_imports_only_domain_errors_and_support`. Files under `src/ipc/protocol/` may import only `serde`, `serde_json`, `std`, `time`, `tracing`, `super::*`, `crate::ipc::protocol::*`, `crate::domain::errors`, and `crate::support::{redaction, validation}`.
- **Technique:** Extract Module (test support); add fitness functions.
- **Target paths:** `tests/support/source_scan.rs`, `tests/architecture_boundaries.rs`, `tests/dependency_boundaries.rs`.
- **Effort:** M. **Risk:** low; test-only.
- **Depends on:** L04-02, L04-01 (protocol directory exists).
- **Verification:** `cargo test --test architecture_boundaries --test dependency_boundaries`. Temporarily add an inline `crate::server::daemon::run` reference in an `src/ipc` file to confirm the test fails, then revert.
- **Skills:** code-review-and-quality, rust-systems-contracts.
- **Verdict:** ADJUSTED. Confirmed. The include mechanism was changed to the repo's inline `mod support { pub mod ...; }` pattern, and the stripper constraint was documented.

### L04-05: Unreachable third check in `sanitize_response_id`

- **Severity:** low. **Category:** dead-code.
- **Smell:** Dead Code.
- **Locations:** `src/ipc/unix_server.rs:527-537`; reachability from 346-350, 29, 479.
- **Evidence:** branch 3 runs only when `id == request_id` (line 518). Every `request_id` is validated before dispatch (`handle_command` 346-350), or it is the constant `"state-init"` (lines 29, 479), which passes `validate_ipc_request_id`. So `validate_ipc_request_id(id).is_err()` cannot be true there.
- **Recommendation:**
  1. If L04-04 is scheduled, skip this; the function is deleted there.
  2. Otherwise, replace lines 527-536 with `debug_assert!(validate_ipc_request_id(id).is_ok());`.
- **Technique:** Remove Dead Code.
- **Target paths:** `src/ipc/unix_server.rs`.
- **Effort:** S. **Risk:** none. **Depends on:** none (superseded by L04-04).
- **Verification:** `cargo test --lib ipc::unix_server`.
- **Skills:** clean-code-guard.
- **Verdict:** CONFIRMED.

### L04-10: `validate_socket_path` runs up to four times on the prepare path

- **Severity:** low. **Category:** duplication.
- **Smell:** Duplicate Code (repeated guards).
- **Locations:** `src/ipc/socket_path.rs:144-168, 214-241, 252-280, 301-305, 87-91, 201-204`.
- **Evidence:** the calls on the prepare path are:
  1. `prepare` calls `ensure_private_socket_parent` (line 145), then `validate_socket_path` (line 152).
  2. `try_remove_stale_socket` calls `require_absolute` (218), `socket_parent_is_private` (220), `validate_socket_path` (224), then `validate_socket_file_for_cleanup` (225). That last function calls `validate_socket_path` and `ensure_socket_file` (lines 301-305).
  3. `remove_socket_file_if_stale` calls `validate_socket_file_for_cleanup` again (line 253).

  `SocketFileValidation`'s `Display` forwards the inner `io::Error` unchanged (lines 293-298). So dropping line 224 keeps the exact message for path errors.
- **Recommendation** (after L04-09):
  1. In `try_remove_stale_socket`, delete the `validate_socket_path(path).map_err(...)` at line 224. Line 225 produces the same message.
  2. Keep `require_absolute` and `socket_parent_is_private`. Their distinct messages are pinned by `stale_socket_check_rejects_relative_paths` and `..._unsafe_socket_parent`. Comment them as message-selection pre-checks.
  3. Keep the recheck inside `remove_socket_file_if_stale`, which is closest to the unlink.
- **Technique:** Consolidate Duplicate Conditional Fragments.
- **Target paths:** `src/ipc/socket_path/lifecycle.rs`.
- **Effort:** S. **Risk:** low. **Depends on:** L04-09.
- **Verification:** `cargo test --lib ipc::socket_path` (all `stale_socket_check_*` and `cleanup_*`).
- **Skills:** clean-code-guard, security-and-hardening.
- **Verdict:** CONFIRMED. The verifier proved the message is identical through `SocketFileValidation::fmt`.

### L04-11: Pass-through wrappers and over-wide visibility in the ipc API

- **Severity:** low. **Category:** dead-code.
- **Smell:** Middle Man / Speculative Generality.
- **Locations:** `src/ipc/socket_path.rs:100-102, 104-133`; `src/ipc/protocol.rs:824, 857-859`; `src/ipc/session.rs:65-75`; `src/ipc/unix_client.rs:113, 134-150`.
- **Evidence:**
  - `socket_path::ensure_socket_file` only forwards to `support::fs::ensure_socket_file`.
  - `parse_server_socket_path` and `parse_optional_server_socket_path` have no caller outside the file (grep).
  - `public_error_code` (line 857) forwards to the private `from_obsctl_error`.
  - `subscribe_state`, `subscribe_events`, and `subscribe_logs` forward to `subscribe(Topic)`. They are used at unix_server.rs:138-140 and state_store tests 733, 1174, 1404, 1444.
  - `next_request_id` is `pub` but used only inside `unix_client.rs` (grep).
  - The free function `send_command_within_timeout(&mut IpcClient, ..)` is used by `cli/client_commands.rs:15,51` and `tui/session.rs:7,33`.
- **Recommendation:**
  1. Make `next_request_id` private.
  2. Make `parse_server_socket_path` and `parse_optional_server_socket_path` private. Their tests are in the module.
  3. Add `impl From<&ObsctlError> for PublicErrorCode` (body = the current match). Keep `pub fn public_error_code(e: &ObsctlError) -> PublicErrorCode { e.into() }` as the stable entry, and delete `from_obsctl_error`.
  4. Add `IpcClient::send_command_with_timeout(&mut self, payload)`. Make the free function delegate, migrate the 2 callers, then delete the free function.
  5. Migrate the `subscribe_state/events/logs` callers to `subscribe(Topic::X)` and delete the three wrappers. If L04-15 lands first, `unix_server` no longer calls them.
  6. Keep `socket_path::ensure_socket_file`, because it keeps `support::fs` out of ipc callers. Add a one-line doc saying so.
- **Technique:** Remove Middle Man / Hide Method / Move Function.
- **Target paths:** `src/ipc/socket_path/location.rs`, `src/ipc/protocol/error_code.rs`, `src/ipc/broadcast.rs`, `src/ipc/unix_client.rs`, `src/cli/client_commands.rs`, `src/tui/session.rs`, `src/server/state_store.rs` (tests).
- **Effort:** S. **Risk:** low. **Depends on:** L04-01, L04-27.
- **Verification:** `cargo test --all-targets --all-features`. `cargo clippy --all-targets --all-features -- -D warnings` (dead_code catches missed callers).
- **Skills:** clean-code-guard, refactoring-guru.
- **Verdict:** CONFIRMED.

### L04-13: `serialize_payload` emits an undocumented `_serialization_error` object as event data

- **Severity:** low. **Category:** error-handling.
- **Smell:** fake success / speculative fallback.
- **Locations:** `src/ipc/protocol.rs:364-373` (callers 349-361).
- **Evidence:** on a `serde_json::to_value` error it returns `{"_serialization_error":true,"_payload":label,"_message":..}` as `data`. No client can decode that: `tui/event_applier.rs` reports `undecodable_log` / `undecodable_event`. It is not in the README. `state_store::broadcast` takes the opposite policy (drop + warn).
- **Recommendation** (a separate small behavior change):
  1. Pick one policy for all topics: drop + `tracing::warn!`.
  2. Implement it by making `ServerMessage::obs_event` and `log_event` return `Option<Self>`, with `BroadcastHub::publish_log` / `publish_obs_event` skipping on `None`.
  3. Do not use `expect`. These are not proven infallible types, and a daemon panic is worse.
- **Technique:** Replace fallback value with explicit drop.
- **Target paths:** `src/ipc/protocol/envelope.rs`, `src/ipc/broadcast.rs`.
- **Effort:** S. **Risk:** a behavior change only on a practically unreachable path. **Depends on:** L04-01.
- **Verification:** `cargo test --lib ipc::` (`obs_event_wire_json_covers_public_payload_variants` unchanged).
- **Skills:** clean-code-guard.
- **Verdict:** ADJUSTED. Removed the `expect` option, which would risk a daemon panic.

### L04-14: Topic -> payload decoding lives in the TUI instead of beside the encoders

- **Severity:** low (reviewer said medium). **Category:** api-contract.
- **Smell:** Feature Envy (`tui/event_applier` decodes protocol) / Primitive Obsession (a `Value` payload).
- **Locations:** `src/ipc/protocol.rs:342-361`; `src/tui/event_applier.rs:13-50`.
- **Evidence:** the encoders `obs_event` and `log_event` are in protocol. The decoders `from_value::<ObsSnapshot>`, `<LogEvent>`, and `<ObsEventPayload>` are in `event_applier.rs`. The state payload cannot be typed inside ipc, because `ObsSnapshot` is in `obs::state` and the guard forbids ipc from importing it.
- **Recommendation:**
  1. In `protocol/envelope.rs`, add `pub enum TopicEvent { State(Value), Obs(ObsEventPayload), Log(LogEvent) }` and `impl ServerMessage { pub fn into_topic_event(self) -> Option<Result<TopicEvent, serde_json::Error>> }`, returning `None` for `Response`.
  2. Make `tui/event_applier.rs` use it. It keeps the local `ObsSnapshot` decode of the `State(Value)` arm and keeps every `t!` key (`tui.events.undecodable_*`).
  3. Cross-lane, not in this lane: relocating `ObsSnapshot` into a neutral contract module belongs to the obs/domain lane.
- **Technique:** Move Function.
- **Target paths:** `src/ipc/protocol/envelope.rs`, `src/tui/event_applier.rs`.
- **Effort:** S. **Risk:** low; no wire change. **Depends on:** L04-01.
- **Verification:** `cargo test --lib tui::event_applier ipc::`. `cargo test --test tui_session --test tui_widget_rendering`.
- **Skills:** api-and-interface-design, refactoring-guru.
- **Verdict:** ADJUSTED. Severity lowered to low. Only one client (the TUI) decodes events; the CLI never subscribes, so "every new client re-implements" is speculative today. The state arm stays untyped.

### L04-16: `IpcClient::subscribe` takes `&[&str]`, validates into `Topic`, then converts back to strings

- **Severity:** low. **Category:** api-contract.
- **Smell:** Primitive Obsession.
- **Locations:** `src/ipc/unix_client.rs:288-327`; `src/tui/session.rs:18-21`; `tests/server_integration.rs` (subscribe call sites); `src/ipc/protocol.rs:867-873`.
- **Evidence:** `subscribe(&mut self, topics: &[&str])` normalizes to `Vec<Topic>` (lines 290-297), then maps back with `topic.as_str().to_string()` (lines 304-307).
- **Recommendation:**
  1. Add `pub async fn subscribe_topics(&mut self, topics: &[Topic]) -> Result<()>`. It still runs `normalize_subscribe_topics(topics.iter().map(|t| t.as_str()))` for dedupe, empty, and limit checks.
  2. Make `subscribe(&[&str])` delegate. Migrate `tui/session.rs` and the tests.
  3. Delete the `&str` variant. `TOPIC_*` stay for wire golden tests.
- **Technique:** Replace Primitive with typed parameter.
- **Target paths:** `src/ipc/unix_client.rs`, `src/tui/session.rs`, `tests/server_integration.rs`.
- **Effort:** S. **Risk:** low. **Depends on:** none.
- **Verification:** `cargo test --lib ipc::unix_client`. `cargo test --test server_integration --test tui_session`.
- **Skills:** api-and-interface-design.
- **Verdict:** CONFIRMED.

### L04-17: `ErrorPayload.code` is a raw String with a public `from_code` escape hatch

- **Severity:** low. **Category:** api-contract.
- **Smell:** Primitive Obsession.
- **Locations:** `src/ipc/protocol.rs:634-651, 861-865`; `src/cli/client_commands.rs:138-145`; `tests/cli_integration.rs:326`.
- **Evidence:** `pub struct ErrorPayload { pub code: String, pub message: String }`. `ErrorPayload::new` delegates to `from_code` (line 642), so `from_code` must exist. Its only external caller is `tests/cli_integration.rs:326`. `client_commands.rs:139-144` reads `e.code.as_str()` and maps it through `exit_code_for_public_error_code`, which falls back to 1.
- **Recommendation:**
  1. Keep `code: String` on the wire, because a newer daemon may send unknown codes.
  2. Add `pub fn public_code(&self) -> Option<PublicErrorCode> { PublicErrorCode::parse(&self.code) }` and `pub fn exit_code(&self) -> i32 { exit_code_for_public_error_code(&self.code) }`. Use the latter in `client_commands.rs`.
  3. Mark `from_code` `#[doc(hidden)]` with a comment ("forward-compat tests construct off-taxonomy codes"). It must stay `pub`, because `tests/` is an external crate. Alternatively, change the test to a struct literal and make `from_code` private.
- **Technique:** Add typed accessor / Encapsulate.
- **Target paths:** `src/ipc/protocol/error_code.rs`, `src/cli/client_commands.rs`, `tests/cli_integration.rs`.
- **Effort:** S. **Risk:** none. **Depends on:** L04-01.
- **Verification:** `cargo test --test cli_integration`. `cargo test --lib cli::client_commands`.
- **Skills:** api-and-interface-design.
- **Verdict:** ADJUSTED. Noted that `new` delegates to `from_code`, so it cannot simply be removed.

### L04-18: Wire-visible diagnostic strings are ad-hoc literals and stringly-typed errors

- **Severity:** low. **Category:** error-handling.
- **Smell:** Primitive Obsession (`Result<(), String>`) / Duplicate Code.
- **Locations:** `src/ipc/protocol.rs:382-391, 466-482`; `src/ipc/unix_server.rs:257, 363, 373, 491, 514, 523, 534`; `src/ipc/unix_client.rs:262, 338`.
- **Evidence:** `validate_bounded_token` returns `Result<(), String>` (line 466). `SubscribeTopicsError` exposes `as_protocol_error_message()` instead of `Display` (line 383). `format!("malformed response id: {error}")` appears twice (unix_client.rs:262, 338). Server messages such as `"response frame too large"`, `"command handler dropped"`, and `"command handler unavailable"` are inline. They cross the wire and are shown by the TUI (`tui/daemon.rs` `reply_error_with_code`).
- **Recommendation:**
  1. Add `pub enum TokenError { Empty { what: &'static str }, TooLong { what: &'static str }, Invalid { what: &'static str, source: ValidationError } }`. Its `Display` reproduces the current strings exactly. The `validate_*` functions return it, and callers use `.to_string()` where a `&str` was used. Check the actual `what` values and the `validate_no_control_or_whitespace` error type before typing it.
  2. Implement `Display` for `SubscribeTopicsError` with the identical strings. `as_protocol_error_message` returns `self.to_string()`. Migrate `unix_client.rs:293-295`, then delete it.
  3. In `unix_client`, extract `fn malformed_response_id(error: impl Display) -> ObsctlError` and use it at lines 262 and 338.
  4. Add unit tests that pin the text of `"response frame too large"` and `"command handler unavailable"`.
  5. These are protocol diagnostics, not UI text, so `t!` does not apply. Add one README sentence saying `error.message` is not localized.
- **Technique:** Replace String error with typed enum (identical `Display`); Extract Function.
- **Target paths:** `src/ipc/protocol/{token,topic}.rs`, `src/ipc/unix_client.rs`, `src/ipc/unix_server/writer.rs`, README.
- **Effort:** S. **Risk:** low. The texts must be byte-identical. **Depends on:** L04-01.
- **Verification:** `cargo test --lib ipc::`. `cargo test --test ipc_integration` (`raw_invalid_subscribe_returns_protocol_error_envelope` pins `"unknown topics"`).
- **Skills:** clean-code-guard, code-complete.
- **Verdict:** CONFIRMED.

### L04-19: `codec::encode` is public and bypasses the frame-size rule

- **Severity:** low. **Category:** api-contract.
- **Smell:** leaky API.
- **Locations:** `src/ipc/codec.rs:5-12, 31-46`; `tests/server_integration.rs:2743`; `src/ipc/unix_client.rs:413, 457, 485-501` (tests).
- **Evidence:** `pub fn encode` (line 7) has no size check. Production code uses only `encode_framed` (line 41, which calls `encode` internally). `encode` is otherwise used to craft raw frames in tests (`tests/server_integration.rs:2743` and the unix_client tests).
- **Recommendation:**
  1. Keep `MAX_IPC_LINE_BYTES` in protocol (`protocol/limits.rs`). It is a published wire limit imported by `tests/ipc_integration.rs:248` and doc-linked at `src/server/command_args.rs:63`. Moving it into codec and re-exporting it would make protocol depend on codec.
  2. Add a doc comment on `encode`: "raw encoding with no size check; production writers must use `encode_framed`". Or mark it `#[doc(hidden)]`. Do not rename it; `tests/server_integration.rs:2743` uses the name.
  3. Leave the decode trimming as is.
- **Technique:** Document / narrow API.
- **Target paths:** `src/ipc/codec.rs`.
- **Effort:** S. **Risk:** none. **Depends on:** none.
- **Verification:** `cargo test --lib ipc::codec`. `cargo doc --no-deps`.
- **Skills:** refactoring-guru, rust-systems-contracts.
- **Verdict:** ADJUSTED. Dropped the constant move (it would invert the protocol <- codec dependency and adds churn). Dropped the rename. Kept the doc/visibility step. Category changed from boundary-violation to api-contract.

### L04-20: Rejection semantics are inconsistent. Subscribe errors bypass `writer.reject`

- **Severity:** low. **Category:** api-contract.
- **Smell:** Duplicate Code / inconsistent error strategy.
- **Locations:** `src/ipc/unix_server.rs:321-327, 346-355, 439-446, 230-238`; `src/ipc/protocol.rs:393-403`.
- **Evidence:**
  - An undecodable frame gets `warn!` and `SessionControl::Close` with no response (lines 321-327).
  - An invalid id or command name gets an error response that echoes the invalid id, then a close (lines 346-355).
  - A subscribe topic error uses a hand-written `writer.send(&error.to_protocol_response(id)).await; return SessionControl::Close;` (lines 442-445), which duplicates `SessionWriter::reject` (lines 235-238).
- **Recommendation:**
  - Part a (refactor, now): replace lines 442-445 with `return writer.reject(id, PublicErrorCode::IpcProtocolError, &error.to_string()).await;`. This needs `Display` from L04-18; until then use `&error.as_protocol_error_message()`. Delete `SubscribeTopicsError::to_protocol_response` and its unit test `subscribe_topics_error_builds_protocol_response`, or rewrite that test against `reject`. Wire output is identical.
  - Part b (behavior, separate commit with a README "IPC Protocol" update and an integration test): decide whether malformed JSON should answer with an `IPC_PROTOCOL_ERROR` response (empty id) before closing, and whether an invalid id should be replaced by a placeholder rather than echoed.
- **Technique:** Consolidate Duplicate Code; Remove Method.
- **Target paths:** `src/ipc/unix_server/handlers.rs`, `src/ipc/protocol/topic.rs`.
- **Effort:** S. **Risk:** none for part a. Part b is a public contract change.
- **Depends on:** L04-18 (soft).
- **Verification:** `cargo test --lib ipc::unix_server` (`reject_empty_subscribe`, `reject_too_many_subscribe_topics`). `cargo test --test ipc_integration`.
- **Skills:** api-and-interface-design, code-review.
- **Verdict:** CONFIRMED.

### L04-21: Server-side hardening gaps: no peer-credential check, no connection cap, no idle timeout. Subscribe topics are allocated before the count check

- **Severity:** low. **Category:** security.
- **Smell:** missing defense in depth at a trust boundary.
- **Locations:** `src/ipc/unix_server.rs:89-113, 116-194, 75`; `src/ipc/protocol.rs:414-433`.
- **Evidence:**
  - Access control relies on socket mode 0600 (unix_server.rs:75) and a private parent dir (socket_path.rs:87-90). That is sound, but there is no `peer_cred()` uid check.
  - The accept loop spawns one task per connection with no limit (lines 95-98). `ClientRegistry` counts connections but never caps them.
  - There is no idle timeout.
  - `normalize_subscribe_topics` collects every topic into a `Vec<String>` (lines 419-422) before the `MAX_SUBSCRIBE_TOPICS` check (line 428). That allocation is bounded by the 64 KiB frame.
- **Recommendation:** ask the maintainer first. Each option is its own commit with a test, plus a README mention of any cap.
  1. Reject a peer when `stream.peer_cred()?.uid()` differs from the daemon's uid. Use the existing uid helper in `support::fs`; check its name first.
  2. Cap concurrent sessions (for example 64) with `ClientRegistry::count()` before spawning. Over the cap, close immediately.
  3. Optionally, add an idle timeout for sessions that have no subscriptions.
  4. In `normalize_subscribe_topics`, iterate with `.take(MAX_SUBSCRIBE_TOPICS + 1)` before collecting. `TooManyTopics.provided` then becomes at most limit+1. The only test checks `provided == limit + 1`, which still holds. The error text does not include `provided` (line 386), so the wire is unchanged.
- **Technique:** additive hardening.
- **Target paths:** `src/ipc/unix_server/{mod,connection}.rs`, `src/ipc/protocol/topic.rs`.
- **Effort:** M. **Risk:** a behavior change. **Depends on:** L04-06.
- **Verification:** new tests per option. `cargo test --test server_integration --test ipc_integration`.
- **Skills:** security-and-hardening, rust-systems-contracts.
- **Verdict:** CONFIRMED. The verifier noted that the `provided` field is not in the wire text.

### L04-22: Broadcasts are deep-cloned and re-serialized per session. Volume meters share the 64-slot events channel with discrete events

- **Severity:** low. **Category:** performance.
- **Smell:** repeated work in a hot path.
- **Locations:** `src/ipc/session.rs:8, 11-16, 36-42`; `src/ipc/unix_server.rs:205-223, 283-299`; `src/server/obs_event_adapter.rs:34`.
- **Evidence:** the `broadcast::Sender<ServerMessage>` receiver clones the message (including the `Value` tree) on each `recv`. `SessionWriter::send` then serializes it per session (line 208). `InputVolumeMeters` (obs_event_adapter.rs:34) goes onto `Topic::Events`, in the same capacity-64 channel as discrete events. A lagging client loses events, and only a server-side warn records it (lines 293-295). No measurement exists. Typically 1-2 clients are attached.
- **Recommendation:**
  1. Measure first, following performance-engineering. Count `Lagged` warnings and bytes/s with the TUI attached during a live stream.
  2. Only if the numbers warrant it, either (a) make the channel item `Arc<str>` pre-framed once in `BroadcastHub::publish`, with oversize handled once, or (b) give meters a separate internal channel under the same `events` topic.
- **Technique:** Pre-compute shared value.
- **Target paths:** `src/ipc/broadcast.rs`, `src/ipc/unix_server/connection.rs`.
- **Effort:** M. **Risk:** medium. **Depends on:** L04-27.
- **Verification:** before/after counters. `cargo test --test server_integration --test ipc_integration`.
- **Skills:** performance-engineering, rust-systems-contracts.
- **Verdict:** CONFIRMED (measure first).

### L04-23: The `_obsctl_error_variant_guard` in the protocol tests is redundant; the enum and table lists are maintained in parallel

- **Severity:** low. **Category:** duplication.
- **Smell:** Dead Code (redundant guard) / parallel lists.
- **Locations:** `src/ipc/protocol.rs:104-129, 149-292, 668-770, 824-848, 1107-1142, 1246-1271`.
- **Evidence:** `_obsctl_error_variant_guard` (line 1247) is an exhaustive match on `ObsctlError`. Production `from_obsctl_error` (lines 824-848) is already exhaustive with no wildcard, so a new `ObsctlError` variant already fails to compile in this file. `ServerCommand`/`COMMANDS` and `PublicErrorCode`/`ERROR_CODES` are kept aligned by their own guards and counts.
- **Recommendation:**
  1. Delete `_obsctl_error_variant_guard`. Keep the `OBSCTL_ERROR_VARIANT_COUNT` mapping table that CLAUDE.md names.
  2. Optional, only if maintainers accept macros: a `macro_rules!` that generates `ServerCommand` + `COMMANDS` + a count from one list. It is not recommended by default, because it costs greppability and the current guards work.
- **Technique:** Remove Dead Code.
- **Target paths:** `src/ipc/protocol/error_code.rs`.
- **Effort:** S. **Risk:** none. **Depends on:** L04-01.
- **Verification:** `cargo test --lib ipc::protocol`.
- **Skills:** clean-code-guard, refactoring-guru.
- **Verdict:** CONFIRMED.

### L04-24: Test smells: misplaced tests, a tautological OR assertion, fixed /tmp paths, sleep-forced races

- **Severity:** low. **Category:** test-smell.
- **Locations:** `src/ipc/protocol.rs:1697-1709, 1768-1776`; `src/ipc/unix_client.rs:572-584`; `src/ipc/unix_server.rs:592-625, 998, 1002`; `src/ipc/socket_path.rs:465-506`.
- **Evidence:**
  - `redacted_message_masks_json_like_secret_values` (line 1698) and `redacted_message_does_not_mask_unassociated_words` (line 1769) test `support::redaction` from inside the protocol tests.
  - `the_timeout_error_maps_to_the_ipc_exit_code` (unix_client.rs:573) tests protocol/domain mapping.
  - `bind_rejects_world_writable_parent` asserts `contains("unsafe socket path") || contains("unsafe socket path after directory preparation")` (lines 619-624). The second string contains the first, so the disjunct adds nothing.
  - `ensure_private_socket_parent_*` tests use fixed `/tmp/obsctl-{uid}-parent-test` / `-unsafe-ancestor-test` paths (lines 469, 488).
  - `command_split_around_a_broadcast_is_reassembled` uses two 50 ms sleeps (lines 998, 1002). CLAUDE.md discourages sleep-based synchronization.
- **Recommendation:**
  1. Move the two redaction tests to `src/support/redaction.rs` tests, deduplicating against existing ones.
  2. Move the timeout mapping test into `protocol/error_code.rs` tests.
  3. In `bind_rejects_world_writable_parent`, assert the exact stage message. The parent exists with mode 0o777, so the first check fires. Verify by running it, then assert `starts_with("unsafe socket path: ")`. Make `bind_rejects_symlink_parent` deterministic the same way.
  4. Replace the fixed paths with `tempfile::Builder::new().prefix("obsctl-").tempdir_in("/tmp")`. Set 0700 explicitly where a private parent is required.
  5. Replace the sleeps with a sync point: wait until the client has read the logs broadcast before writing the frame tail.
- **Technique:** Move tests to their owner; tighten assertions; use explicit synchronization.
- **Target paths:** `src/support/redaction.rs`, `src/ipc/protocol/error_code.rs`, `src/ipc/unix_server/mod.rs`, `src/ipc/socket_path/policy.rs`, `src/ipc/unix_client.rs`.
- **Effort:** S. **Risk:** low. **Depends on:** none (easier after L04-01/07/09).
- **Verification:** `cargo test --lib ipc:: support::redaction`. Repeat `cargo test --lib ipc::unix_server` several times.
- **Skills:** code-review-and-quality, clean-code-guard.
- **Verdict:** CONFIRMED.

### L04-25: Comments narrate history instead of current rationale

- **Severity:** low. **Category:** naming/comments.
- **Smell:** Comments (a changelog in comments).
- **Locations:** `src/ipc/unix_client.rs:66-71`; `src/ipc/socket_path.rs:139-143, 193-197`; `src/ipc/protocol.rs:62-74`; `src/ipc/codec.rs:117-122`.
- **Evidence:**
  - "The three helpers below used to take two adjacent `&'static str` parameters..." (unix_client.rs:68-71).
  - "...where it used to sit two hundred lines away..." (socket_path.rs:143).
- **Recommendation:** inside the move commits only, reduce each block to its present-tense invariant (for example, codec: "`read_until` is cancellation safe; `read_line` is not"). Keep the rationale and drop the narrative. Do not make a standalone comment-churn commit.
- **Technique:** Rewrite Comment.
- **Target paths:** as listed (post-split paths).
- **Effort:** S. **Risk:** none. **Depends on:** the move that touches each file.
- **Verification:** `cargo doc --no-deps`, `cargo fmt --check`.
- **Skills:** clean-code-guard, code-perfection.
- **Verdict:** CONFIRMED.

### L04-27: `ipc/session.rs` is misnamed and mixes three concepts: fan-out hub, inbound command port, per-session subscription set

- **Severity:** low. **Category:** naming / module structure.
- **Smell:** Divergent Change / misleading name. It collides with `tui::session`, and the real session loop is `unix_server::run_session`.
- **Locations:** `src/ipc/session.rs:8-76` (BroadcastHub), 78-119 (CommandDispatch, CommandLanes), 121-133 (SessionSubscriptions); `src/ipc/unix_server.rs:17, 137`.
- **Evidence:** the file contains no session logic. `SessionSubscriptions` is used only by `unix_server`. `BroadcastHub` is imported by `server/{log_relay,daemon,snapshot_refresh,command_lanes(test),command_executor,obs_supervisor,obs_event_adapter,state_store}.rs`, `tests/{cli,ipc,server}_integration.rs`. `CommandDispatch`/`CommandLanes` are imported by `server/command_lanes.rs`, `server/command_executor.rs`, `tests/cli_integration.rs:8`, and `tests/ipc_integration.rs:9`.
- **Recommendation:**
  1. Create `src/ipc/broadcast.rs` with `BROADCAST_CAPACITY`, `BroadcastHub` + `Default`, and the hub tests.
  2. Create `src/ipc/dispatch.rs` with `CommandDispatch`, `CommandLanes`, and the impls for `mpsc::Sender<CommandDispatch>` and `Arc<T>`.
  3. Move `SessionSubscriptions` to `src/ipc/unix_server/connection.rs` (or keep it in `unix_server.rs` before L04-07) as `pub(super)`.
  4. `src/ipc/session.rs` becomes `pub use super::broadcast::*; pub use super::dispatch::*;`. Register `pub mod broadcast; pub mod dispatch;` in `src/ipc/mod.rs`.
  5. In a follow-up commit, migrate all importers listed above and delete the shim and `pub mod session;`.
- **Technique:** Extract Module + Move Class with a shim.
- **Target paths:** `src/ipc/{broadcast,dispatch,session,mod}.rs`, `src/ipc/unix_server/connection.rs`, the importers.
- **Effort:** S. **Risk:** low. **Depends on:** none.
- **Verification:** `cargo test --all-targets --all-features`. clippy with `-D warnings`.
- **Skills:** refactoring-guru, api-and-interface-design.
- **Verdict:** CONFIRMED. The importer list was completed with `log_relay`, `obs_event_adapter`, and `tests/server_integration.rs`.

---

## 6. Strengths to preserve

- **Single-source vocabularies.** `COMMANDS`/`CommandSpec` drive `ServerCommand::name/parse/required_args/optional_args`. `ERROR_CODES` drives `as_str/exit_code/parse/ALL`. `Topic::ALL` drives `Topic::parse`. Each has round-trip and uniqueness tests (protocol.rs 149-323, 668-815, 885-904). Keep this pattern in every new file.
- **Cancellation-safe framing that caps while reading.** `FrameReader` owns the partial bytes across `select!` cancellation and limits each read with `take(budget)` (codec.rs 60-145). Tests cover endless input, split frames, and cancelled reads.
- **`encode_framed` is the single producer-side size check.** Oversized responses degrade to `IPC_PROTOCOL_ERROR` with the same id; oversized events are dropped (codec.rs 38-46, unix_server.rs 245-274).
- **Golden wire tests pin exact JSON** for requests, responses, all 15 error codes, every `ObsEventPayload` variant, logs, and the full state snapshot. They are what makes the pure-move split safe. Keep them inline in `protocol/mod.rs`.
- **Redaction happens at the boundary.** `LogEvent::new` and `ErrorPayload::from_code` redact before anything reaches the wire.
- **Per-connection command lanes.** The `CommandLanes` trait gives per-client ordering without global serialization (session.rs 85-119).
- **Socket hygiene.** Absolute, no-traversal, no-symlink, and private-parent validation. A double check around parent preparation. `chmod 0600` after bind. A liveness probe before unlinking a stale socket. A type-guarded unlink.
- **Client robustness.** A bounded skip budget, response-id validation, and a 30 s whole-exchange timeout tested with paused time.
- **No ipc production file imports `obs::*`.** The only `crate::obs::state` import (protocol.rs:909) is inside the inline test module. Keep it there (see L04-01).

---

## 7. Refuted findings appendix

None of the 27 reviewer findings was refuted outright. Adjustments already reflected above:

| ID | Change |
|---|---|
| L04-01 | Separate `wire_tests.rs` dropped: the guard strips only inline `#[cfg(test)] mod tests {`, so a separate file importing `obs::state` would fail `dependency_boundaries`. Golden tests stay inline in `protocol/mod.rs`. |
| L04-02 | Added the missed importer `tests/server_integration.rs:32`. |
| L04-04 | Added the dependency on L04-12 and named the tests to delete. |
| L04-13 | Removed the `expect(...)` option (daemon panic risk). |
| L04-14 | Severity lowered medium -> low (one decoding client today). |
| L04-17 | `from_code` cannot be removed: `ErrorPayload::new` delegates to it, and `tests/` needs it `pub`. |
| L04-19 | Dropped the move of `MAX_IPC_LINE_BYTES` into codec (would invert protocol <- codec, and it is a published limit) and the rename of `encode`. Kept the doc/visibility step only. |
| L04-26 | Test-support include changed from `#[path]` to the repo's inline `mod support { pub mod source_scan; }` pattern. |
