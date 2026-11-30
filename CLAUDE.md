# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings   # warnings are errors
cargo test --all-targets --all-features
cargo build --release                                      # binary: target/release/obsctl
```

Running specific tests:

```sh
cargo test --test cli_integration                  # one integration test file
cargo test --test server_integration name_of_test  # one test in that target
cargo test --lib volume::                          # unit tests in a module
cargo test -- --nocapture                          # show println!/tracing output
cargo test --test soak_daemon -- --ignored --test-threads=1 --nocapture   # flood, churn, capacity; not in the fast gate
cargo bench                                        # broadcast fan-out and TUI log pane
cargo bench --no-run                               # compile the benches only
```

There is no `rust-toolchain` pin; the crate is Rust **edition 2024** and expects a recent stable
toolchain (uses let-chains, `is_some_and`, etc.). No CI workflow runs tests — `release.yml` only
builds tagged releases, so the checks above are the only gate and must be run locally.

Tests never require a real OBS or a real daemon: `tests/support/fake_obs_server.rs` implements the
obs-websocket 5.x handshake over a random local port, and IPC tests bind sockets in `tempfile` dirs.
Shared helpers live in `tests/support/` and are pulled in per target with `mod support;` (which
compiles `tests/support/mod.rs`; a multi-file target such as `tests/server_integration/` needs
`#[path = "../support/mod.rs"]`), not via a shared crate. Each
`pub mod` there carries `#[allow(dead_code)]`, since a target rarely uses every helper. Daemon tests
start the daemon with `support::daemon::TestDaemon`, which builds it through the production
composition root `server::wiring::DaemonServices::build`; do not wire `CommandExecutor`,
`ObsSupervisor` or `StateStore` by hand. Client tests talk to `support::fake_ipc_daemon` instead of a hand-rolled server.

## Architecture

Contexts, their relationships, the layering and the deliberate error-variant reuse are recorded in
[`docs/adr/0001-context-map.md`](docs/adr/0001-context-map.md).

```
OBS Studio <── obs-websocket 5.x ──> obsctl server <── Unix socket IPC ──> obsctl tui
                                                    <── Unix socket IPC ──> obsctl CLI
```

**Hard rule: only `obsctl server` connects to OBS.** The CLI and TUI are thin IPC clients — they
never open a WebSocket, never auto-start the daemon, and get all state pushed to them. This is
enforced by tests, not convention (see *Enforced boundaries*).

Crate layout — package `obsctl-rs`, lib crate `obsctl_rs`, binary `obsctl`. `main.rs` → `lib::run()`
→ `cli::router::run()`, which is the single dispatch point for every mode.

| Module | Role |
|---|---|
| `cli` | `args` (clap derive), `router` (mode dispatch), `startup` (config path + load), `logging`, `exit`, `async_runtime`, `commands/*` (init, validate, server, tui, service), `setup_wizard`, `proxy` (`request` builds the payload, `transport` sends it, `report` prints the reply and maps the exit code) |
| `ipc` | Public wire contract: `protocol` (message enums, `PublicErrorCode`, `Topic`), `codec` (newline-framed JSON), `unix_server`/`unix_client`, `broadcast` (`BroadcastHub`), `dispatch` (`CommandDispatch`, `CommandLanes`), `client_registry`, `socket_path` |
| `server` | Daemon internals: `daemon` (startup/socket lifecycle), `wiring` (composition root: builds the object graph for `daemon` and tests), `commands` (IPC command → OBS request: executor, args, lanes), `state` (cached `ObsSnapshot`: store, projection, reducer, broadcasts), `shared` (`ObsLink`, `ConfigStore`, `ReconnectHandle`), `supervisor` (connect/reconnect loop, refresh, event pump and adapter, stats poller, `connection_params`, `reconnect_policy`) |
| `obs` | obs-websocket client: `connection`, `auth`, `client` (implementation — *restricted*) with `identify`/`transport`/`pending`, `events` (event decoding), `requests` (typed builders), `responses` (reply decoding; obs-websocket keys stay here), `queries` (request + decode, what the server calls), `protocol` |
| `snapshot` | The published language: `ObsSnapshot`, `SceneState`, `AudioState`, `ObsStats`, `ServerStatus`, shared by daemon and clients |
| `error` | The error kernel: `ObsctlError` and `Result`, shared by every context |
| `domain` | Pure logic: `aliases` (alias/shortcut resolution), `names`, `scene_profiles`, `volume` |
| `tui` | `app` (event loop), `gateway` (everything sent to the daemon; `gateway::session` subscribes to `state`/`events`/`logs`, `SessionForwarder`), `update` (applies `TuiAction`s), `event_applier` (`ServerMessage` → `TuiModel`), `action` (`TuiAction`), `palette` (the palette language: `command`, `parse`, `tokenizer`, `vocabulary`, `completion`), `model`, `widgets/*`, `theme`, `layout`, `anim`, `input` |
| `config` | `model`/`schema` (validation, env-var expansion), `scene_profile_edits` (catalog rules on `Config`), `ui` (palette prefix rules), `loader`, `writer`, `dump`, `backup` |
| `platform` | OS location policy: `paths` (config file, locale override directory), `socket_path` (default socket location, which socket paths are acceptable) |
| `support` | `validation` (token/env-var hardening), `redaction`, `fs` |
| `runtime` | `logger` (separate CLI vs server init), `shutdown` |
| `service` | systemd `--user` unit install/management; `hints` (the start/install commands obsctl suggests) |

### Two data paths

**Command (request/response):** CLI/TUI opens a short-lived connection → `ClientMessage::Command`
with a correlation `id` → `IpcServer` → `CommandDispatch` → `commands::CommandExecutor` (the wire name is
parsed into a `ServerCommand` via `ipc::protocol::COMMANDS`, then dispatched by an exhaustive
match) → `obs::requests` → `ServerMessage::Response` matched back by `id`.

**Event (push):** `ObsSupervisor` receives OBS events → `supervisor::event_pump`/`event_adapter` → `StateStore` mutates
the cached snapshot **and** rebroadcasts → `BroadcastHub` fans out per topic (`state`, `events`,
`logs`) → `TuiEventSession` → `event_applier` → `TuiModel` → redraw. Subscribing pushes an initial
snapshot before any change events; tests must account for it.

`ObsSnapshot` (in `snapshot`) is the shared state shape — it crosses the IPC boundary as the
`state` topic payload, so changing it is a wire-protocol change.

## Enforced boundaries

`tests/architecture_boundaries/` (`cargo test --test architecture_boundaries`) parses `src/` with `syn`
and fails the build on violations. It resolves `use` trees (groups, aliases, `self`/`super`) and inline
paths, including paths inside macro calls, to `crate::...` or dependency paths (`tokio::...`,
`std::fs::write`), and skips `#[cfg(test)]` items and the files they declare.

- `rules.rs` is the rule table R1-R22 from `review/2026-11-28-deep-review/00-PLAN.md` §2.2: per-module
  allow-lists (e.g. `ipc` may import only `error`, `domain`, `support`, `platform`, `snapshot`; the TUI
  never `obs` or `server`), deny-lists (e.g. no `tokio` in `domain`, `tokio_tungstenite` only in
  `obs/{client,connection,transport}.rs`, raw `std::fs` mutation only in the hardened helpers), and
  exempt files. Rows for modules that do not exist yet match nothing until the module appears.
- `known_violations.rs` is the ratchet: today's violations, each with the plan task that removes it.
  The top-level module graph and the file graph under `src/tui/` must stay acyclic (hard checks, no
  ratchet). The test fails on a violation that is not listed **and** on a listed one that no longer
  occurs.

PR policy: a PR that fixes a violation deletes its row; a PR that adds one is rejected (fix it, do not
list it); a pure file move re-keys its rows in the same commit with the original task id; a PR that
adds a module adds or extends its rule row.

Blind spots: names reached only through a glob import (`use x::*`), and paths assembled from
`macro_rules!` fragments (`$m::x`), are not resolved.

## Conventions

**Public contracts change as one unit.** Adding or changing an error variant, IPC command, or error
code means touching all of: `error::ObsctlError`, `ipc::protocol::PublicErrorCode`, the CLI
exit-code mapping in `cli::proxy::report`, the `--json` envelope, the README tables (Exit Codes /
IPC Error Codes / IPC Protocol), and integration tests — in the same change. `ObsctlError` and
`PublicErrorCode` each have an `OBSCTL_ERROR_VARIANT_COUNT` assertion (in the test modules of
`src/error.rs` and `src/ipc/protocol.rs`) that fails when a variant is added without
updating the mapping tables.

**Two exit-code mappings, deliberately.** Local failures (init, validate-config, server startup,
socket setup) use the local `ObsctlError` classification. Proxy commands that got a daemon response
use `PublicErrorCode::exit_code()` — that table is the stable daemon-reachable contract. Clap usage
errors (unknown flag, missing argument, out-of-range value, conflicting flags) also exit 2, before
either mapping runs. That collision is documented in the README Exit Codes section. Do not invent a
third code for it. `--force` is read only by `init`, and `--json` only by proxy commands; other
commands accept both flags and ignore them.

**Redaction at the boundary, not the presentation layer.** `redact_message` (keyed on
`authentication`/`password`/`token`/`auth`) runs in `ServerLog` (one string for the process log and
the `logs` topic), in the tracing sink (`RedactingWriter` on stderr and the log file), at
`LogEvent` / `ErrorPayload` construction, and in the CLI report for local errors that never crossed
IPC. It is idempotent; keep it that way. There is no JSON-value redactor: no sink logs a JSON
value, and redacting every `--json` result would change keys such as `password_env`.

**Untrusted input is validated in `support::validation`.** Env vars, target names, and paths go
through the token helpers (length caps, control-char rejection). `OBSCTL_CONFIG` and socket paths
additionally reject relative paths and symlinks and fall back to defaults rather than erroring.

**No user-facing string literals.** Every message shown to a user goes through `rust_i18n::t!`.
`locales/en.yml` is embedded at compile time as the fallback; `contrib/locales/uk.yml` ships as a
runtime override loaded from `<config_dir>/locales/<locale>.yml` by `localization::FileBackend`. Add
new keys to `locales/en.yml` and keep `localization::SUPPORTED_LOCALES` in sync.

**Test fixtures must come from the real server path.** Hand-written protocol fixtures have
documented APIs the daemon does not actually emit; assert against output produced by the server or
the fake OBS server. Daemon replies that client tests answer with live in
`tests/fixtures/ipc/responses/` and are recorded from the real daemon by the `golden_*` tests in
`tests/server_integration/golden_daemon_responses.rs`; after an intended reply change, re-record with
`OBSCTL_BLESS=1 cargo test --test server_integration golden` and review the diff. Likewise, fake servers expose explicit readiness/shutdown handles — do not add
sleep-based readiness to test helpers.

**Integration tests never touch the process environment.** No `std::env::set_var`/`remove_var` in
`tests/`: libtest runs tests on parallel threads. Env behavior is unit-tested through
`test_support::env` (unit tests only), which serializes writers.

**Broadcasting without mutating state is a false positive.** When an event should change state,
assert the changed snapshot content, not merely that a broadcast arrived.

TUI widgets are tested by rendering into Ratatui's `TestBackend` at fixed sizes and asserting on the
buffer text (`tests/tui_widget_rendering.rs`); every widget needs coverage for connected,
disconnected, empty, and error states, and the model supports an ASCII/no-icon mode
(`TuiModel::symbol`, `rich_ui`) that rendering must respect.

## Repo docs

`README.md` is the user-facing contract and is kept in sync with behavior — treat its tables as
normative. `MEMORY.md` holds one-line pattern / anti-pattern / learning notes carried over from an
earlier autonomous build loop and is the source of several conventions above.
