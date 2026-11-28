# obsctl-rs deep review: master implementation plan

- Date: 2026-11-28. Baseline: `main` at `89a1e92` (v0.9.1).
- Input: 12 verified lane reports in `lanes/`. Lane X1-architecture-ddd.md is the backbone. 319 confirmed findings, 0 whole findings refuted.
- Audience: implementing agents with no other context. Each task is meant to be one reviewable PR.
- Main goal: fewer code smells and a real file layout. That means no god types and no god files. Split them step by step, along real boundaries, with dependencies pointing inward (DDD).

## 0. How to use this plan

1. Start at **Wave 0**. Do not start a later wave's task until its `Depends` tasks are merged.
2. For each task, open the linked lane finding (`lanes/<file>.md`, search for `### <ID>`). The lane text has the exact line numbers, the items to move and the smell name. This plan gives the order, the destination (decided across lanes), the acceptance criteria and the checks.
3. Line numbers in lane files refer to `89a1e92`. They drift as tasks land. Find items by name, not by line.
4. Tick off the task in section 8 (finding index) and in your PR description. Quote the task ID in the commit subject body (`Refs: T-305`).
5. If a task is blocked or wrong, do not improvise a different layout. Add a note under the task, stop, and ask the owner.
6. **Implicit dependencies (critic addition).** Waves 0-2 name files by their `89a1e92` paths. Waves 4-8 name files by their post-Wave-3 paths (`server/commands/*`, `tui/gateway/*`, `tui/app/*`, `cli/proxy/*`, ...). So **Checkpoint W3 is an implicit dependency of every task in Waves 4-8**, even when its `Depends` line lists only task ids. A Wave 1 or Wave 2 task may start as soon as its own `Depends` are merged.
7. **Test filters.** `cargo test` takes one positional filter. Where a task lists several, they go after `--` (`cargo test --lib -- server:: tui::model`); libtest ORs them.

Standard gate **G** (run after every task; CLAUDE.md says these local checks are the only gate):

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
```

After T-001 lands, the boundary suite is `cargo test --test architecture_boundaries`. It is part of G through `--all-targets`. It is named in tasks that change module edges.

Test-list invariance check (required by every task that moves tests):

```sh
cargo test --all-targets --all-features -- --list 2>/dev/null | grep ': test$' | sed 's/.*:://' | sort > /tmp/after.txt
diff /tmp/before.txt /tmp/after.txt   # before.txt is the same command run on the parent commit
```

A moved test may change its module path. It must not disappear. Renames must be listed in the PR description.

---

## 1. Executive summary

### 1.1 State of the codebase

- One crate, about 23k production lines plus about 18k test lines, Rust edition 2024. The runtime design is sound: only the daemon talks to OBS. Clients are thin IPC subscribers. There are contract tables as data (`COMMANDS`, `ERROR_CODES`), a single state write path (`StateStore::commit`), and a genuine event anti-corruption layer (`obs/event_decoder.rs`).
- Ten refactor rounds (c516762 ... 1d71ff0) removed real duplication and fixed real bugs. But they split by **size inside technical folders**. They added no directory modules, no owning types for shared state or tasks, and no dependency rules beyond 3 use-only guards. Two god files grew back from feature work: `tui/model.rs` went from 1519 to 2948 lines, and `tui/actions.rs` from 672 to 1327 (X1 section 3).
- Production size of the big files: `tui/model.rs` 1703 prod lines (+1245 test), `server/command_executor.rs` 1054, `ipc/protocol.rs` 905 (+1174 test), `server/state_store.rs` 696 (+782 test), `cli/router.rs` 654 (+500 test), `widgets/audio.rs` 638, `widgets/chrome.rs` 578, `ipc/unix_server.rs` 541, `tui/daemon.rs` 537, `domain/parser.rs` about 525, `support/fs.rs` about 454.
- The top-level module graph is one strongly connected component: `{config, ipc, localization, obs, runtime, server}` (X1-01). Inside the TUI there are file-level cycles: `{completion, input, keymap, model, widgets/chrome, widgets/logs}` and `{actions, app}` (X1-14).

### 1.2 Top 10 problems (ranked by leverage)

1. **Guards cannot hold a target architecture.** There are 3 rules, the scanner is copied byte for byte into two files, and it misses inline paths, `super::`, aliases, grouped siblings and cycles (X1-22, L08-08/09/10). All of the following edges slipped through it. Fix this first.
2. **6-module dependency cycle** (X1-01). The back-edges are `ipc -> server::client_registry`, `config -> ipc::socket_path`, `localization <-> config::paths`, `obs -> config` (from_config), and `runtime -> config` (reconnect_policy).
3. **Reconnect leaks a whole OBS connection** each time. The old WebSocket, event pump, refresh worker and stats poller stay alive through a reference cycle, so events are applied K+1 times (L05-01 = X3-01 = X4-01). Also: one `accept()` error makes the daemon exit 0, so systemd does not restart it (L04-06 = X2-01 = X3-02 = X4-02). And finished lanes are never reaped (L05-02 = X2-02 = X3-03 = X4-03).
4. **`TuiModel` god type**: 1703 prod lines, about 30 fields, about 120 methods, 11 concerns. The scene-profile editor alone is about 540 lines (L01-01/02/03, X1-13).
5. **`CommandExecutor` god type**: 1054 prod lines and 23 handlers over 7 contexts. Config-file read-modify-write is written 3 times, and the scene-profile rules live inside IPC handler closures (X1-10, L05-03/04/07).
6. **The OBS anti-corruption layer covers events only.** obs-websocket response keys (`outputActive`, `sceneName`, `inputVolumeMul` ...) are parsed in 4 server files (X1-09, L06-03, L05-09). The published state language `ObsSnapshot` lives in `obs::state`, and it embeds OBS parsing (X1-07, L06-10).
7. **Scene-profile rules are duplicated, and the copies already disagree.** The name-equality rule is written 3 times. The hidden count is computed two ways, so the TUI shows "2 hidden" while the daemon says `hidden: 1` (X1-11, L01-04/05, L06-11). Scene row numbers resolve against all scenes, but the TUI numbers only the visible ones, so the wrong scene goes live (L06-01).
8. **TUI control layer is sliced by technical role.** Each scene-profile feature touched 10-11 files. `dispatch()` is a 238-line match over a flat 56-variant enum. Daemon round-trips are awaited inside the UI loop, which can freeze it for up to 30 s (L02-01/02/05).
9. **Two uncoordinated writers of the config file**, the TUI theme save and the daemon edits, run in different processes. That allows lost updates (X1-18, L07-29, L02-12, X4-10).
10. **Shared daemon state is a data clump.** `Arc<Mutex<Config>>`, `Arc<Mutex<Option<ObsClient>>>` and `Arc<AtomicBool>` are wired by hand 8 times, with the lock order kept only in a comment. Tests copy the daemon composition 7 times and diverge from it (X1-17, L05-06, X4-09, L08-01).

### 1.3 Overall direction

- Stay a **modular monolith in one crate**. A Cargo workspace is rejected for now (X1 section 4.6); the revisit triggers are in section 7.
- **Layering, inner to outer:** `error` / `platform` / `support` -> `domain` -> `snapshot` -> adapters (`obs` ACL, `ipc` transport + published language, `config`, `localization`, `service`, `runtime`) -> application (`server`) -> presentation (`cli`, `tui`). Dependencies point inward only. A syn-based guard with a shrinking `KNOWN_VIOLATIONS` ratchet enforces this.
- **Bounded contexts become visible inside the layers.** Group code by context in directory modules (`server/commands/scene_profiles.rs`, `tui/model/scene_profile/`, `tui/update/scene_profile.rs`, `domain/scene_profiles.rs`). Do not big-bang into vertical slices.
- **Owning types replace raw primitives**: `ConnectionScope`, `ObsLink`, `ConfigStore`, `SupervisorStatus`, `UiMode`, `StatusLine`, `Appearance`, `VolumePercent`.
- **Sequence:** guards and characterization, then correctness bugs, then cycle breakers, then god-file splits (pure moves behind `pub use` facades, one god file per PR), then DDD ownership moves, then smells and UX, then security, then performance (measure first). Public contract changes come last, each as one unit (CLAUDE.md).

### 1.4 Numbers

| Wave | Theme | Tasks |
|---|---|---|
| 0 | Guardrails, characterization, test infrastructure | 18 |
| 1 | Correctness and availability bugs | 13 |
| 2 | Break the top-level cycle | 9 |
| 3 | Split god files along boundaries | 41 |
| 4 | DDD ownership moves | 15 |
| 5 | Smell cleanup and UX fixes | 21 |
| 6 | Security hardening | 15 |
| 7 | Performance (measure first) | 12 |
| 8 | Public contract changes (owner sign-off) | 8 |
| | **Total** | **152** |

---

## 2. Target architecture

### 2.1 Context map (from code; strategic DDD)

| Context | Subdomain class | Code today | Target home |
|---|---|---|---|
| Scene control (scenes, program scene, aliases, shortcuts, row numbers) | core | `domain/aliases.rs`, `domain/names.rs`, executor `cmd_set_scene`, TUI scenes panel | `domain/{aliases,names}.rs`, `server/commands/obs_control.rs`, `tui/update/navigation.rs` |
| Audio control (inputs, mute, volume, meters) | core | `domain/volume.rs`, executor audio handlers, TUI audio panel | `domain/volume.rs` (`VolumePercent`), `server/commands/obs_control.rs`, `tui/update/audio.rs`, `tui/widgets/audio/` |
| Scene profiles (obsctl-specific visibility sets) | core | smeared over about 25 files | `domain/scene_profiles.rs` (pure rules), `config/scene_profile_edits.rs` (aggregate ops), `server/commands/scene_profiles.rs`, `tui/model/scene_profile/`, `tui/update/scene_profile.rs`, `tui/gateway/scene_profiles.rs`, `ipc/protocol/replies.rs` |
| Outputs and telemetry (stream, record, stats, bitrate) | supporting | executor, `stats_poller.rs`, `obs/state.rs::ObsStats::from_response` | `obs/responses/stats.rs`, `server/supervisor/stats_poller.rs`, `tui/stream_health.rs` |
| OBS selections (profiles, scene collections) | supporting | executor | `server/commands/obs_control.rs` |
| Configuration (file format shared with Crystal obsctl) | supporting, **shared kernel** | `config/*` | `config/*` + `config/store.rs` (locked writes) |
| Daemon IPC (Open Host Service + Published Language) | supporting | `ipc/*`, `obs/state.rs` | `ipc/*`, `snapshot/` |
| OBS link (supervisor, refresh, reconnect) | supporting | `server/{obs_supervisor,snapshot_refresh,stats_poller}.rs` | `server/supervisor/` |
| obs-websocket (external system) | generic, behind **ACL** | `obs/*` (events only) | `obs/*` incl. `obs/responses/`, `obs/queries.rs` |
| Service management (systemd) | generic | `service/*` | `service/*` |
| Localization | generic | `localization.rs` | unchanged, deps `support` + `platform` |

Relationships, named:
- `server -> obs`: **Anti-Corruption Layer**. Today it leaks on responses (X1-09). After T-314 it covers both events and responses.
- `cli`/`tui -> server`: **Open Host Service** through `ipc::protocol` plus the **Published Language** `snapshot::ObsSnapshot`. The clients are conformists.
- Daemon and TUI share the config file schema. This is a **shared kernel** with two writers today (X1-18). After T-407 all writes take a cross-process lock. After T-802 (gated) the daemon is the only writer.
- `ObsctlError` is the crate-wide **shared kernel** error. It moves to `src/error.rs` (T-401). The per-context split is gated (T-803).
- `tui/event_applier.rs` is the TUI-side ACL: wire DTO -> `TuiModel`.

### 2.2 Layers and allowed dependency directions

```
 presentation   cli (composition root; may import server, tui::app)      tui (thin IPC client; never obs, never server)
 (outer)         |                                                         |
                 v                                                         v (via ipc + snapshot only)
 application    server  (daemon use cases; anything except cli/tui)
                 |
                 v
 adapters       obs (ACL)   ipc (OHS + transport)   config (shared kernel)   service   runtime   localization
                 |            |                       |                        |         |          |
                 v            v                       |                        |         |          |
 published      snapshot  (ObsSnapshot & co, wire contract; obs uses snapshot::stats only)
 language        |                                    |
                 v                                    v
 core           domain  (names, aliases, scene_profiles, volume; pure)
                 |
                 v
 kernel/leaf    error        platform (-> support)        support (leaf)

 Arrows = "may import". Each layer may also import anything below it that the rule table allows:
 tui -> {ipc::protocol/unix_client/codec, snapshot, config, domain, localization, service::hints, platform, support, error}
 ipc -> {snapshot, domain, platform, support, error}     config -> {localization, domain, platform, support, error}
```

Allowed imports. A module may import itself plus the listed modules. The rule table in T-002 encodes exactly this; `R#` ids are used in tasks.

| Rule | Module | May import (crate-internal) | Notes |
|---|---|---|---|
| R1 | `support` | none | generic leaf |
| R2 | `platform` | `support` | obsctl location policy on this OS (reads fs) |
| R3 | `error` | none | `thiserror` only |
| R4 | `domain` | `error`, `support::validation` | no `tokio`, `ratatui`, `crossterm`, `tokio_tungstenite`, `serde_json` |
| R5 | `snapshot` | `domain` | `serde`, `time` only; wire contract |
| R6 | `localization` | `support`, `platform` | |
| R7 | `ipc` | `error`, `domain`, `support`, `platform`, `snapshot` | never `obs`, `server`, `config`, `tui`, `cli`, `service` |
| R8 | `obs` | `error`, `domain`, `support`, `snapshot` (only `snapshot::stats`) | never `config`, `ipc`, `server`, `tui`, `cli` |
| R9 | `config` | `error`, `domain`, `support`, `platform`, `localization` | never `ipc`, `server`, `tui`, `cli`, `obs` |
| R10 | `runtime` | `support`, `platform` | |
| R11 | `service` | `error`, `support`, `platform` | |
| R12 | `server` | everything except `tui`, `cli` | internal rules R19, R20 |
| R13 | `tui` | `error`, `domain`, `snapshot`, `ipc::{protocol, unix_client, codec}`, `config`, `localization`, `support`, `platform`, `service::hints` | never `obs`, `server` |
| R14 | `cli` | everything except `obs` | only `cli/router.rs` and `cli/commands/*` may import `server`, `tui::app`, `service::installer` |
| R15 | `tui/model/**` | not `tui::{widgets, input, keymap, mouse, render, update, actions, app, gateway, daemon, session, hitboxes}`, not `ipc::unix_client`, `tokio`, `crossterm` | may import `tui::{theme, appearance, anim, series, palette}` (palette is pure) |
| R16 | `tui/widgets/**` | not `tui::{update, actions, app, input, mouse, gateway, daemon, session, hitboxes}` | widgets read the model |
| R17 | `tui/widgets/chrome/**`, `tui/appearance.rs`, `tui/color.rs` | not `tui::model` | presentation vocabulary stays model-free |
| R18 | TUI control layering | `tui/{action.rs, keymap.rs, input/**}` not `tui::{update, gateway, app}`; `tui/update/**` not `crossterm`, not `ratatui::Frame`; `tui/gateway/**` not `tui::{widgets, input, update, app}`; `tui/palette/**` not `tui::model`; nothing under `tui/` imports `tui::app` except `tui/mod.rs` | L02-24 |
| R19 | server internals | `server/state/{projection,reducer,refresh_model,metrics}.rs`: no `tokio`, no `ObsClient`/`ObsSession`; may import `obs::events::ObsEvent`, `snapshot` | L05-23 |
| R20 | server vs obs ACL | `src/server/**` must not import `obs::protocol`, `obs::validation`, `obs::responses::*` internals. Only `server/{daemon.rs, wiring.rs}`, `server/supervisor/**` and `server/commands/**` may import `obs::client` | X1-09 step 6, X4 allow-list |
| R21 | graph | top-level module graph acyclic (Tarjan). After T-321, the file graph inside `src/tui` is acyclic | X1-22, X1-01 |
| R22 | security rows (X2-23) | `tokio_tungstenite` only in `src/obs/{client,connection,transport}.rs`; raw `std::fs` mutation (`write`, `remove_file`, `create_dir*`, `set_permissions`, `OpenOptions`) only in `src/support/fs/**`, `src/ipc/socket_path/**`, `src/config/{writer,store,backup}.rs`, plus a listed allow-list | starts as ratchet |

### 2.3 Target `src/` tree

`[T-xxx]` = the task that creates the item. Everything not listed stays where it is.

```
src/
  lib.rs                       crate root, rust_i18n::i18n!; module visibility narrowed in [T-415]
  main.rs
  error.rs                     [T-401] ObsctlError (verbatim), exit_code(), Result<T>, variant-count guard
  platform/                    [T-202,T-203] where obsctl lives on this OS. Deps: support
    mod.rs
    paths.rs                   default_config_path, config_path (env override), locales_dir
    socket_path.rs             SocketPathValidationError, default_socket_path, is_valid_runtime_dir, require_absolute,
                               validate_socket_path, parse_server_socket_path, parse_optional_server_socket_path,
                               resolve_server_socket_path
  support/                     generic leaf
    mod.rs
    fs/                        [T-353] facade keeps every current `support::fs::X` path
      mod.rs                   re-exports
      path.rs                  symlink / traversal / regular-file / socket predicates
      private_dir.rs           is_private_dir_metadata, ensure_private_dir(_created), secure_permissions
      atomic.rs                TempFile, create_secure_temp_file_in, write_atomic_*, write_private_file_atomic,
                               remove_with_type_guard, read_file_no_follow, open_append_private_no_follow
      executable.rs            InsecureExecutable, check_executable_permissions
    process.rs                 [T-353] current_uid
    redaction.rs               (+ strip_control_chars [T-611])
    validation.rs              generic token / env-name / path-token checks only
  test_support/                [T-013] #[cfg(test)] pub(crate): env lock + env helpers, fs permission helper
  domain/                      pure core rules. Deps: error, support::validation
    mod.rs
    names.rs                   ResourceKind, checked_name, normalized_name, checked_target [T-315]
    aliases.rs                 AliasEntry { .., hidden } [T-104], resolve (wrappers removed [T-406])
    scene_profiles.rs          SceneVisibility, MAX_HIDDEN_SCENES_PER_PROFILE, same_profile_name,
                               count_scenes_hidden, stale_entries [T-316]; MAX_SCENE_PROFILES [T-606]
    volume.rs                  curve + VolumePercent value object + stepped_percent [T-405]
    errors.rs, result.rs       shims -> crate::error [T-401], deleted [T-415]
  snapshot/                    [T-403] Published Language of the `state` topic (wire contract). Deps: domain
    mod.rs                     ObsSnapshot + Default
    scenes.rs                  SceneState, SceneProfileState
    audio.rs                   AudioState (+ set_level, set_level_with_db, clear_level)
    stats.rs                   ObsStats (struct only)
    server_status.rs           ServerStatus
  obs/                         ACL for obs-websocket 5.x; used by server only
    mod.rs
    protocol.rs                wire frames (dead items removed [T-501])
    auth.rs
    identify.rs                [T-313] ES_* mask, EVENT_SUBSCRIPTIONS, read_hello, build_identify, await_identified
    transport.rs               [T-313] WsSink, WsStream, decode_frame, read_ws_message, encode_request
    pending.rs                 [T-313] PendingRequests
    client.rs                  ObsClient, ObsSession (+ client-task AbortHandle [T-101]), handshake(), run_client_task
    connection.rs              ObsConnectionParams (redacting Debug) + connect (bounded WebSocketConfig [T-603])
    requests.rs                typed request builders
    events/                    [T-312]
      mod.rs                   ObsEvent (Other removed)
      decode.rs                EventPayload, translate_event (was event_decoder.rs) + decoder tests from client.rs
    responses/                 [T-314] pure decoders: serde_json::Value -> typed values
      mod.rs                   scene_list, current_program_scene, input_names, named_listing, output_status,
                               input_mute, input_volume
      names.rs                 extract_resource_names, extract_string_array (from validation.rs)
      stats.rs                 decode_stats (was ObsStats::from_response)
    queries.rs                 [T-314] async typed reads on &ObsClient (request + decode)
    validation.rs              remaining helpers (delete if empty)
  ipc/                         transport + Open Host Service. Deps: error, domain, support, platform, snapshot
    mod.rs
    protocol/                  [T-301] facade; every `ipc::protocol::X` path stays valid
      mod.rs                   mod decls + pub use + inline #[cfg(test)] mod tests (cross-type golden wire tests)
      limits.rs                MAX_IPC_LINE_BYTES, MAX_IPC_REQUEST_ID_BYTES, MAX_COMMAND_NAME_BYTES,
                               MAX_SUBSCRIBE_TOPICS; pub use domain::scene_profiles::MAX_HIDDEN_SCENES_PER_PROFILE
      envelope.rs              ClientMessage, ServerMessage (+ obs_event, log_event, state_event, success, failure
                               [T-408]), serialize_payload (private)
      command.rs               CommandPayload, RENAME_FROM, ServerCommand, CommandSpec, COMMANDS
      topic.rs                 TOPIC_*, Topic, SubscribeTopicsError, normalize_subscribe_topics
      token.rs                 validate_ipc_request_id, validate_command_name, validate_bounded_token (private)
      events.rs                InputMeterLevel, ObsEventPayload, LogLevel, LogEvent
      replies.rs               DumpConfigResult, scene-profile result DTOs, + typed reply DTOs [T-409]
      error_code.rs            ErrorPayload, ErrorCodeSpec, ERROR_CODES, PublicErrorCode, public_error_code,
                               exit_code_for_public_error_code (only protocol file importing crate::error)
    codec.rs                   framing (encode doc/visibility [T-412])
    broadcast.rs               [T-302] BroadcastHub, BROADCAST_CAPACITY (+ encode-once frames [T-702])
    dispatch.rs                [T-302] CommandDispatch, CommandLanes (+ CommandOutcome [T-410])
    client_registry.rs         [T-201] ClientRegistry, ClientGuard
    unix_client.rs             single file (cohesive)
    unix_server/               [T-304]
      mod.rs                   IpcServer { bind, bind_with_registry, run }, accept loop, STATE_INIT_REQUEST_ID
      connection.rs            run_session, forward_broadcast, log_frame_error, SessionSubscriptions
      handlers.rs              SessionContext + handle_line / handle_command / handle_subscribe /
                               send_initial_state / dispatch_and_forward
      writer.rs                SessionWriter
    socket_path/               [T-303]
      mod.rs                   pub use crate::platform::socket_path::*; pub use policy/lifecycle items
      policy.rs                ensure_private_socket_parent, ensure_socket_file (from support::fs),
                               socket_parent_is_private, check_socket_path, bind_private_listener
      lifecycle.rs             prepare, cleanup, try_remove_stale_socket, remove_socket_file_if_stale,
                               SocketFileValidation, SocketPrepareError (typed), InstanceLock [T-607]
  config/                      persisted configuration (shared kernel). Deps: error, domain, support, platform, localization
    mod.rs
    model.rs                   Config aggregate + sections
    scene_profile_edits.rs     [T-402] impl Config { find / position / activate / clear / save / delete scene profile }
    schema.rs                  validate() orchestration + rules
    socket.rs                  [T-204] resolve_configured_socket_path (breaks schema <-> loader)
    secrets.rs                 [T-206] PasswordConfigError, resolve_connection_password
    ui.rs                      [T-404] PALETTE_PREFIXES, DEFAULT_PALETTE_PREFIX, is_supported_palette_prefix,
                               palette_prefix_or_default
    loader.rs                  load*, LoadedRuntime, load_runtime
    writer.rs                  write_atomic, write_default
    store.rs                   [T-407] edit_config_file(path, f): flock on <path>.lock + read-modify-write
    backup.rs                  [T-354] write_backup
    dump.rs                    ObsResources + merge policy only (pure)
    paths.rs                   shim -> platform::paths [T-202], deleted [T-415]
  localization.rs              deps: support, platform
  runtime/
    logger.rs                  init_server / init_cli, redacting writer [T-601], TTY-aware ANSI [T-517]
    shutdown.rs                channel, install_signal_handler, wait_for_shutdown_signal [T-107]
  service/
    installer.rs
    systemd_user_service.rs    ServiceInstaller glue
    unit_file.rs               [T-608] unit_file_content, quote_exec_path
    systemctl.rs               [T-608] CommandRunner, CommandOutput [T-112], SystemctlRunner
    hints.rs                   [T-208] SYSTEMCTL_ENABLE_HINT and the other daemon-start hint lines
  server/                      application layer (daemon). Deps: everything except tui, cli
    mod.rs                     module list + temporary shims (state_store, command_executor, command_lanes,
                               obs_supervisor, client_registry), removed [T-415]
    daemon.rs                  process lifecycle only: resolve config, prepare socket, bind, build, run, shut down
    wiring.rs                  [T-003] DaemonInputs, DaemonServices::build (composition root; tests use it too)
    options.rs                 ServerOptions { config_path } [T-208]
    log_relay.rs               ServerLog + `targets` wire constants [T-411]
    shared/                    [T-306..T-308] owning types for cross-task state
      mod.rs
      obs_link.rs              ObsLink { install, clear, require, set_reconnecting, is_reconnecting }
      config_store.rs          ConfigStore { config, path, file_lock }: edit / reload / install (lock order inside)
      supervisor_link.rs       SupervisorStatus (phase) + ReconnectHandle (coalescing)
    state/                     [T-305]
      mod.rs                   StateStore (lock, generation fence, commit, readers, writers)
      projection.rs            ConfigProjection, apply_scene_config, apply_audio_config, alias_entries
      reducer.rs               apply_to_snapshot, mutate_snapshot, set_if_changed, per-event fns (pure)
      refresh_model.rs         ObsVersions, Listing, RawInputState, OutputFlags, RefreshedObsState, build_snapshot
      metrics.rs               PolledMetrics
    commands/                  [T-311] CommandExecutor = thin router with the exhaustive ServerCommand match
      mod.rs                   struct, new, serve, handle
      args.rs                  was command_args.rs (unchanged)
      lanes.rs                 was command_lanes.rs (reaps finished lanes [T-103])
      reply.rs                 serialize_result, warning_messages, log_config_warnings
      daemon_control.rs        ping, server_status, obs_status, get_snapshot, reconnect_obs, shutdown_server
      obs_control.rs           set_scene, set_profile, set_scene_collection, mute/unmute/toggle, set_volume,
                               toggle_stream, toggle_record (split per context if > 300 prod lines)
      config_admin.rs          validate_config, reload_config, dump_config (+ DumpReloadOutcome)
      scene_profiles.rs        set / clear / save / delete / list as thin calls into Config methods
    supervisor/                [T-205,T-207,T-309]
      mod.rs                   ObsSupervisor: run, connect_once, serve, wait_*, stop_supervising
      outcomes.rs              SupervisionEnd, ConnectOutcome, DisconnectReason, ConnectedSession
      connection_scope.rs      ConnectionScope: JoinSet owning the per-connection tasks [T-101]
      connection_params.rs     connection_params(&ConnectionConfig) -> ObsConnectionParams [T-205]
      reconnect_policy.rs      ReconnectPolicy [T-207]
      refresh.rs               SnapshotRefresher, refresh_until_current, spawn_refresh_worker
      event_pump.rs            spawn_event_pump
      event_adapter.rs         normalize_obs_event, needs_full_refresh, describe_obs_event, log_obs_event
      stats_poller.rs          BitrateTracker + poll loop
  tui/                         presentation; thin IPC client. Never imports obs or server
    mod.rs                     module list (+ transitional shims: mouse, input::TuiAction, spinner::block_word)
    app/                       [T-331] composition root of the TUI
      mod.rs                   pub async fn run; pub use options::TuiOptions
      options.rs  terminal.rs (TerminalGuard + panic hook [T-515])  splash.rs
      event_loop.rs            LoopChannels, start_session, Flow, run_loop, handle_terminal_event, draw
      frame_scheduler.rs       [T-507] dirty flag + minimum frame interval
      tasks.rs                 spawn_volume_debouncer
    action.rs                  [T-321] TuiAction (grouped sub-enums [T-332]) + SceneProfileAction; pure data
    hitboxes.rs                [T-330] Hitboxes, HitView, ListOffsets, content_rect, index_at_row, half_page
    keymap.rs                  which-key tables (typed keys [T-514]), resolve
    appearance.rs              [T-324,T-341] AppearancePrefs (stored), Appearance (Copy render view), KeyPair
    color.rs                   [T-346] blend, luminance, contrast_ratio
    theme/                     [T-346] mod.rs (Theme, display_label), catalog.rs, custom.rs (parse_hex), tokens.rs
    layout.rs                  compute(area: Rect, ..), centered_rect, centered_share [T-342]
    stream_health.rs           [T-344] Health, thresholds, StreamHealth::assess (pure, no ratatui)
    geometry.rs                [T-520] checked cell / ratio helpers
    anim.rs                    AnimClock, pulse_at
    spinner.rs                 BroadcastState spinners
    series.rs                  RollingSeries (unchanged)
    event_applier.rs           IPC DTO -> model translator (TUI-side ACL), owns log_entry(LogEvent) [T-323]
    model/                     [T-320..T-326] TuiModel aggregate; mod.rs <= 300 prod lines
      mod.rs                   TuiModel: sub-state fields, cross-slice coordination, re-exports
      focus.rs                 FocusPanel, PanelCursors, View
      navigation.rs            Navigation { focus, cursors } + clamping
      obs_mirror.rs            ObsMirror: private snapshot + visible-scene + resource-index caches, private rederive
      resource_index.rs        ResourceIndex, LogResourceKind (from widgets/logs.rs, renamed)
      meters.rs                MeterReading, PEAK_*, AudioMeters
      metrics.rs               FrameCounters, StreamMetrics
      logs.rs                  TuiLogEntry, LogPane
      palette.rs               CommandPaletteState (private fields) + palette prefix
      text_field.rs            TextField
      keys.rs                  KeySequence, Pending (from keymap.rs), MAX_COUNT (from input.rs)
      theme_picker.rs          ThemePicker { cursor, origin }
      status_line.rs           StatusLine { text, severity [T-503], since_tick }
      daemon_link.rs           DaemonLink (replaces pub connected_to_daemon)
      mode.rs                  UiMode + TuiModel::mode() (single input/render precedence)
      scene_profile/           mod.rs (editor state machine, private fields), catalog.rs (SceneCatalog param object),
                               rows.rs, cycle.rs, naming.rs, tests.rs
    palette/                   [T-404] TUI command-line language (was domain/parser.rs + domain/command.rs)
      mod.rs  command.rs (Command; Connect folded into Reconnect)  vocabulary.rs  tokenizer.rs (+quote_argument)
      arguments.rs  parse.rs  completion.rs (was tui/completion.rs; takes CompletionSource)  error.rs [T-516]
    input/                     [T-333] terminal events -> actions
      mod.rs                   handle_key: Ctrl-C pass + match on model.mode()
      keys/{palette,scene_profile,pending,settings,dashboard,motion,disconnected}.rs
      mouse/{mod,scene_profile,settings,dashboard}.rs
    update/                    [T-332] actions -> model changes + DaemonWork (synchronous, exhaustive)
      mod.rs  effects.rs  palette.rs  navigation.rs  audio.rs  appearance.rs  settings.rs  scene_profile.rs
    gateway/                   [T-334] client-side IPC infrastructure (replaces tui/daemon.rs + tui/session.rs)
      mod.rs  session.rs (TuiEventSession, SessionHandle, spawn_session_forwarder)  requests.rs  replies.rs
      palette.rs  scene_profiles.rs (typed replies)  theme_persistence.rs  worker.rs [T-508]
    widgets/
      mod.rs
      chrome/                  [T-340] mod.rs (facade), frame.rs, label.rs, meter.rs, text.rs
      broadcast.rs             [T-340] format_duration, broadcast_detail, broadcast_pulse_color
      audio/                   [T-343] mod.rs, geometry.rs (shared with hitboxes), meter.rs, strip.rs
      logs/                    [T-345] mod.rs, highlight.rs
      primitives/              [T-346] block_font.rs, gradient.rs, sparkline.rs
      stats.rs live_bar.rs command_palette.rs which_key.rs scene_profile.rs settings.rs splash.rs header.rs
      status.rs scenes.rs name_list.rs profiles.rs collections.rs connection.rs (render_unavailable only)
    test_support.rs            [T-327] #[cfg(test)] shared builders
  cli/                         [T-350,T-351,T-352]
    mod.rs  args.rs
    router.rs                  run(cli): logging -> Startup -> localization -> match -> commands::* / proxy::run
    startup.rs  logging.rs  exit.rs  async_runtime.rs  setup_wizard.rs
    commands/{mod,init,validate,server,tui,service}.rs
    proxy/{mod,request,transport,report}.rs      (absorbs client_commands.rs, then deleted)
```

### 2.4 Target `tests/` tree

```
tests/
  support/                     included per target via #[path = "../support/mod.rs"] mod support; (flat files: "support/mod.rs")
    mod.rs                     pub mod lines only
    fake_obs_server/{mod,prepared_response,frames,world}.rs      [T-004]
    obs.rs                     fake_obs_config, ConnectedObs, connect_to                   [T-004]
    daemon.rs                  TestDaemon builder over server::wiring::DaemonServices      [T-003]
    ipc.rs                     cmd, extract_response, send_ok, event waiters, log markers   [T-003]
    fake_ipc_daemon.rs         FakeIpcReply, RecordedCommands, serve, spawn_on_thread       [T-017]
    snapshots.rs  render.rs  tui_models.rs  fs.rs                                           [T-016,T-017]
    config_roundtrip.cr
  architecture_boundaries/     [T-001,T-002] merges both guard files; target name kept
    main.rs  scanner.rs  rules.rs  scanner_self_tests.rs
  server_integration/          [T-015] main.rs + commands_offline, commands_obs, commands_characterization [T-007],
                               golden_daemon_responses [T-008], config_reload, event_routing, supervisor_lifecycle,
                               scene_profiles/{commands,end_to_end}, command_lanes, tui_session_e2e [T-017]
  tui_widget_rendering/        [T-016] main.rs + one module per widget + hit_testing.rs + state_matrix.rs [T-011]
  tui_event_applier.rs         renamed from tui_session.rs [T-017]
  cli_integration.rs  ipc_integration.rs  obs_client_integration.rs  config_compatibility.rs
  soak_daemon.rs               [T-701] every test #[ignore]
  fixtures/config/shared.yml
  fixtures/ipc/state_snapshot.json          [T-009]
  fixtures/ipc/responses/*.json             [T-008] generated from the server path only
  fixtures/tui/*.txt                        [T-011] optional golden master
benches/broadcast_fanout.rs  benches/tui_render.rs   [T-701]
```

### 2.5 Mapping: current file -> target

| Current file (lines) | Target | Tasks |
|---|---|---|
| `src/lib.rs` | + `pub mod error; platform; snapshot;` `#[cfg(test)] mod test_support;`; narrowed visibility | T-013, T-202, T-401, T-403, T-415 |
| `src/localization.rs` (351) | stays; imports `platform::paths` | T-202, T-518 |
| `src/cli/args.rs` (233) | stays | T-808 |
| `src/cli/router.rs` (1155) | `cli/{router,startup,logging,exit,async_runtime,setup_wizard}.rs`, `cli/commands/*`, `cli/proxy/{mod,request}.rs`; installer tests -> `service/installer.rs` | T-014, T-350, T-351, T-352 |
| `src/cli/client_commands.rs` (348) | `cli/proxy/{transport,report}.rs`; file deleted | T-351 |
| `src/config/model.rs` (469) | stays + `config/scene_profile_edits.rs` | T-402, T-519 |
| `src/config/schema.rs` (1051) | stays (rules); `loader_tests` -> loader.rs; debug tests -> model.rs; socket fn -> `config/socket.rs` | T-014, T-204 |
| `src/config/loader.rs` (255) | stays; socket fn -> `config/socket.rs` | T-203, T-204 |
| `src/config/paths.rs` (147) | `platform/paths.rs` (shim kept, then deleted) | T-202 |
| `src/config/dump.rs` (573) | pure merge policy; `write_backup` -> `config/backup.rs` | T-354, T-610 |
| `src/config/writer.rs` (28) | stays + `config/store.rs` | T-407 |
| `src/domain/errors.rs` (326), `result.rs` (1) | `src/error.rs` (shims, then deleted) | T-401 |
| `src/domain/parser.rs` (999), `command.rs` (53) | `tui/palette/*` + `config/ui.rs` | T-404 |
| `src/domain/aliases.rs` (429) | stays (hidden flag, wrappers removed) | T-104, T-406 |
| `src/domain/names.rs` (132) | stays (+ checked_target) | T-315 |
| `src/domain/scene_profiles.rs` (166) | stays (+ shared rules, caps) | T-316, T-606 |
| `src/domain/volume.rs` (86) | stays (+ VolumePercent, stepped_percent) | T-405 |
| `src/ipc/protocol.rs` (2079) | `ipc/protocol/*` | T-301 |
| `src/ipc/session.rs` (208) | `ipc/broadcast.rs`, `ipc/dispatch.rs`; `SessionSubscriptions` -> `unix_server/connection.rs` | T-302 |
| `src/ipc/socket_path.rs` (853) | location -> `platform/socket_path.rs`; rest -> `ipc/socket_path/{policy,lifecycle}.rs` | T-203, T-303 |
| `src/ipc/unix_server.rs` (1066) | `ipc/unix_server/{mod,connection,handlers,writer}.rs` | T-304 |
| `src/ipc/unix_client.rs` (585), `codec.rs` (352) | stay | T-412 |
| `src/obs/client.rs` (760) | `obs/{client,identify,transport,pending}.rs`, `obs/events/mod.rs` | T-312, T-313 |
| `src/obs/event_decoder.rs` (265) | `obs/events/decode.rs` | T-312 |
| `src/obs/state.rs` (239) | `snapshot/*`; `from_response` -> `obs/responses/stats.rs` | T-314, T-403 |
| `src/obs/validation.rs` (151) | `obs/responses/names.rs` (+ remaining helpers) | T-314 |
| `src/obs/connection.rs` (310) | stays; `from_config` -> `server/supervisor/connection_params.rs` | T-205, T-603 |
| `src/obs/protocol.rs`, `requests.rs`, `auth.rs` | stay | T-315, T-501 |
| `src/runtime/reconnect_policy.rs` (231) | `server/supervisor/reconnect_policy.rs` | T-207 |
| `src/runtime/logger.rs`, `shutdown.rs` | stay | T-107, T-517, T-601 |
| `src/server/client_registry.rs` (55) | `ipc/client_registry.rs` | T-201 |
| `src/server/command_executor.rs` (1117) | `server/commands/*`, `server/shared/config_store.rs`, `config/scene_profile_edits.rs` | T-307, T-311, T-402 |
| `src/server/command_args.rs` (352) | `server/commands/args.rs` | T-311 |
| `src/server/command_lanes.rs` (223) | `server/commands/lanes.rs` | T-103, T-311 |
| `src/server/state_store.rs` (1478) | `server/state/*` | T-305 |
| `src/server/obs_supervisor.rs` (473) | `server/supervisor/{mod,outcomes}.rs` | T-309, T-310 |
| `src/server/snapshot_refresh.rs` (409) | `server/supervisor/{refresh,event_pump}.rs`; JSON decoding -> `obs/responses` | T-309, T-314 |
| `src/server/stats_poller.rs` (173) | `server/supervisor/stats_poller.rs` | T-309 |
| `src/server/obs_event_adapter.rs` (385) | `server/supervisor/event_adapter.rs` | T-309 |
| `src/server/daemon.rs` (241) | thin lifecycle + `server/wiring.rs` | T-003, T-613 |
| `src/server/options.rs`, `log_relay.rs` | stay (headless removed; targets added) | T-208, T-411 |
| `src/service/systemd_user_service.rs` (538) | + `service/{unit_file,systemctl,hints}.rs` | T-208, T-608 |
| `src/service/installer.rs` (476) | stays (+ tests from router) | T-014, T-112 |
| `src/support/fs.rs` (807) | `support/fs/*`, `support/process.rs`; `ensure_socket_file` -> ipc | T-303, T-353 |
| `src/support/validation.rs` (618) | generic only; password -> `config/secrets.rs`; test env -> `test_support` | T-013, T-206 |
| `src/support/redaction.rs` (364) | stays | T-601, T-611 |
| `src/tui/model.rs` (2948) | `tui/model/*` | T-320..T-326 |
| `src/tui/actions.rs` (1327) | `tui/update/*`; `persist_theme_choice` -> `tui/gateway/theme_persistence.rs` | T-332, T-407 |
| `src/tui/input.rs` (1066) | `tui/action.rs`, `tui/input/**` | T-321, T-333 |
| `src/tui/mouse.rs` (736) | `tui/hitboxes.rs`, `tui/input/mouse/*` (3-line shim kept for tests) | T-330, T-333 |
| `src/tui/daemon.rs` (754), `session.rs` (34) | `tui/gateway/*` | T-334 |
| `src/tui/app.rs` (554) | `tui/app/*` | T-331 |
| `src/tui/keymap.rs` (401) | stays (`Pending` -> `model/keys.rs`) | T-321, T-514 |
| `src/tui/completion.rs` (435) | `tui/palette/completion.rs` | T-321, T-404 |
| `src/tui/render.rs` (142) | stays (frame composition only; `half_page` -> hitboxes) | T-330 |
| `src/tui/theme.rs` (741) | `tui/theme/*`, `tui/color.rs` | T-106, T-346 |
| `src/tui/anim.rs` (230), `spinner.rs` (289) | trimmed; primitives -> `widgets/primitives/*` | T-346 |
| `src/tui/layout.rs` (305) | stays (+ centering helpers) | T-342 |
| `src/tui/event_applier.rs`, `series.rs` | stay | T-323 |
| `src/tui/widgets/chrome.rs` (674) | `widgets/chrome/*`, `widgets/broadcast.rs`, glyph policy -> `tui/appearance.rs` | T-340, T-341 |
| `src/tui/widgets/audio.rs` (815) | `widgets/audio/*` | T-343 |
| `src/tui/widgets/logs.rs` (585) | `widgets/logs/*`; `ResourceIndex` -> `model/resource_index.rs` | T-321, T-345 |
| `src/tui/widgets/stats.rs` (472) | `tui/stream_health.rs` + rendering | T-344 |
| `src/tui/widgets/connection.rs` (103) | `render_unavailable` only; imports `service::hints` | T-208, T-501 |
| other widgets | stay; use chrome/layout helpers | T-342, T-510 |
| `tests/architecture_boundaries.rs`, `dependency_boundaries.rs` | `tests/architecture_boundaries/*` | T-001, T-002 |
| `tests/server_integration.rs` (2759) | `tests/server_integration/*` | T-015 |
| `tests/tui_widget_rendering.rs` (2736) | `tests/tui_widget_rendering/*` | T-016 |
| `tests/support/fake_obs_server.rs` (639) | `tests/support/fake_obs_server/*` | T-004 |
| `tests/tui_session.rs` | `tests/tui_event_applier.rs` | T-017 |

### 2.6 Conflicts between lanes: decisions

Every row was decided by the lead architect. Implementers must follow the decision column. A different choice needs owner approval.

| # | Conflict | Lane proposals | Decision | Reason |
|---|---|---|---|---|
| C1 | Home of `ObsSnapshot` and the published language | X1: `ipc/protocol/state.rs`. L06: new top-level `src/snapshot/` | `src/snapshot/` (L06) | The stats decoder in the OBS ACL must produce `ObsStats`. With X1's choice that becomes an `obs -> ipc` edge (forbidden by R8). `snapshot` is a small leaf that server, ipc, obs (stats only) and tui can all import. The wire shape is pinned by the golden test T-009, and CLAUDE.md names `snapshot/` as a wire contract. |
| C2 | Where OBS response JSON is decoded | X1: `obs/queries.rs`. L06: `obs/responses/`. L05: `server/obs_gateway.rs` | Both `obs/responses/` (pure decoders) and `obs/queries.rs` (async typed reads). Server-side gateway rejected | CLAUDE.md and c516762 say obs-websocket field names stay inside `src/obs`. Pure decoders are unit-testable without a client. The server keeps the fail-vs-degrade policy (scene list fatal, others default). |
| C3 | Home of path and socket-location policy | X1: `src/platform/`. L07: `support/app_dirs.rs` + `config/socket.rs`. X2: `support/socket_path.rs`. X4: `support/socket_path_policy.rs` | `src/platform/{paths,socket_path}.rs`, plus `config/socket.rs` for the config-specific resolver | This is obsctl-specific knowledge (XDG runtime dir, `obsctl.sock`, config dir), not generic support. `platform` depends only on `support`, so both config and ipc can use it. `support` stays a generic leaf (R1). The config-specific resolver uses `Config`, so it stays in config (L07-03). |
| C4 | Socket-file lifecycle (prepare/cleanup/stale) | X2: `server/socket_lifecycle.rs`. L04: `ipc/socket_path/lifecycle.rs` | `ipc/socket_path/lifecycle.rs` (L04) | It is transport infrastructure tied to `bind_private_listener`. Moving it into the application layer would mix fs-socket mechanics into `server`. |
| C5 | `unix_server` split names | L04: `unix_server/{mod,connection,handlers,writer}`. X2: `ipc/server/{listener,session,writer,handlers}` | L04 | Keeps the `ipc::unix_server::IpcServer` path stable for tests. "session" already means three things in this crate. |
| C6 | Server command files | X1: 8 files (status, scenes, selections, audio, outputs, config_admin, scene_profiles, lifecycle). L05: 4 groups | L05 groups: `daemon_control`, `obs_control`, `config_admin`, `scene_profiles`, + `reply`, `args`, `lanes` | Avoids tiny files. Rule: split `obs_control.rs` per context once it passes 300 prod lines. |
| C7 | Owner type for shared daemon state | X1: `server/context.rs`. X4: `server/shared.rs`. L05: `server/shared/` directory | `server/shared/{obs_link,config_store,supervisor_link}.rs` (L05) | Three distinct owners with different invariants. `ConfigStore` replaces X1-10's `ConfigFile` and X2-26's `server/config_file.rs`. |
| C8 | Per-connection task owner | X3/X4: `server/connection_tasks.rs` (`ConnectionTasks`). L05: `supervisor/connection_scope.rs` | `ConnectionScope`. It lands at `src/server/connection_scope.rs` in the bug fix T-101 and moves to `server/supervisor/connection_scope.rs` in T-309 | The bug fix must not wait for the directory split. |
| C9 | State store directory | X1: `state/store.rs` + mod. L05: `state/` with the store in mod.rs. X3: `state_store/` with `event_fold.rs` | `src/server/state/` with `StateStore` in `mod.rs`, `reducer.rs` | Shorter path. "reducer" is the established term in CLAUDE.md-adjacent docs. Shim `server::state_store` kept for tests. |
| C10 | OBS-link directory | X1: `server/obs_link/`. L05: `server/supervisor/` | `server/supervisor/` | Named after its owning type `ObsSupervisor`. It holds connection_params, reconnect_policy, refresh, event_pump, event_adapter and stats_poller. |
| C11 | Scene-profile catalog rules | X1: domain `SceneProfile` type + catalog fns + conversions. L05: `impl Config` in `config/scene_profile_edits.rs` | L05 for aggregate operations. Pure rules (name equality, hidden count, caps, stale entries) go to `domain/scene_profiles.rs` | `Config` is already the persisted aggregate (shared kernel with Crystal obsctl). A parallel domain type plus conversions adds a concept and no protection (KISS). Config may import domain (R9). |
| C12 | Name of the profile-name equality helper | L05: `domain::names::same_name`. L01/L06: in `domain::scene_profiles` | `domain::scene_profiles::same_profile_name` | It is the scene-profile rule (unusable names match nothing), not a general name rule. |
| C13 | Home of `MAX_HIDDEN_SCENES_PER_PROFILE` | X1: `ipc/protocol/limits.rs`. L02/L06/X2: `domain/scene_profiles.rs` | `domain/scene_profiles.rs`, re-exported from `ipc::protocol::limits` | Config validation (T-606) needs it, and config must not import ipc (R9). The re-export keeps it visible as a published limit. |
| C14 | Home of the palette grammar | X1: `tui/palette/` + `config/ui.rs`. L06: `domain/palette/`. L02: keep in `domain::parser` and add helpers | `tui/palette/{command,vocabulary,tokenizer,arguments,parse,completion,error}.rs` + `config/ui.rs` for the prefixes | Only the TUI and config use it. It carries TUI-only intents (`Help`, `Quit`, `Themes`). Domain must stay the core language. L06's finer file split is kept under `tui/palette/`. |
| C15 | TUI IPC adapter directory | L01: `tui/infra/`. L02: `tui/gateway/`. X3: `tui/daemon_worker.rs` | `tui/gateway/` incl. `gateway/worker.rs` | One home for all client-side IPC. `tui/daemon.rs` is misnamed (it is not the daemon). |
| C16 | TUI controller split | X1: `tui/actions/{mod,scene_profile,theme}.rs`. L02: `tui/update/*` per feature | `tui/update/*` (L02) | A finer per-feature split. It keeps the synchronous exhaustive `dispatch`. |
| C17 | `ResourceIndex` home | L01: `model/resource_index.rs`. L03: `tui/log_index.rs`. X3: `tui/log_highlight.rs` | `tui/model/resource_index.rs`, kind renamed `LogResourceKind`; highlighter -> `widgets/logs/highlight.rs` | The model caches it (state). The highlighter is presentation. The rename removes the clash with `domain::names::ResourceKind` (L06-16). |
| C18 | Appearance type | L01: `model/appearance.rs` (stored prefs). L03: `tui/appearance.rs` (Copy view with frame, no model import) | One file `tui/appearance.rs` with `AppearancePrefs { theme, advanced_ui, show_icons }` (stored on the model) and `Appearance { prefs, frame }` (Copy render view built by `TuiModel::appearance()`) | Satisfies R17: chrome never imports model. Satisfies L01-11: the data clump leaves the aggregate. `palette_prefix` goes to `model/palette.rs`, not appearance. |
| C19 | Input-mode type | L01: `model/mode.rs` `UiMode`. L02: `tui/mode.rs` `InputMode` | `tui/model/mode.rs` `UiMode` + `TuiModel::mode()` | Deriving the mode is a pure read of model state. input, mouse and render consume one precedence. |
| C20 | Status line | L01: `model/status_line.rs` `{text, since_tick}`. L03: `tui/status_line.rs` `{severity, text}` | `tui/model/status_line.rs` `StatusLine { text, severity, since_tick }`. Severity is added in T-503 | It is model state. Widgets may read the model. |
| C21 | `blend` home | L02: `theme.rs`. L03: `tui/color.rs` | `tui/color.rs` | Colour maths with no theme dependency. The contrast helpers (T-512) join it. |
| C22 | Guard infrastructure | X1: shared `tests/support/source_graph.rs`, keep two files. L08: merge into `tests/architecture_boundaries/` with syn. L04/X2: `tests/support/source_scan.rs` | L08 merged target with a syn scanner, plus X1's rule table, Tarjan acyclicity and ratchet | One scanner, one target, real parsing (no blind spots). The `dependency_boundaries` target disappears, and CLAUDE.md is updated in the same PR. syn 2 is already in Cargo.lock. |
| C23 | Test helpers inside `src/` | L07: `support/test_env.rs`. L08: `src/test_support/{env,fs}.rs` | `src/test_support/` (`#[cfg(test)] pub(crate)`) | Crate-level, not a `support` concern. Keeps `support` free of test code. |
| C24 | Daemon composition for tests | L08: `server::daemon::assemble`. L05/X4: `server/wiring.rs` `DaemonServices::build` | `server/wiring.rs` `DaemonServices::build` (pub) | It has a name and a home. `daemon.rs` stays process lifecycle only. |
| C25 | Sibling test files (`#[cfg(test)] mod tests;` in another file) | L08-21: allowed. L04: forbidden (the guard strips only inline `mod tests {`) | Forbidden until T-001 lands. After T-001 (the syn scanner skips modules declared under `#[cfg(test)]`), a sibling `tests.rs` is allowed | The old scanner would scan such a file as production code. |
| C26 | Error type | X1-23: move only. X4-07: split per context. L06-02: move | Move to `src/error.rs` now (T-401). Per-context errors gated (T-803). Domain may import `crate::error` until then | The move is cheap and safe. The split touches every `?` site and the public error tables. |
| C27 | `support/fs` granularity | L07: 3 files. X2: 7 files | `fs/{mod,path,private_dir,atomic,executable}.rs` + `support/process.rs` | Cohesive groups without single-function files. `set_permissions_for_test` -> `test_support`. |
| C28 | CLI split | X1: startup/init_wizard/validate/service_cmd/proxy. L07: startup/logging/exit/async_runtime/setup_wizard/commands/*/proxy/*. X2: `cli/setup.rs` | L07 layout, file `setup_wizard.rs` | Most complete; absorbs `client_commands.rs`. |
| C29 | `from_config` and `reconnect_policy` destinations | X1: `server/obs_link/*`. L06: `server/obs_params.rs`. L07: `server/reconnect_policy.rs` | `server/supervisor/connection_params.rs`, `server/supervisor/reconnect_policy.rs` (T-205/T-207 create `server/supervisor/mod.rs` with just these submodules) | No second move later. |
| C30 | Password policy file name | X1/X2: `config/secrets.rs`. L07: `config/credentials.rs` | `config/secrets.rs` | Majority. Same content. |
| C31 | `ObsEvent` module | X1/X4: `obs/events.rs`. L06: `obs/events/{mod,decode}.rs` | `obs/events/{mod,decode}.rs` | Also absorbs `event_decoder.rs`, which removes the `client <-> event_decoder` cycle. |
| C32 | obs client split names | X1: `handshake.rs`. L06: `identify.rs`, `transport.rs`, `pending.rs` | L06 names | Finer and already line-mapped. `client.rs` keeps the `handshake()` entry point. |
| C33 | Protocol file names | X1: commands/topics/logs/results/errors. L04: command/topic/token/events/replies/error_code | L04 names | IPC lane owner. `LogLevel`/`LogEvent` live in `events.rs`. |
| C34 | Hidden-count algorithm | Daemon counts scenes. TUI counts entries | Daemon algorithm is the reference. Characterize first (T-012); align the TUI in a separate behavior PR (T-509) | X1-11 and L01-05: surface the divergence, do not silently unify it inside a refactor. |
| C35 | `tracing-appender` | X3-16: use non_blocking or remove. X4-11/L07-25: remove | Remove in T-018. Re-add only if T-711 measures a blocking-writer problem | YAGNI. It is unused today. |
| C36 | Benches dependency | X3-23: criterion | Allowed as a dev-dependency in T-701 only | Measurement before any perf change (Wave 7). |
| C37 | TUI config persistence home (critic addition) | X1: `tui/settings_store.rs`. L02: `tui/gateway/theme_persistence.rs`. X4/L07: shared locked write | `tui/gateway/theme_persistence.rs` (T-334) calling `config::store::edit_config_file` (T-407). No `tui/settings_store.rs` | One client-side IPC/IO home (C15); the locked read-modify-write lives once in `config`. |
| C38 | Scene-profile editor file shape (critic addition) | X1: `tui/model/scene_profile_editor.rs`. L01: `tui/model/scene_profile/{mod,catalog,rows,cycle,naming,tests}.rs` | L01 directory | About 540 prod lines; one file would exceed the 300-line split target. |
| C39 | Frame scheduler path (critic addition) | X3: `tui/frame_scheduler.rs`. L02: `tui/app/` | `tui/app/frame_scheduler.rs` (T-507) | It is event-loop policy owned by the TUI composition root. |

---
## 3. Guardrails first

Nothing moves until the guard and the characterization tests for the affected area are green on `main`. Guards are tests, so adding them changes no behavior.

### 3.1 Scanner (T-001)

One test target replaces both guard files: `tests/architecture_boundaries/`. Cargo auto-discovers `tests/<name>/main.rs` as target `<name>`.

- `scanner.rs`: `syn::parse_file` on every `src/**/*.rs` file. Add `syn = { version = "2", features = ["full", "visit"] }` to `[dev-dependencies]`; syn 2.0.117 is already in `Cargo.lock`, so verify with `cargo tree -i syn`.
  - Map each file to its module path (`src/tui/model/mod.rs` -> `crate::tui::model`).
  - Skip every item whose attributes contain `cfg(test)`. That includes `#[cfg(test)] mod x;` declarations: record the declared child file as test-only and skip it. This lifts constraint C25.
  - Walk `ItemUse` trees recursively: expand groups and `self`, record renames by their original path, and resolve `super::` and `self::` against the file's module path.
  - Collect inline paths with `syn::visit::Visit::visit_path` / `visit_expr_path` / `visit_type_path` for every multi-segment path that starts with `crate`, `obsctl_rs`, `super` or `self`. This catches `crate::localization::SUPPORTED_LOCALES` at `config/schema.rs:80` and `crate::tui::completion::compute(..)` at `tui/model.rs:708`.
  - Also record external crate roots (`tokio`, `crossterm`, `ratatui`, `tokio_tungstenite`, `serde_json`) for R4/R15/R18/R22.
  - Output: `Vec<Reference { from_file, from_module, to_path, kind: Use|Inline, line }>`. If `proc-macro2` span line numbers are unavailable, use the enclosing item name instead.
- `scanner_self_tests.rs`: write these red first, against the old scanner's blind spots (L08-09). Cases: grouped sibling import, single-item group, alias `as`, `super::super::x`, inline path in an expression, inline path in a type, `#[cfg(test)] mod loader_tests { .. }` ignored, `#[cfg(test)] fn` ignored, `#[cfg(test)] mod tests;` child file ignored, `use` text inside a string literal ignored. Keep the two existing matcher self-tests (`thin_client_guard_catches_grouped_obs_client_imports`, `import_matchers_catch_direct_and_grouped_boundary_violations`).
- Delete the naive third guard `ipc_protocol_cli_and_tui_do_not_import_obs_client` and its 2 helpers from `tests/server_integration.rs` (around lines 41-68).

### 3.2 Rules and ratchet (T-002)

`rules.rs` holds a declarative table: `struct Rule { id: &'static str, scope: &'static str, allow: &'static [&'static str], deny: &'static [&'static str], reason: &'static str }`, one row per R1-R22 (section 2.2).

- Some rows reference modules that do not exist yet (`platform`, `snapshot`, `error`). They are inert until the module appears; the scanner sees no files. Keep them in the table so the target is written down.
- `const KNOWN_VIOLATIONS: &[(&str /*rule*/, &str /*from file*/, &str /*to path*/, &str /*fixing task*/)]`.
- The test fails when a violation is not listed (a new regression). It also fails when a listed entry no longer occurs (stale entry: the fixing PR must delete its row). The list may only shrink.
- `top_level_graph_is_acyclic` (Tarjan over top-level modules) starts in ratchet mode. It asserts the SCC equals the recorded set `{config, ipc, localization, obs, runtime, server}` and must shrink. T-209 flips it to a hard "no SCC" assertion. `tui_file_graph_is_acyclic` is added the same way and flipped in T-321.
- Expected initial `KNOWN_VIOLATIONS`. Generate the exact list by running the scanner; do not hand-write it. The rows should cover:

| Rule | From | To | Fixed by |
|---|---|---|---|
| R7 | `src/ipc/unix_server.rs` | `crate::server::client_registry` | T-201 |
| R9 | `src/config/loader.rs` | `crate::ipc::socket_path` | T-203 |
| R6 | `src/localization.rs` | `crate::config::paths` (inline) | T-202 |
| R8 | `src/obs/connection.rs` | `crate::config::{model,schema}`, `crate::support::validation::resolve_connection_password` | T-205 |
| R10 | `src/runtime/reconnect_policy.rs` | `crate::config::model` | T-207 |
| R13 | `src/tui/widgets/connection.rs` | `crate::service::systemd_user_service` | T-208 |
| R13 | `src/tui/**` (about 10 files) | `crate::obs::state` | T-403 |
| R1 | `src/support/validation.rs` | config vocabulary (no import; tracked as a row in the T-206 PR) | T-206 |
| R4 | `src/domain/parser.rs` | (none expected; verify) | - |
| R15 | `src/tui/model.rs` | `crate::tui::{input, keymap, widgets::logs, completion}` | T-321 |
| R18 | `src/tui/actions.rs` | `crate::tui::app::spawn_session_forwarder` | T-321 |
| R18 | `src/tui/actions.rs` | `crate::tui::render::half_page` | T-330 |
| R20 | `src/server/{snapshot_refresh,command_executor}.rs` | `crate::obs::{protocol, validation}` | T-314 |
| R22 | fs mutation outside the allow-list (`runtime/logger.rs` log open, ...) | | T-353, T-614 |
| R11 | `src/service/{installer,systemd_user_service}.rs` | `crate::domain::{errors,result}` | T-401 (or alias, see below) |
| R20 | `src/server/{state_store,obs_event_adapter}.rs` | `crate::obs::client::ObsEvent` | T-312 |
| R20 | `src/server/{obs_supervisor,snapshot_refresh,stats_poller}.rs` | `crate::obs::client` (outside the R20 allow-list until they move) | T-309 |

Critic additions (verified against `89a1e92`):
- **Error-kernel alias until T-401.** `service` imports `crate::domain::{errors,result}` today (`service/installer.rs:6-7`, `systemd_user_service.rs:3-4`), which R11 forbids. Preferred: the scanner treats `crate::domain::errors` and `crate::domain::result` as the `error` module until T-401 lands, so R10/R11 stay clean and Checkpoint W2 holds. Otherwise seed the R11 row above and fix it in T-401.
- **Live scopes from day one.** A rule whose scope names only a target directory is inert on the current flat file. So R15's scope is `src/tui/model.rs` **and** `src/tui/model/**`, R17's is `src/tui/widgets/chrome.rs` + `src/tui/widgets/chrome/**` + `src/tui/appearance.rs` + `src/tui/color.rs`, and R19/R20 name both current and target paths. A task that says "Add Rxx" means "confirm the row is live on the new path", not "first introduce it".
- **R15 and `completion`.** `model -> tui::completion` is allowed (section 7). The edge to remove is `completion -> model` (`completion.rs` takes `&TuiModel`), and the acyclicity check catches it, not R15. Do not seed an R15 row for `model -> completion`.
- **Re-keying on moves (keeps the build green).** When a pure move (W3) renames a file that carries `KNOWN_VIOLATIONS` rows, or makes a scoped rule live and surfaces edges that already existed, the moving PR re-keys or adds those rows in the same commit with the **original** fixing task id. The PR description lists every such row. This is not a new violation. A new edge, meaning an import that did not exist before the move, is still rejected.

- CLAUDE.md "Enforced boundaries" is rewritten to describe the rule table and the ratchet, in the T-002 PR. The sentence "guards match `use` statements only" is deleted, because after T-001 it is false.
- **Policy for every later task:** a PR that adds a module adds or extends its rule row. A PR that fixes a violation deletes its `KNOWN_VIOLATIONS` row. A PR that adds a violation is rejected.

### 3.3 Characterization before each split

| God file / area | Required green before splitting | Why |
|---|---|---|
| `server/command_executor.rs` | T-007 (7 untested commands), T-008 (golden replies), T-012 (hidden-count divergence) | 7 of 23 commands have no test today (L08-19). |
| `tui/model.rs` | T-010 (12 public fns without direct tests; no private struct literals), T-011, T-012 | Tests build private fields by struct literal, so they would break on every move (L08-20). |
| `ipc/protocol.rs` | existing inline golden wire tests, T-008, T-009 | wire contract |
| `server/state_store.rs` | existing tests + T-007 + T-009 | snapshot semantics |
| `tui/{actions,input,mouse,daemon}.rs` | existing `every_action_is_classified_without_a_daemon`, T-010, T-011 | dispatch classification and rendering |
| `tui/widgets/*` | T-011 (state matrix: connected / disconnected / empty / error / ASCII) | CLAUDE.md widget coverage rule |
| `cli/router.rs` | `tests/cli_integration.rs` + T-008 | observable CLI contract |
| `ipc/unix_server.rs`, `socket_path.rs` | `tests/ipc_integration.rs` with deterministic waits (T-006) + unit tests | concurrency |
| `obs/client.rs` | `tests/obs_client_integration.rs` | handshake and request loop |
| `config/schema.rs` | `tests/config_compatibility.rs` | Crystal compatibility |

If a characterization test exposes a bug, record it as observed behavior (a test named `..._currently_...`), and fix it in a separate behavior task.

### 3.4 Optional `[lints]` table (T-018 stage 1, T-520 stage 2)

Stage 1 adds only lints with zero hits today, plus `rust-version`:

```toml
[package]
rust-version = "1.88"          # let-chains; verify with `cargo +1.88 check --all-targets`

[lints.rust]
unsafe_op_in_unsafe_fn = "deny"

[lints.clippy]
await_holding_lock = "deny"
```

And `clippy.toml`:

```toml
allow-unwrap-in-tests = true
allow-expect-in-tests = true
too-many-lines-threshold = 80
too-many-arguments-threshold = 5
```

Stage 2 (T-520) adds the X4-13 list one lint per commit, and only when its hit count is zero: `unwrap_used`, `expect_used`, `undocumented_unsafe_blocks`, `manual_let_else`, `uninlined_format_args`, `redundant_closure_for_method_calls`, `match_wildcard_for_single_variants`, `needless_pass_by_value`, `unused_async`, `large_futures`, `too_many_lines`, then the `cast_*` lints for `src/tui` after `tui/geometry.rs` exists. `unsafe_code = "deny"` comes last, after the env helpers move (T-013) and each remaining `unsafe` (`current_uid`, flock) carries `#[allow(unsafe_code)]` plus a SAFETY comment. Never enable `must_use_candidate`, `missing_errors_doc` or `unreadable_literal` crate-wide.

---

## 4. Roadmap

Task format:
- **Findings**: the confirmed finding ids this task closes. Lane file key: L01 `lanes/L01-tui-state.md`, L02 `lanes/L02-tui-control.md`, L03 `lanes/L03-tui-presentation.md`, L04 `lanes/L04-ipc.md`, L05 `lanes/L05-server.md`, L06 `lanes/L06-obs-domain.md`, L07 `lanes/L07-edge.md`, L08 `lanes/L08-tests.md`, X1 `lanes/X1-architecture-ddd.md`, X2 `lanes/X2-security.md`, X3 `lanes/X3-performance.md`, X4 `lanes/X4-rust-contracts.md`.
- **Size**: S (1-2 files or mechanical), M (3-5 files), L (mechanical move across many files, done as one PR with one commit per submodule).
- **Contract**: `no`, or `yes` plus the one-unit change set from CLAUDE.md (error variant, IPC command, error code, exit code, `--json` envelope, README tables, locales, integration tests).
- **Verify**: always G, plus the listed targets. `arch` = `cargo test --test architecture_boundaries`.

### Wave 0: Guardrails, characterization, test infrastructure

Goal: a guard that can hold the target, a real composition root for tests, and characterization of everything that is about to move. No production behavior changes. The only production edits are the `wiring.rs` extraction (T-003), test-only code moving out of production files (T-013), and the manifest (T-018).

Parallel tracks: {T-001 -> T-002}, {T-003, T-004} -> {T-006, T-007, T-008 -> T-017, T-015}, {T-009, T-010, T-011, T-012}, {T-005 -> T-013, T-014, T-016, T-018}.

#### T-001: Unified syn-based boundary scanner
- Findings: L08-08, L08-09, X1-22, L04-26, X2-23 (scanner part), L07-30 (CLAUDE.md fix rides along)
- Size: M. Depends: none. Parallel: everything in W0. Contract: no
- Files: `Cargo.toml` (`[dev-dependencies] syn`), `tests/architecture_boundaries/{main,scanner,scanner_self_tests,rules}.rs` (new), `tests/architecture_boundaries.rs` and `tests/dependency_boundaries.rs` (deleted), `tests/server_integration.rs` (delete the naive guard), `CLAUDE.md`
- Steps:
  1. Write `scanner_self_tests.rs` with every case listed in section 3.1. Run them against a copy of the current scanner to confirm they are red.
  2. Implement `scanner.rs` per section 3.1.
  3. Port the 3 existing rules into `rules.rs` unchanged: cli/tui !-> `obs::client`; ipc !-> obs implementation modules; domain !-> `ipc::protocol` / `obs::client`.
  4. Delete both old files and the naive guard in `server_integration.rs`. Delete `tests/architecture_boundaries.rs` in the same commit that adds `tests/architecture_boundaries/main.rs`, or Cargo sees two targets with the same name.
  5. CLAUDE.md: replace both file names with `tests/architecture_boundaries/`; drop the `cargo test --test dependency_boundaries` mention; remove the non-existent `support::json` from the `support` row (L07-30).
- Acceptance: the self-tests are green; the 3 ported rules pass on `main`; adding `use crate::obs::client::ObsClient;` to `src/tui/app.rs` locally fails; so does an inline `crate::obs::client::ObsClient::x()`.
- Verify: G; `arch`; test-list diff (the two old guard targets disappear; list them in the PR).

#### T-002: Rule table, KNOWN_VIOLATIONS ratchet, acyclicity
- Findings: L08-10, L06-26, L02-24 (rules a+b), L05-23 (row stubs), X1-01 (fitness function), X1-22 (rule table + ratchet part), X2-23 (security rows), X4-08 (guard part)
- Size: M. Depends: T-001. Parallel: W0 rest. Contract: no
- Files: `tests/architecture_boundaries/rules.rs`, `tests/architecture_boundaries/main.rs`, `CLAUDE.md`
- Steps:
  1. Encode R1-R22 (section 2.2) as `Rule` rows. Domain and thin-client rows are allow-lists (L06-26), not deny-lists.
  2. Run the scanner and paste the real violation set into `KNOWN_VIOLATIONS`, each with its fixing task id (expected rows: section 3.2).
  3. Add `top_level_graph_is_acyclic` and `tui_file_graph_is_acyclic` in ratchet mode.
  4. Rewrite CLAUDE.md "Enforced boundaries" to point at the table and to state the PR policy (section 3.2).
- Acceptance: green on `main`; deleting any `KNOWN_VIOLATIONS` row fails with file and path; adding `use crate::server::state::StateStore` (or `state_store`) to `src/tui/app.rs` fails.
- Verify: G; `arch`.

#### T-003: `server::wiring` composition root and TestDaemon harness
- Findings: L08-01, L08-11, L08-27, L05-14 (wiring and harness part), X4-09 (wiring part)
- Size: L. Depends: none. Parallel: T-001, T-004. Contract: no
- Files: `src/server/wiring.rs` (new), `src/server/daemon.rs`, `src/server/mod.rs`, `tests/support/{mod,daemon,ipc}.rs` (new), `tests/server_integration.rs`
- Steps:
  1. Extract Function: move the object-graph construction in `daemon::run` (state, hub, registry, Arcs, channels, executor, supervisor, lanes; about `daemon.rs:58-110`) into `pub struct DaemonInputs` + `pub struct DaemonServices` + `pub fn DaemonServices::build(inputs) -> DaemonServices` in `wiring.rs`. Keep the current raw field types; T-306..T-308 change them later. Include config seeding (`ConfigProjection` merge) exactly as `daemon::run` does today.
  2. `daemon::run` calls `DaemonServices::build`. No behavior change.
  3. `tests/support/daemon.rs`: `TestDaemon` builder (options: config text or path, fake OBS port, supervisor on/off, a "holdable" OBS) -> `TestDaemonHandle { socket_path, state, hub, shutdown, client() }`. Readiness uses the server's bind result or an explicit ready signal, never a sleep (L08-11).
  4. `tests/support/ipc.rs`: move `cmd`, `extract_response`, `send_ok`, `next_event_with_timeout`, `expect_obs_event`, `next_state_event_matching`, `drain_logs_until_marker`, `publish_log_marker`, `wait_for_obs_connected` (`server_integration.rs:257-390, 1289`).
  5. Replace the 7 hand-wired harnesses (`server_integration.rs:70-255, 985-1070, 2545-2600`; list in L08-01) with `TestDaemon`. Tests stop re-deriving socket file names (L08-27).
  6. Include support via `#[path = "support/mod.rs"] mod support;` and update the CLAUDE.md "Commands" paragraph about the inline `mod support { .. }` block. Put `#[allow(dead_code)]` on that `mod support;` line (or on each `pub mod` in `tests/support/mod.rs`), as the current inline blocks do (`tests/server_integration.rs:6-8`). Each test target compiles the whole support tree, and helpers one target does not use would otherwise fail `clippy -D warnings` (critic addition).
- Acceptance: no test builds `CommandExecutor` / `ObsSupervisor` / `StateStore` by hand outside `tests/support/daemon.rs`; the config-seeding workaround noted in L08-01 is deleted; the test list is unchanged.
- Verify: G; `cargo test --test server_integration`; test-list diff.

#### T-004: Harden the fake OBS server
- Findings: L08-13, L08-14, L08-15, X3-23 (fake counters part)
- Size: M. Depends: none. Parallel: T-003. Contract: no
- Files: `tests/support/fake_obs_server/{mod,prepared_response,frames,world}.rs` (from `fake_obs_server.rs`), `tests/support/obs.rs` (new), `tests/server_integration.rs`, `tests/obs_client_integration.rs`
- Steps:
  1. Split per the L08 move table: `PreparedResponse`/`ResponseGate` -> `prepared_response.rs`; opcodes, frame builders and handshake -> `frames.rs`; `default_response` -> `world.rs::default_obs_world` with `DEFAULT_SCENES`, `DEFAULT_INPUTS`, `KNOWN_REQUEST_TYPES`.
  2. Replace the flag+option auth parameters with `enum FakeObsAuth { None, Password(String) }`. Replace the 7-parameter `handle_connection` with `ConnectionCtx`.
  3. Unknown request types get an obs-websocket error response (status false), not success+null. Add a test that pins this.
  4. Make the request recorder non-blocking (unbounded channel or `Mutex<Vec>` + `Notify`) with `wait_for_request(type, timeout)` (L08-13).
  5. Add `active_connections()`, `with_scenes(n)`, `with_inputs(n)` (needed by T-101, T-606, T-701).
  6. `tests/support/obs.rs`: one `connect_to()` / `ConnectedObs` fixture with the session lifetime documented correctly. It replaces the 4 copies (L08-15).
- Acceptance: no test depends on success-for-unknown-requests; the handler never awaits a bounded log channel.
- Verify: G; `cargo test --test server_integration --test obs_client_integration`.

#### T-005: Fix tautological assertions and unsafe test code
- Findings: L08-07, L08-18, L08-28, X4-18, L04-24, L06-24
- Size: S. Depends: none. Parallel: all W0. Contract: no
- Files: `tests/{tui_widget_rendering,obs_client_integration,cli_integration,server_integration,ipc_integration}.rs`, `src/ipc/{protocol,unix_client,unix_server,socket_path}.rs` (test modules only), `src/domain/{errors,parser}.rs` (test modules only)
- Steps:
  1. Replace each disjunctive or tautological assert listed in L08-07 and L04-24 with one exact expectation.
  2. Delete the integration test that calls `unsafe { std::env::set_var }` under the false single-threaded claim. A safe unit test covers it already (L08-18, X4-18). Replace the duplicated env helper in `ipc/socket_path.rs` tests with `support::validation::test_env` (it moves again in T-013).
  3. Replace fixed `/tmp` paths with `tempfile` dirs (L08-28, L04-24). Replace the vacuous negative assertion in `ipc_integration.rs`.
  4. Move misplaced tests: the redaction test -> `support/redaction.rs`; the timeout test next to its code (L04-24). Delete redundant domain tests (L06-24).
- Acceptance: every changed assert can fail (mutate the expected value locally once); no `unsafe` remains in `tests/`.
- Verify: G; test-list diff (deleted tests listed).

#### T-006: Deterministic event waits instead of timing sleeps
- Findings: L08-12
- Size: M. Depends: T-003, T-004. Parallel: T-007, T-008. Contract: no
- Files: `tests/server_integration.rs`, `tests/obs_client_integration.rs`, `tests/ipc_integration.rs`, `tests/support/{ipc,fake_obs_server/mod}.rs`
- Steps: replace each sleep-for-ordering and wall-clock assertion listed in L08-12 with waits on an observable event (`next_state_event_matching`, `wait_for_request`, readiness handles) or `tokio::time::pause` where the code under test uses tokio time.
- Acceptance: `grep -rn "sleep(" tests/` returns only sleeps that simulate OBS latency inside the fake server, each with a comment.
- Verify: G; run `cargo test --test server_integration` 5 times in a loop: no flake.

#### T-007: Characterize the 7 IPC commands that have no test
- Findings: L08-19
- Size: M. Depends: T-003, T-004. Parallel: T-008. Contract: no
- Files: `tests/server_integration.rs` (or `tests/server_integration/commands_characterization.rs` once T-015 lands)
- Steps: for `set_profile`, `set_scene_collection`, `unmute`, `toggle_mute`, `set_volume`, `reconnect_obs` and `shutdown_server`, assert through the real daemon: the reply envelope (ok and error), the OBS request the fake received (type + data), and the snapshot change (not merely that a broadcast arrived; CLAUDE.md).
- Acceptance: each of the 23 `COMMANDS` rows has at least one success and one failure test through `TestDaemon`.
- Verify: G; `cargo test --test server_integration`.

#### T-008: Golden daemon responses from the real server path
- Findings: L08-16
- Size: M. Depends: T-003. Parallel: T-007. Contract: no
- Files: `tests/fixtures/ipc/responses/*.json` (new, generated), `tests/server_integration.rs` (generator + check), `tests/cli_integration.rs`
- Steps:
  1. Add a test that runs each command through `TestDaemon` and compares the reply JSON with `tests/fixtures/ipc/responses/<command>.json`. A `BLESS=1` env var rewrites the files.
  2. Rewrite the CLI tests' hand-written fake daemon payloads to load these fixtures. Fix the payload that is missing `listed` (L08-16).
- Acceptance: no hand-written daemon reply JSON remains in `tests/cli_integration.rs`.
- Verify: G; `cargo test --test server_integration --test cli_integration`.

#### T-009: Golden wire shape for ObsSnapshot
- Findings: L06-22 (also X1-07 step 7)
- Size: S. Depends: none. Parallel: all. Contract: no
- Files: `tests/fixtures/ipc/state_snapshot.json` (new), `src/obs/state.rs` (inline `#[cfg(test)] mod tests`)
- Steps: serialize a fully populated `ObsSnapshot` (every field non-default) and `ObsSnapshot::default()`. Compare with the fixture: key set, order and value types. The test moves with the type in T-403.
- Acceptance: renaming any field or serde attribute fails the test.
- Verify: G; `cargo test --lib obs::state`.

#### T-010: Characterize the TuiModel public API
- Findings: L08-20
- Size: M. Depends: none. Parallel: T-011. Contract: no
- Files: `src/tui/model.rs` (test module only)
- Steps:
  1. Add direct tests for the 12 public fns L08-20 lists as untested.
  2. Replace test code that builds `TuiModel` or its sub-states by struct literal with private fields. Use constructors and public transitions instead, so T-320..T-326 can move fields without editing tests.
- Acceptance: `grep -n "TuiModel {" src/tui/model.rs` matches nothing in the test module; the 12 fns have tests.
- Verify: G; `cargo test --lib tui::model`.

#### T-011: Widget state matrix, golden master, dashboard through `render::render`
- Findings: L08-06, L08-05, L08-29
- Size: M. Depends: none (T-016 makes it easier). Parallel: T-010. Contract: no
- Files: `tests/tui_widget_rendering.rs` (or `tests/tui_widget_rendering/state_matrix.rs` after T-016), `tests/tui_session.rs`, `tests/fixtures/tui/*.txt` (optional), `src/tui/render.rs` (in-crate test only)
- Steps:
  1. Replace wall-clock timestamps in TUI fixtures with fixed ones (L08-29).
  2. For every widget, cover connected, disconnected, empty, error and ASCII (`rich_ui = false`) at fixed sizes (gap list in L08-06: `name_list`, `status`, `header`, ...).
  3. Dashboard tests call `tui::render::render` through an in-crate test in `src/tui/render.rs`. Do not widen visibility (L08-05, adjusted).
  4. Optional: golden text dumps under `tests/fixtures/tui/` with `BLESS=1`.
- Acceptance: every widget file has the 5 states covered.
- Verify: G; `cargo test --test tui_widget_rendering --test tui_session`.

#### T-012: Characterize the scene-profile hidden-count divergence
- Findings: X1-11 (step 1), L01-05 (characterization part)
- Size: S. Depends: none. Parallel: all. Contract: no
- Files: `src/server/command_executor.rs` (test module), `src/tui/model.rs` (test module)
- Steps: pin `scenes_hidden_by` (daemon: counts snapshot scenes) and `scenes_matching` / `scene_profile_stale_hidden` (TUI: counts entries) on `hidden: ["Main", "main"]` and on case-variant spellings. Name the TUI test `picker_counts_duplicate_spellings_twice_currently`. Also pin the empty-scene-list fallback, where both return `hidden.len()` (critic addition).
- Acceptance: both behaviors are pinned and the divergence is documented in the test names.
- Verify: G; `cargo test --lib -- server:: tui::model`.

#### T-013: Move test-only code out of production surfaces
- Findings: L08-22, L07-05, L05-17 (`seed_for_tests` part)
- Size: M. Depends: T-005. Parallel: T-014. Contract: no
- Files: `src/test_support/{mod,env,fs}.rs` (new), `src/lib.rs`, `src/support/validation.rs`, `src/support/fs.rs`, `src/server/state_store.rs`
- Steps:
  1. Move `test_env_lock` and `mod test_env` (`support/validation.rs:18-81`) to `src/test_support/env.rs`. Move `set_permissions_for_test` (`support/fs.rs:325-330`) to `src/test_support/fs.rs`. Declare `#[cfg(test)] pub(crate) mod test_support;` in `lib.rs`.
  2. Update every `#[cfg(test)]` user (grep `test_env`).
  3. `StateStore::seed_for_tests` becomes `#[cfg(test)] pub(crate)`. If integration tests need seeding, add a seed option to `DaemonInputs` (T-003) instead.
  4. Check the `#[cfg(test)]` fns in `tui/daemon.rs` and `server/command_args.rs` (L08-22) and move each into the test module.
- Acceptance: `support/validation.rs` and `support/fs.rs` contain no test helpers; `seed_for_tests` is not in the public API.
- Verify: G; test-list diff.

#### T-014: Put misplaced tests next to their code
- Findings: L07-02, L08-21 (the loader_tests part; others ride along with each split)
- Size: S. Depends: none. Parallel: T-013. Contract: no
- Files: `src/config/{schema,loader,model,writer,dump}.rs`, `src/cli/router.rs`, `src/service/installer.rs`
- Steps:
  1. `mod loader_tests` (`schema.rs:1006-1051`) -> `mod tests` in `loader.rs`.
  2. `connection_config_debug_*` (`schema.rs:596-617`) -> `model.rs` tests.
  3. `write_atomic_round_trips` (`dump.rs:510-518`) -> a new `writer.rs` test module.
  4. `service_exec_validator_*` (`router.rs:935-1028`) -> `service/installer.rs` tests.
- Acceptance: each test lives in the module it exercises; the test count is unchanged.
- Verify: G; test-list diff.

#### T-015: Split `tests/server_integration.rs` into a multi-file target
- Findings: L08-02, L08-26
- Size: L. Depends: T-003, T-007. Parallel: T-016. Contract: no
- Files: `tests/server_integration/{main,commands_offline,commands_obs,commands_characterization,golden_daemon_responses,config_reload,event_routing,supervisor_lifecycle,command_lanes}.rs`, `tests/server_integration/scene_profiles/{commands,end_to_end}.rs`, `tests/support/snapshots.rs`
- Steps:
  1. Do the move with `git mv tests/server_integration.rs tests/server_integration/main.rs`. Then cut out one feature module per commit. `scene_hidden` and `visible_scenes` go to `tests/support/snapshots.rs`.
  2. Turn the copy-paste toggle tests into one table-driven test. Break the 300-line multi-scenario routing test into named tests (L08-26).
- Acceptance: target name unchanged; no file > 600 lines; the test list differs only by documented renames.
- Verify: G; `cargo test --test server_integration`; test-list diff.

#### T-016: Split `tests/tui_widget_rendering.rs` per widget
- Findings: L08-03, L08-04, L03-29, L08-23
- Size: L. Depends: none. Parallel: T-015. Contract: no
- Files: `tests/tui_widget_rendering/{main,background,header,live_bar,status,connection,scenes,audio,name_lists,logs,command_palette,splash,settings,which_key,stats,scene_profile,dashboard,hit_testing}.rs`, `tests/support/{render,tui_models,snapshots}.rs`
- Steps:
  1. `tests/support/render.rs`: `term`, `render_to_string`, `buf_string`, `row_foregrounds`, `row_containing`, `block_top_row`. These replace about 80 copies of the render-and-stringify boilerplate (L08-04).
  2. `tests/support/tui_models.rs` and `snapshots.rs`: one set of builders replacing the diverging copies (L08-23).
  3. One module per widget. The 3 mouse tests go to `hit_testing.rs`.
- Acceptance: target name unchanged; no module > 500 lines; the test list is unchanged except for module paths.
- Verify: G; `cargo test --test tui_widget_rendering`; test-list diff.

#### T-017: Remaining test-tree cleanup
- Findings: L08-17, L08-24, L08-25, L08-30
- Size: M. Depends: T-003, T-008 (fixtures). Parallel: T-015, T-016. Contract: no
- Files: `tests/support/{fake_ipc_daemon,fs}.rs` (new), `tests/cli_integration.rs`, `tests/ipc_integration.rs`, `tests/tui_session.rs` -> `tests/tui_event_applier.rs`, `tests/server_integration/tui_session_e2e.rs` (new), `tests/obs_client_integration.rs`, `tests/config_compatibility.rs`
- Steps:
  1. One fake IPC daemon (`serve`, `spawn_on_thread` with shutdown on drop) for the cli and ipc tests (L08-17).
  2. Rename `tui_session.rs` to `tui_event_applier.rs` (that is what it tests). Add one e2e test that drives `TuiEventSession` against `TestDaemon` (L08-24).
  3. In `obs_client_integration.rs`: `#[tokio::test]` instead of `rt().block_on`, session-returning helpers, one handshake helper, no fully qualified paths (L08-25).
  4. `private_tempdir()` in `tests/support/fs.rs` replaces the permission boilerplate in `config_compatibility.rs` (L08-30).
- Fixture rule (critic addition): the fake IPC daemon's `FakeIpcReply` payloads load the T-008 fixtures under `tests/fixtures/ipc/responses/`. No hand-written daemon reply JSON (CLAUDE.md). If T-008 has not landed, T-017 waits for it.
- Size check (critic addition): after the helper extraction, `tests/cli_integration.rs` (877 lines today) and `tests/obs_client_integration.rs` (613) should each be <= 600 lines. If one is not, split it into a multi-file target (`tests/cli_integration/{main,proxy,local,json}.rs`) in a follow-up commit of this task.
- Acceptance: no thread or runtime leaks per call in the fake daemon; CLAUDE.md example `cargo test --test tui_session` updated if present.
- Verify: G; test-list diff (the rename is documented).

#### T-018: Manifest hygiene, rust-version, baseline lints
- Findings: L07-25, X4-11, X2-11, X4-12, X4-23, X4-13 (stage 1), X3-16 (removal decision), X2-22 (unused dependency part)
- Size: S. Depends: none. Parallel: all. Contract: no
- Files: `Cargo.toml`, `Cargo.lock`, `clippy.toml` (new), `src/runtime/reconnect_policy.rs` + `src/support/fs.rs` (only if the rand 0.9 call sites change)
- Steps:
  1. Remove `anyhow` and `tracing-appender` (C35).
  2. `tokio-tungstenite`: drop the `native-tls` feature (the client is ws:// only; X4-12). Confirm with `cargo tree -i openssl-sys` that it is gone.
  3. Narrow tokio features per X4-23 (`rt-multi-thread, macros, net, io-util, signal, sync, time`); the dev-dependency keeps `test-util`. Move the `time` crate's `macros` feature to dev-deps if it is used only in tests. rand 0.9 upgrade is optional (2 call sites). Do **not** touch `serde_yaml` (Crystal compatibility, 8250acc).
  4. Add `rust-version = "1.88"`, the stage-1 `[lints]` and `clippy.toml` from section 3.4.
- Acceptance: G green; `cargo tree -d` shows no new duplicates; the binary builds without OpenSSL.
- Verify: G; `cargo build --release`.

**Checkpoint W0:** G green; `arch` green with the ratchet populated; the characterization suites T-007..T-012 merged; the test count only grew; CLAUDE.md updated (guards, test support include). Owner review before Wave 1.

---

### Wave 1: Correctness and availability bugs

Every task is a behavior fix. Each is its own PR with a failing test written first (TDD). No refactoring in these PRs beyond what the fix needs.

#### T-101: Scope per-connection OBS tasks (reconnect leak)
- Findings: L05-01, X3-01, X4-01
- Size: M. Depends: T-003, T-004. Parallel: T-102..T-113. Contract: no (it removes duplicate events and logs that clients should never have seen)
- Files: `src/server/connection_scope.rs` (new), `src/server/obs_supervisor.rs`, `src/server/stats_poller.rs`, `src/server/snapshot_refresh.rs`, `src/obs/client.rs`, `tests/server_integration.rs`
- Steps:
  1. Test first: connect to the fake OBS, send `reconnect_obs` twice, then assert `fake.active_connections() == 1`, and that one OBS event yields exactly one state change and one log line.
  2. `ConnectionScope(JoinSet<()>)` aborts every task on drop. `spawn_stats_poller`, `spawn_refresh_worker` and `spawn_event_pump` take `&mut ConnectionScope` (or return `JoinHandle`s that the scope owns).
  3. `ConnectedSession` owns the scope. `serve()` drops it when the session ends.
  4. `ObsSession` carries the `AbortHandle` of the client task, so the WebSocket closes even if `ObsClient` clones survive. This breaks the reference cycle (X4-01).
- Acceptance: the test is green; no detached `tokio::spawn` remains in the three spawn functions.
- Verify: G; `cargo test --test server_integration`.

#### T-102: Survive transient `accept()` errors; exit non-zero on fatal ones
- Findings: L04-06, X2-01, X3-02, X4-02
- Size: S. Depends: none. Parallel: W1. Contract: yes (daemon process exit status). Change set: README service/daemon section (exit status under systemd); a test
- Files: `src/ipc/unix_server.rs`, `src/server/daemon.rs`, `README.md`
- Steps:
  1. Test first: an injectable accept source, or a unit test of a `classify_accept_error(&io::Error) -> AcceptError { Transient, Fatal }` fn. EMFILE, ENFILE, ENOBUFS, ENOMEM and ECONNABORTED are Transient.
  2. Transient: log at warn (redacted) and back off 50-500 ms, capped (as described in L04-06), then continue. Fatal: return `Err` from `IpcServer::run`.
  3. `daemon::run` maps an `Err` from the accept loop to a non-zero exit, so `Restart=on-failure` fires.
- Acceptance: a transient error does not end the loop; a fatal error exits non-zero.
- Verify: G; `cargo test --lib ipc::unix_server`; `cargo test --test ipc_integration --test server_integration`.

#### T-103: Reap finished command lanes
- Findings: L05-02, X2-02, X3-03, X4-03
- Size: S. Depends: none. Parallel: W1. Contract: no
- Files: `src/server/command_lanes.rs`
- Steps: test first (open and close N connections; assert the `JoinSet` length stays bounded). In `open_lane`, drain finished tasks with `while let Some(_) = set.try_join_next() {}` before spawning. Log panicked lanes.
- Acceptance: the lane count stays bounded across N connections.
- Verify: G; `cargo test --lib server::command_lanes`; `cargo test --test server_integration`.

#### T-104: Resolve scene row numbers over visible scenes only
- Findings: L06-01
- Size: S. Depends: none. Parallel: W1. Contract: yes (user-visible meaning of numeric targets). Change set: README palette/CLI text on row numbers, the MEMORY.md row-number line, a server_integration test
- Files: `src/domain/aliases.rs`, `src/server/state_store.rs`, `tests/server_integration.rs`, `README.md`, `MEMORY.md`
- Steps: follow L06-01 steps 1-6 exactly: add `AliasEntry.hidden`; `alias_entries` passes `scene.hidden`; numeric fallback = `entries.iter().filter(|e| !e.hidden).nth(index - 1)`; name matches stay over all entries.
- Acceptance: with scenes `[A hidden, B, C]`, `obsctl scene 1` switches to `B` (fake OBS receives `SetCurrentProgramScene{B}`).
- Verify: G; `cargo test --lib domain::aliases`; `cargo test --test server_integration`.

#### T-105: Re-project config into the snapshot after `dump-config`
- Findings: L05-08
- Size: S. Depends: T-003. Parallel: W1. Contract: no (restores intended behavior)
- Files: `src/server/command_executor.rs`, `tests/server_integration.rs`
- Steps: test first, `a_dump_reprojects_hand_edited_metadata` (L05-08 step 2). Fix: right after the config swap in `reload_after_dump`, call `self.state.merge_config(&ConfigProjection::from_config(&new_config)).await`. T-307 later folds this into `ConfigStore::install`.
- Acceptance: the alias edited by hand in the file resolves after a dump.
- Verify: G; `cargo test --test server_integration a_dump_reprojects_hand_edited_metadata`.

#### T-106: `theme::parse_hex` must not panic on non-ASCII input
- Findings: L03-01
- Size: S. Depends: none. Parallel: W1. Contract: no
- Files: `src/tui/theme.rs`
- Steps: test first (`"aébcd"`, `"#ééé"`, an emoji). Guard with `s.is_ascii() && s.bytes().all(|b| b.is_ascii_hexdigit())` before slicing. An invalid value takes the existing fallback path and is reported the same way other invalid colors are.
- Acceptance: no panic for any `ui.custom_theme` string.
- Verify: G; `cargo test --lib tui::theme`.

#### T-107: Do not shut down when the Ctrl-C handler cannot be installed
- Findings: L07-09
- Size: S. Depends: none. Parallel: W1. Contract: no
- Files: `src/runtime/shutdown.rs`
- Steps: follow L07-09: extract `wait_for_shutdown_signal(ctrl_c, sigterm)`. A failing source logs once and then stays pending. Add `#[tokio::test(start_paused = true)]` tests for both branches.
- Acceptance: an erroring ctrl_c with a pending sigterm does not resolve.
- Verify: G; `cargo test --lib runtime::shutdown`.

#### T-108: Propagate shutdown to IPC sessions
- Findings: X4-04
- Size: M. Depends: T-102 (same file). Parallel: W1 (not T-102). Contract: no
- Files: `src/ipc/unix_server.rs`, `src/server/daemon.rs`, `tests/server_integration.rs`
- Steps: follow X4-04: `run_session` gets a shutdown receiver and breaks on it; sessions are spawned into a `JoinSet` that `run` returns, so `shut_down` joins it under the existing single deadline.
- Acceptance: with a subscribed client connected, `shutdown_server` completes without hitting the 5 s grace and without logging "steps incomplete".
- Verify: G; `cargo test --test server_integration`.

#### T-109: One session forwarder per connection on RetryConnect
- Findings: L02-03
- Size: S. Depends: none. Parallel: W1. Contract: no
- Files: `src/tui/app.rs`, `src/tui/actions.rs`
- Steps: test first (two retries while connected -> one forwarder alive). Keep the forwarder's `JoinHandle` (a minimal `SessionHandle`) and abort the old one before installing the new one. Ignore a retry while connected unless the session is dead. T-334 moves `SessionHandle` into `gateway/session.rs`.
- Acceptance: no duplicated log/event delivery after `R` presses.
- Verify: G; `cargo test --lib tui::`.

#### T-110: CLI tells "daemon absent" apart from other connect errors
- Findings: X4-05
- Size: S. Depends: none. Parallel: W1. Contract: no (exit code 3 and code `SERVER_UNAVAILABLE` unchanged; only the message changes, through `t!`)
- Files: `src/ipc/unix_client.rs`, `src/cli/client_commands.rs`, `tests/cli_integration.rs`
- Steps: follow X4-05: `daemon_absent(kind)` covers `NotFound | ConnectionRefused` and maps to `ServerUnavailable { hint }`. Every other error stays `IpcConnectionFailed` with its real message.
- Acceptance: an unsafe socket path shows its own refusal reason, not "server unavailable".
- Verify: G; `cargo test --test cli_integration`.

#### T-111: Daemon startup keeps the typed config load error
- Findings: X4-06
- Size: S. Depends: none. Parallel: W1. Contract: yes (exit code of `obsctl server` on a config load failure). Change set: README Exit Codes table check, a cli_integration test
- Files: `src/server/daemon.rs`, `tests/cli_integration.rs`, `README.md`
- Steps: stop re-wrapping the typed loader error as `ConfigInvalid`; pass it through. Add a test that pins the exit code for a missing file vs an invalid file.
- Acceptance: the exit code matches the local classification table in README.
- Verify: G; `cargo test --test cli_integration`.

#### T-112: `service status` for an inactive unit
- Findings: L07-10
- Size: S. Depends: none. Parallel: W1. Contract: yes (`service status` exit code and output for an inactive unit). Change set: README service section, installer tests
- Files: `src/service/systemd_user_service.rs`, `src/service/installer.rs`
- Steps: follow L07-10: `CommandOutput { status, stdout, stderr }` + `CommandRunner::run_output`; `status()` returns stdout for exit codes 0 and 3. `FakeRunner` gets an exit code. Do not rename `ServiceInstallFailed`.
- Acceptance: `status_reports_inactive_unit_output` passes.
- Verify: G; `cargo test --lib service::`.

#### T-113: Reconnect backoff must not busy-spin
- Findings: X3-17
- Size: S. Depends: none. Parallel: W1. Contract: no (README note if a minimum delay is enforced)
- Files: `src/server/obs_supervisor.rs`, `src/runtime/reconnect_policy.rs`
- Steps: test first (paused clock; zero delays plus a closed reconnect channel -> the loop yields). The backoff `select!` arm matches `Some(())` only; a closed channel no longer resolves instantly. Enforce a minimum delay floor (document it in README if it is user-visible).
- Acceptance: no tight loop with zero delays or a closed channel.
- Verify: G; `cargo test --lib reconnect_policy`; `cargo test --test server_integration`.

**Checkpoint W1:** G green; each fix has its regression test; README/MEMORY updated for T-102, T-104, T-111, T-112. Manual smoke: `obsctl server` + `obsctl tui` + `obsctl reconnect` three times; check the logs show one connection.

---
### Wave 2: Break the top-level dependency cycle

All tasks are pure moves with `pub use` shims at the old path when `tests/` imports it. Each PR deletes its `KNOWN_VIOLATIONS` rows and checks that the recorded SCC shrinks. The tasks are independent of each other. The order below follows X1 section 4.6.

#### T-201: Move `ClientRegistry` into `ipc`
- Findings: X1-02, L04-02, X2-18 (part), X4-08 (part)
- Size: S. Depends: T-002. Parallel: T-202..T-208. Contract: no
- Files: `src/server/client_registry.rs` -> `src/ipc/client_registry.rs`, `src/ipc/mod.rs`, `src/server/mod.rs`, `src/ipc/unix_server.rs`, `src/server/{command_executor,daemon,command_lanes,wiring}.rs`
- Steps: follow X1-02 steps 1-4. Shim `pub mod client_registry { pub use crate::ipc::client_registry::*; }` in `server/mod.rs` for `tests/server_integration.rs`. Delete the R7 ratchet row.
- Acceptance: `src/ipc` has no `crate::server` reference.
- Verify: G; `arch`; `cargo test --lib ipc::`; `cargo test --test server_integration`.

#### T-202: `platform/paths.rs`; localization stops importing config
- Findings: X1-04, L07-16
- Size: S. Depends: T-002. Parallel: W2. Contract: no
- Files: `src/platform/{mod,paths}.rs` (new, from `src/config/paths.rs`), `src/config/mod.rs`, `src/localization.rs`, `src/server/daemon.rs`, `src/cli/router.rs`, `src/lib.rs`
- Steps: follow X1-04. Shim `pub mod paths { pub use crate::platform::paths::*; }` in `config/mod.rs`. Point `localization.rs:41,189`, `daemon.rs:30,239` and `router.rs` at `platform::paths`. Deduplicate the locale-membership rule (L07-16): `config/schema.rs` keeps reading `localization::SUPPORTED_LOCALES`, which is the correct direction. Add the R2 and R6 rows.
- Acceptance: `localization` imports only `support` and `platform`.
- Verify: G; `arch`; `cargo test --lib -- localization config::`; `cargo test --test cli_integration --test config_compatibility`.

#### T-203: `platform/socket_path.rs`: socket location policy
- Findings: X1-03, X4-08 (rest), X2-18 (part)
- Size: M. Depends: T-002. Parallel: W2 (not T-204). Contract: no
- Files: `src/platform/socket_path.rs` (new), `src/ipc/socket_path.rs`, `src/config/loader.rs`, `src/lib.rs`
- Steps: follow X1-03. Move `SocketPathValidationError`, `default_socket_path`, `require_absolute`, `validate_socket_path`, `parse_server_socket_path`, `parse_optional_server_socket_path`, `resolve_server_socket_path`, `is_valid_runtime_dir` and their tests. Env-sensitive tests keep using the shared env lock. `ipc/socket_path.rs` re-exports them, so `cli/args`, `unix_server`, `unix_client` and `daemon` keep compiling. `config/loader.rs` imports `platform::socket_path`.
- Acceptance: `src/config` has no `crate::ipc` reference (R9 row deleted).
- Verify: G; `arch`; `cargo test --lib -- socket_path config::`; `cargo test --test cli_integration --test ipc_integration --test server_integration`.

#### T-204: `config/socket.rs` breaks the schema <-> loader cycle
- Findings: L07-03, X2-18 (rest)
- Size: S. Depends: T-203. Parallel: W2. Contract: no
- Files: `src/config/socket.rs` (new), `src/config/loader.rs`, `src/config/schema.rs`, `src/config/mod.rs`
- Steps: move `resolve_configured_socket_path` and its test (`loader.rs:51-61, 167-175`) to `config/socket.rs`. `schema.rs:106` imports it from there, not `super::loader`. Note in its rustdoc that validation still touches the filesystem through `platform`; do not change that behavior here.
- Acceptance: no file-level cycle between `config/schema.rs` and `config/loader.rs`.
- Verify: G; `arch`; `cargo test --lib config::`.

#### T-205: Connection-params mapping moves to `server/supervisor/connection_params.rs`
- Findings: X1-05, L06-21
- Size: S. Depends: T-002. Parallel: W2 (coordinate with T-206: both touch `obs/connection.rs`). Contract: no
- Files: `src/server/supervisor/{mod,connection_params}.rs` (new; `mod.rs` declares only this submodule for now), `src/server/mod.rs`, `src/obs/connection.rs`, `src/server/obs_supervisor.rs`, `tests/server_integration.rs`, `tests/obs_client_integration.rs`
- Steps: follow X1-05. `pub fn connection_params(config: &ConnectionConfig) -> Result<ObsConnectionParams>` with the exact body of `from_config`. Move the about 15 `from_config_*` unit tests. Update the 5 integration call sites (path-only edits).
- Acceptance: `src/obs` has no `crate::config` reference (R8 row deleted).
- Verify: G; `arch`; `cargo test --test obs_client_integration --test server_integration`.

#### T-206: Password policy moves to `config/secrets.rs`
- Findings: X1-28, L07-04, X2-17
- Size: S. Depends: T-205. Parallel: W2. Contract: no (messages byte-identical)
- Files: `src/config/secrets.rs` (new), `src/support/validation.rs`, `src/config/schema.rs`, `src/cli/router.rs`, `src/server/supervisor/connection_params.rs`
- Steps: move `PasswordConfigError`, `config_field_message`, `resolve_connection_password`, `MAX_PASSWORD_LENGTH` and the password tests. Collapse the duplicated password -> `ConfigInvalid` mapping (L07-04) into one fn in `secrets.rs`. Do not leave a re-export in `support` (it would break R1).
- Acceptance: `support` has no config vocabulary; the mapping exists once.
- Verify: G; `arch`; `cargo test --lib -- config:: support::validation`; `cargo test --test obs_client_integration`.

#### T-207: `reconnect_policy` moves to `server/supervisor/reconnect_policy.rs`
- Findings: X1-06, L07-22
- Size: S. Depends: T-205 (creates `supervisor/mod.rs`). Parallel: W2. Contract: no
- Files: `src/runtime/reconnect_policy.rs` -> `src/server/supervisor/reconnect_policy.rs`, `src/runtime/mod.rs`, `src/server/obs_supervisor.rs`
- Steps: `git mv`; no shim (no external user); update `obs_supervisor.rs:16`.
- Acceptance: `runtime` imports only `support`/`platform` (R10 row deleted).
- Verify: G; `arch`; `cargo test --lib reconnect_policy`; `cargo test --test server_integration`.

#### T-208: `service/hints.rs`; drop the dead `ServerOptions.headless`
- Findings: X1-26, L03-28, L07-15, L05-17 (headless part)
- Size: S. Depends: T-002. Parallel: W2. Contract: no (hint text identical)
- Files: `src/service/hints.rs` (new), `src/service/systemd_user_service.rs`, `src/tui/widgets/connection.rs`, `src/cli/client_commands.rs`, `src/server/options.rs`, `src/cli/router.rs`
- Steps:
  1. Move `SYSTEMCTL_ENABLE_HINT` plus the duplicated start/install/enable hint lines (`client_commands.rs:21-29`, `connection.rs:36-45`) into `service/hints.rs` as named consts. User-facing sentences stay behind `t!`; only the command strings are consts. `systemd_user_service` re-exports them.
  2. Remove the `headless` field from `ServerOptions`. Keep the CLI flag and its router use (`router.rs:241`).
- Acceptance: `tui` imports only `service::hints` (R13 row deleted); the hint is defined once.
- Verify: G; `arch`; `cargo test --test tui_widget_rendering --test cli_integration`.

#### T-209: Close the top-level cycle
- Findings: X1-01
- Size: S. Depends: T-201..T-207. Parallel: none. Contract: no
- Files: `tests/architecture_boundaries/rules.rs`
- Steps: flip `top_level_graph_is_acyclic` from ratchet to hard assertion. Confirm R6-R10 have no remaining rows.
- Acceptance: the top-level graph is a DAG.
- Verify: G; `arch`.

**Checkpoint W2:** zero top-level SCCs; `KNOWN_VIOLATIONS` holds only TUI-internal, `obs::state` and ACL (R20) rows, plus the R11 `service -> domain::errors` rows if the error-kernel alias from section 3.2 was not used; CLAUDE.md module table mentions `platform`.

---

### Wave 3: Split god files along boundaries

Rules for every task in this wave:
- Pure moves. No item renamed unless the task says so. No behavior change. No wire change.
- Directory module with a `pub use` facade at the old path (`git mv x.rs x/mod.rs` first, then cut submodules), one commit per submodule.
- Tests move with their items. Sibling `tests.rs` files are allowed (C25).
- New submodule visibility: `pub(super)` / `pub(crate)` at most, unless the item was `pub` before.
- Add a rule row in `rules.rs` for each new directory (for example R15 for `tui/model/**`).
- Re-key `KNOWN_VIOLATIONS` rows in the same commit when a moved file carries them, keeping the original fixing task id (section 3.2, "Re-keying on moves"). Without this the ratchet fails on the first `git mv`.
- Logic steps inside a W3 task (T-312 `Other` removal, T-314 steps 2 and 4, T-325 step 3, T-303 L04-10, T-332 L02-17) get their own commit after the pure-move commits, each with a test first.
- One god file per PR.

Parallel lanes: 3A IPC (T-301 -> T-302 -> T-303 -> T-304), 3B Server (T-305 || T-306 -> T-307 -> T-308 -> T-309 -> T-310 -> T-311), 3C OBS (T-312 -> T-313; T-315 -> T-314; T-316), 3D TUI state (T-320 -> T-321 -> T-322 -> T-323 -> T-324 -> T-325 -> T-326 -> T-327), 3E TUI control (T-330, T-331 -> T-332 -> T-333 -> T-334; after T-321), 3F TUI presentation (T-340 -> T-341; T-342..T-346), 3G Edge (T-350 -> T-351; T-352..T-354).
Hot spots: `tui/model.rs` (3D is serial; 3E/3F tasks that touch the model wait for the matching 3D step). Also `server/command_executor.rs` (3B is serial).

#### 3A IPC

##### T-301: `ipc/protocol.rs` -> `ipc/protocol/` facade
- Findings: L04-01, X1-08, L04-23, L08-21 (protocol tests part)
- Size: L. Depends: T-008, T-009. Parallel: 3B-3G. Contract: no (wire byte-identical)
- Files: `src/ipc/protocol/{mod,limits,envelope,command,topic,token,events,replies,error_code}.rs`
- Steps: follow the L04 move table (section 4) exactly. The cross-type golden wire tests stay as an inline `#[cfg(test)] mod tests` in `protocol/mod.rs`. Each submodule keeps its own tests. Delete the redundant `_obsctl_error_variant_guard` (L04-23); keep the `OBSCTL_ERROR_VARIANT_COUNT` assertion next to the `ObsctlError -> PublicErrorCode` mapping in `error_code.rs`. `MAX_IPC_LINE_BYTES` stays in `limits.rs`.
- Acceptance: every `crate::ipc::protocol::X` and `obsctl_rs::ipc::protocol::X` path compiles; no file > 400 prod lines; README IPC tables unchanged.
- Verify: G; `cargo test --lib ipc::protocol`; `cargo test --test ipc_integration --test cli_integration --test server_integration`.

##### T-302: Split `ipc/session.rs` into `broadcast.rs` + `dispatch.rs`
- Findings: L04-27
- Size: S. Depends: T-301. Parallel: 3B-3G. Contract: no
- Files: `src/ipc/{broadcast,dispatch,session,mod}.rs`, `src/ipc/unix_server.rs`
- Steps: `BroadcastHub` + `BROADCAST_CAPACITY` -> `broadcast.rs`; `CommandDispatch` + `CommandLanes` -> `dispatch.rs`; `SessionSubscriptions` -> private in `unix_server`. `session.rs` becomes a shim (`pub use super::{broadcast::*, dispatch::*};`), deleted in T-415.
- Acceptance: `session.rs` contains only re-exports.
- Verify: G; `cargo test --lib ipc::`; `cargo test --test ipc_integration --test server_integration`.

##### T-303: `ipc/socket_path` -> `socket_path/{mod,policy,lifecycle}`
- Findings: L04-09, L04-08, L04-10, L07-07 (`ensure_socket_file` part), X2-18 (mixed socket module part)
- Size: M. Depends: T-203, T-302. Parallel: 3B-3G. Contract: no (Display text byte-identical)
- Files: `src/ipc/socket_path/{mod,policy,lifecycle}.rs`, `src/ipc/unix_server.rs`, `src/support/fs.rs`, `src/server/daemon.rs`
- Steps:
  1. `mod.rs` re-exports `crate::platform::socket_path::*` plus the policy and lifecycle items.
  2. `policy.rs`: `ensure_private_socket_parent`, `ensure_socket_file` (moved from `support/fs.rs:132-141`, replacing the wrapper), `socket_parent_is_private`, `check_socket_path`, and `bind_private_listener` (bind-time policy from `unix_server.rs:42-54, 69-75`; L04-08).
  3. `lifecycle.rs`: `prepare`, `cleanup`, `try_remove_stale_socket` (drop the redundant `validate_socket_path` call, L04-10), `remove_socket_file_if_stale`, `SocketFileValidation`. Replace `Result<(), String>` with `SocketPrepareError` whose `Display` is byte-identical (L04-09).
- Acceptance: `unix_server` has no bind policy left; the daemon error texts are unchanged (assert in a test).
- Verify: G; `cargo test --lib socket_path`; `cargo test --test ipc_integration --test server_integration`.

##### T-304: `ipc/unix_server.rs` -> `unix_server/{mod,connection,handlers,writer}`
- Findings: L04-07, X2-24
- Size: M. Depends: T-303, T-102, T-108. Parallel: 3B-3G. Contract: no
- Files: `src/ipc/unix_server/{mod,connection,handlers,writer}.rs`
- Steps: follow the L04 move table: `IpcServer` + accept loop -> `mod.rs`; `run_session`, `forward_broadcast`, `log_frame_error`, `SessionSubscriptions` -> `connection.rs`; handlers -> `handlers.rs` with a `SessionContext` parameter object that replaces the handler data clump (L04-07); `SessionWriter` -> `writer.rs`.
- Acceptance: no fn takes more than 4 parameters; `ipc::unix_server::IpcServer` is unchanged.
- Verify: G; `cargo test --lib ipc::unix_server`; `cargo test --test ipc_integration --test server_integration`.

#### 3B Server

##### T-305: `server/state_store.rs` -> `server/state/`
- Findings: X1-12, L05-05, X3-22, L05-23 (R19 row goes live)
- Size: M. Depends: T-007, T-009, T-104. Parallel: 3A, 3C-3G. Contract: no
- Files: `src/server/state/{mod,projection,reducer,refresh_model,metrics}.rs`, `src/server/mod.rs`
- Steps: follow the L05 move table (section 4.4, state rows). `StateStore` with `commit` and the generation fence stays in `mod.rs` verbatim, comments included. Shim `pub mod state_store { pub use crate::server::state::*; }`. Reducer tests become sync unit tests on `&mut ObsSnapshot`. Add the R19 row.
- Acceptance: `projection`, `reducer`, `refresh_model` and `metrics` import no `tokio`; `mod.rs` < 350 prod lines.
- Verify: G; `arch`; `cargo test --lib server::state`; `cargo test --test server_integration`.

##### T-306: `ObsLink` owns the OBS client slot and the reconnecting flag
- Findings: X1-17, L05-06 (ObsLink part)
- Size: M. Depends: T-003, T-101. Parallel: T-305. Contract: no
- Files: `src/server/shared/{mod,obs_link}.rs` (new), `src/server/{command_executor,obs_supervisor,snapshot_refresh,wiring}.rs`, `tests/support/daemon.rs`
- Steps: `ObsLink` wraps `Arc<Mutex<Option<ObsClient>>>` + `Arc<AtomicBool>`, with `require()` (the exact `ObsUnavailable` mapping of `require_obs`, `command_executor.rs:867-873`), `install`, `clear`, `set_reconnecting`, `is_reconnecting`. Keep `Ordering::Relaxed` and the store/install order exactly (96a1236). Replace the fields in `CommandExecutorConfig`, `ObsSupervisorConfig` and `SnapshotRefresher`. `DaemonServices::build` constructs it once.
- Acceptance: no raw `Arc<Mutex<Option<ObsClient>>>` or `Arc<AtomicBool>` outside `shared/obs_link.rs`.
- Verify: G; `cargo test --lib server::`; `cargo test --test server_integration`.

##### T-307: `ConfigStore`: one config read-modify-write path, lock order in a type
- Findings: L05-07, L05-06 (ConfigStore part), X4-09 (rest), X2-26
- Size: M. Depends: T-306, T-105. Parallel: T-305. Contract: no
- Files: `src/server/shared/config_store.rs` (new), `src/server/command_executor.rs`, `src/server/wiring.rs`, `tests/support/daemon.rs`
- Steps: `ConfigStore { config: Arc<Mutex<Config>>, path, file_lock: Mutex<()> }` with `edit(|cfg| ..) -> Result<..>`, `reload()` and `install(new, &StateStore)` (reprojects; absorbs T-105's inline fix). Move `edit_config_file`, `ConfigWriteBase`, `config_write_base`, `config_file_would_change` and their tests. The lock-order comment (file lock before config lock, `command_executor.rs:93-95`) moves into the type and is enforced by construction. The three RMW copies (L05-07) become calls to `edit`.
- Acceptance: one RMW implementation; `CommandExecutor` has no `config_file` / `config_path` fields.
- Verify: G; `cargo test --lib server::`; `cargo test --test server_integration`.

##### T-308: `SupervisorStatus` + coalescing `ReconnectHandle`
- Findings: L05-06 (rest), L05-16
- Size: M. Depends: T-306. Parallel: T-305. Contract: no
- Files: `src/server/shared/supervisor_link.rs` (new), `src/server/{daemon,command_executor,obs_supervisor,wiring}.rs`
- Steps: `ReconnectHandle` coalesces requests (`watch` or a capacity-1 `try_send`; no awaited send into a capacity-4 queue that replays). `SupervisorStatus` exposes the phase read by `server_status`. Test first: 10 reconnect requests while one is in flight -> at most one extra connect.
- Acceptance: the reconnect queue no longer replays.
- Verify: G; `cargo test --test server_integration`.

##### T-309: `server/supervisor/` directory
- Findings: L05-11 (event-pump placement part), X1-27
- Size: M. Depends: T-101, T-205, T-207, T-306, T-308. Parallel: 3A, 3C-3G. Contract: no
- Files: `src/server/supervisor/{mod,outcomes,connection_scope,refresh,event_pump,event_adapter,stats_poller}.rs`, `src/server/{obs_supervisor,snapshot_refresh,stats_poller,obs_event_adapter,connection_scope,mod}.rs`
- Steps: follow the L05 move table: `ObsSupervisor` + config -> `supervisor/mod.rs`; `SupervisionEnd`, `ConnectOutcome`, `DisconnectReason`, `ConnectedSession` -> `outcomes.rs`; `SnapshotRefresher` + worker -> `refresh.rs`; `spawn_event_pump` -> `event_pump.rs`; `obs_event_adapter.rs` -> `event_adapter.rs` with a module doc listing the 5 edit sites for a new OBS event (X1-27; no polymorphism); `connection_scope.rs` from T-101. Shims `obs_supervisor` and `obs_event_adapter` in `server/mod.rs` for tests.
- Acceptance: `supervisor/mod.rs` < 300 prod lines; no `server/*.rs` OBS-link files left at the top level except the shims.
- Verify: G; `arch`; `cargo test --test server_integration`.

##### T-310: Explicit supervisor phase state machine
- Findings: L05-24
- Size: M. Depends: T-309. Parallel: T-311. Contract: no
- Files: `src/server/supervisor/{mod,outcomes}.rs`, `src/server/shared/supervisor_link.rs`
- Steps: replace the `reconnecting` bool written at 5 sites with an `enum Phase { Connecting, Connected, Backoff, Stopping }` owned by `SupervisorStatus`. Read the reconnect config once (the duplicate read is in L05-24). Transitions are named methods; behavior is unchanged.
- Acceptance: no bare bool phase writes; the `server_status` output is unchanged.
- Verify: G; `cargo test --test server_integration`.

##### T-311: `CommandExecutor` -> `server/commands/`
- Findings: X1-10, L05-03, L05-13, X1-21 (server part)
- Size: L. Depends: T-007, T-012, T-307. Parallel: 3A, 3C-3G. Contract: no
- Files: `src/server/commands/{mod,args,lanes,reply,daemon_control,obs_control,config_admin,scene_profiles}.rs`, `src/server/{command_executor,command_args,command_lanes,mod}.rs`
- Steps:
  1. `git mv command_executor.rs commands/mod.rs`, `command_args.rs commands/args.rs`, `command_lanes.rs commands/lanes.rs`. Add shims `command_executor`, `command_lanes` in `server/mod.rs` (tests import them).
  2. One commit per file, split impl blocks per file, per the L05 move table rows: `reply.rs` (`serialize_result`, `warning_messages`, `log_config_warnings`; dedupe the serialize/warning helpers, L05-13; move the misattached doc comment from `serialize_result` to `scenes_hidden_by`); `daemon_control.rs`; `obs_control.rs`; `config_admin.rs` (`DumpReloadOutcome`, validate, reload, dump; the RMW mechanics are already in `ConfigStore`); `scene_profiles.rs` (handlers + `scenes_hidden_by` + lookup helpers; the pure rules move out in T-316 and T-402).
  3. `commands/mod.rs` keeps the struct, `new`, `serve`, `handle` (the exhaustive match) and nothing else.
- Acceptance: `commands/mod.rs` < 250 prod lines; each context file < 300; the handler set is unchanged (the T-007 characterization is green).
- Verify: G; `cargo test --lib server::`; `cargo test --test server_integration` after each commit.

#### 3C OBS

##### T-312: `obs/events/` module; drop `ObsEvent::Other`
- Findings: X1-24, L06-04, L06-08, X4-24
- Size: M. Depends: T-002. Parallel: 3A, 3B, 3D-3G. Contract: no
- Files: `src/obs/events/{mod,decode}.rs`, `src/obs/{client,event_decoder,mod}.rs`, `src/server/{state_store or state/*,obs_event_adapter or supervisor/event_adapter,snapshot_refresh}.rs`
- Steps: move `ObsEvent` (`client.rs:30-74`) to `events/mod.rs`; `event_decoder.rs` -> `events/decode.rs`. `client.rs` re-exports `ObsEvent` for tests. Remove the `Other` variant and its raw JSON payload: no consumer reads it (L06-08). The event loop drops unknown events at decode time (decision recorded in L06-08). Migrate server imports to `obs::events`. The `Other` removal is a logic change: give it its own commit **after** the pure move (rule 5.1). Delete its 4 match arms (`obs_event_adapter.rs:61,95,157`, `state_store.rs:486`) and its 3 test uses (`obs_event_adapter.rs:200,319,374`), and replace each test with a decoder test that asserts the unknown event is dropped (critic addition).
- Acceptance: no `client <-> event_decoder` file cycle; `ObsEvent` has no catch-all variant.
- Verify: G; `arch`; `cargo test --lib obs::`; `cargo test --test obs_client_integration --test server_integration`.

##### T-313: Split `obs/client.rs` into identify / transport / pending
- Findings: L06-05, L06-06
- Size: M. Depends: T-312. Parallel: 3A, 3B, 3D-3G. Contract: no
- Files: `src/obs/{client,identify,transport,pending}.rs`, `src/obs/events/decode.rs` (decoder tests move here)
- Steps: follow the L06 move table: `ES_*`, `EVENT_SUBSCRIPTIONS`, `read_hello`, `build_identify`, `await_identified` + 3 tests -> `identify.rs`; `WsSink`, `WsStream`, `decode_frame`, `read_ws_message`, `encode_request` -> `transport.rs`; the pending-map operations -> `PendingRequests` in `pending.rs` (L06-06; replace the magic numbers with named consts); about 280 lines of decoder tests -> `events/decode.rs`.
- Acceptance: `client.rs` < 250 prod lines; `client.rs` keeps the `handshake()` entry point.
- Verify: G; `cargo test --lib obs::`; `cargo test --test obs_client_integration`.

##### T-314: OBS response ACL: `obs/responses/` + `obs/queries.rs`
- Findings: X1-09, L06-03, L05-09, L05-18 (step 2: request failure vs malformed response), L05-21, L05-23 (R20 rows deleted)
- Size: L. Depends: T-309, T-311, T-315. Parallel: 3A, 3D-3G. Contract: no (every `warn!` text identical; it is user-visible on the logs topic)
- Files: `src/obs/responses/{mod,names,stats}.rs`, `src/obs/queries.rs`, `src/obs/{validation,state,mod}.rs`, `src/server/supervisor/{refresh,stats_poller}.rs`, `src/server/commands/{obs_control,config_admin}.rs`, `tests/architecture_boundaries/rules.rs`
- Steps:
  1. Pure decoders in `responses/` (`Value -> typed`): `scene_list`, `current_program_scene` (incl. token validation), `input_names`, `named_listing(kind)`, `output_status -> OutputStatus { active, bytes, duration_ms }`, `input_mute`, `input_volume` (filtered by `domain::volume::is_valid_multiplier`). `extract_resource_names` and `extract_string_array` -> `responses/names.rs`. `ObsStats::from_response` -> `responses/stats.rs::decode_stats` (its 2 tests move too).
  2. `queries.rs`: async typed reads on `&ObsClient` that combine request + decode, and distinguish `RequestFailed` from `MalformedResponse` (L05-18 step 2).
  3. Rewrite `refresh.rs` `fetch_*`, `stats_poller.rs:60-102`, `obs_control` toggle (`command_executor.rs:350-365`) and the `config_admin` dumpable resources (`:414-424`) on top of `queries`. The server keeps the fail-vs-degrade policy.
  4. Replace the `Listing.current` sentinel `""` with `Option<String>` (L05-21 step 1). Re-inline `checked_name` in `required_string_array` (L05-21 step 2, in `commands/args.rs`).
  - Commit split (critic addition): steps 1, 3 and 5 are moves and rewires with identical behavior. Steps 2 (`RequestFailed` vs `MalformedResponse`) and 4 (`Option` instead of the `""` sentinel) change logic. Each goes in its own commit with a test first. If step 2 changes any `logs`-topic text, it leaves this PR and becomes a separate behavior PR.
  5. R20: delete the ratchet rows. Add a guard that fails if `src/server/**` contains a string literal from `KNOWN_OBS_KEYS` (`sceneName`, `outputActive`, `inputVolumeMul`, `inputMuted`, `currentProgramSceneName`, `outputBytes`, `outputDuration`, ...).
- Acceptance: no obs-websocket key literal in `src/server`; `outputActive` is parsed once.
- Verify: G; `arch`; `cargo test --lib -- obs:: server::`; `cargo test --test server_integration --test obs_client_integration`.

##### T-315: One resource-name rule
- Findings: X1-20, L06-20, L07-28, L06-13
- Size: S. Depends: none. Parallel: all of W3. Contract: no
- Files: `src/obs/{requests,validation,event_decoder or events/decode}.rs`, `src/server/{snapshot_refresh,command_args}.rs`, `src/domain/{names,parser}.rs`, `src/cli/client_commands.rs`, `src/tui/daemon.rs`
- Steps: replace the 6 re-spelled `trim_and_validate_token_with_max_len(x, MAX_TARGET_TOKEN_LENGTH)` sites with `domain::names::checked_name`. Replace `snapshot_refresh.rs:395` with `is_valid_multiplier`. Add `domain::names::checked_target` from the 3 sanitize-helper copies (`parser.rs:425-427`, `client_commands.rs:226-228`, `tui/daemon.rs`) and use it everywhere (L06-13). Leave the event-type token and the log-level checks alone.
- Scheduling (critic addition): T-315 touches files that 3B, 3E and 3G move (`snapshot_refresh.rs`, `command_args.rs`, `tui/daemon.rs`, `cli/client_commands.rs`). Land it at the start of Wave 3, before T-309, T-311, T-334 and T-351, so it does not have to be rebased onto moved files.
- Acceptance: `grep -rn MAX_TARGET_TOKEN_LENGTH src` only in `domain/names.rs` and `support`.
- Verify: G; `cargo test --lib -- obs:: server:: domain::names`; `cargo test --test obs_client_integration --test server_integration`.

##### T-316: Scene-profile domain helpers
- Findings: L01-04, L06-11, L02-07, X1-19, X1-11 (steps 2-3), L01-05 (refactor half)
- Size: M. Depends: T-012. Parallel: all of W3 (coordinate with T-311 and T-325 on files). Contract: no (behavior pinned by T-012; the TUI keeps its current count until T-509)
- Files: `src/domain/scene_profiles.rs`, `src/config/model.rs`, `src/server/command_executor.rs` (or `commands/scene_profiles.rs`), `src/server/command_args.rs`, `src/tui/model.rs`, `src/tui/daemon.rs`, `src/ipc/protocol/limits.rs`
- Steps:
  1. `pub fn same_profile_name(a, b) -> bool` (body of `command_executor.rs:984-989`). Replace the copies in `tui/model.rs:369-376`, the executor, and `config/model.rs:110-115` (it becomes a `find` using it).
  2. `pub const MAX_HIDDEN_SCENES_PER_PROFILE: usize = 128;`. Replace `command_args.rs:66` and `tui/daemon.rs:268`; re-export from `ipc::protocol::limits` (C13).
  3. `pub fn count_scenes_hidden<'a>(scenes: impl IntoIterator<Item = &'a str>, hidden: &[String]) -> usize` (daemon algorithm). The daemon uses it. Add `pub fn stale_entries(..)` and a dedupe helper (the `command_args.rs:59-101` loop). The TUI keeps its own count for now (T-509).
     - Keep the daemon's empty-list fallback: `scenes_hidden_by` returns `hidden.len()` when the snapshot has no scenes (`command_executor.rs:966-968`). Keep it, either in the caller or by taking `&[SceneState]` / an `ExactSizeIterator`. The TUI's `scenes_matching` has the same fallback through `scene_list_known()` (`model.rs:1405-1407`), so T-509 needs it too. T-012 must pin the empty-scenes case (critic addition).
- Scheduling (critic addition): T-316 edits two hot files (`command_executor.rs` and `tui/model.rs`). Do not run it at the same time as any 3B or 3D task. Preferred slot: right after T-012, before T-311 and T-320. If T-301 has not landed yet, put the re-export in `ipc/protocol.rs`; T-301 then moves it to `limits.rs`.
- Acceptance: `same_profile_name` and the cap are each defined once; domain still imports nothing new (R4).
- Verify: G; `arch`; `cargo test --lib -- domain::scene_profiles server:: tui::model`.

#### 3D TUI state

##### T-320: `tui/model.rs` -> `tui/model/` with leaf value types
- Findings: L01-02
- Size: M. Depends: T-010. Parallel: 3A-3C, 3G. Contract: no
- Files: `src/tui/model/{mod,focus,text_field,palette,logs,meters,metrics}.rs`
- Steps: `git mv src/tui/model.rs src/tui/model/mod.rs`. Move the leaf types with their tests per the L01 move table: `FocusPanel`, `View`, `PanelCursors` -> `focus.rs`; `TextField` -> `text_field.rs`; `CommandPaletteState` -> `palette.rs`; `TuiLogEntry` -> `logs.rs`; `MeterReading` + `PEAK_*` -> `meters.rs`; `FrameCounters` -> `metrics.rs`. Re-export each from `model/mod.rs`. Add R15 for `src/tui/model/**`.
- Acceptance: `obsctl_rs::tui::model::{FocusPanel, TuiModel, TuiLogEntry, ...}` unchanged; tests unchanged.
- Verify: G; `arch`; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering --test tui_session`.

##### T-321: Break the TUI-internal cycles
- Findings: X1-14, L01-06, L02-04, L03-05, L06-16, L01-10
- Size: M. Depends: T-320. Parallel: 3F tasks that do not touch these files. Contract: no
- Files: `src/tui/action.rs` (new), `src/tui/model/{resource_index,keys}.rs` (new), `src/tui/{input,keymap,completion,app,actions,session}.rs`, `src/tui/widgets/logs.rs`, `src/tui/model/mod.rs`
- Steps:
  1. `ResourceIndex` + `ResourceKind` (`widgets/logs.rs:111-119, 203-262`) -> `model/resource_index.rs`; rename the enum to `LogResourceKind` (L03-05, L06-16). `widgets/logs` imports it from the model.
  2. `Pending` (`keymap.rs:13-33`) and `MAX_COUNT` (`input.rs:10`) -> `model/keys.rs` with `KeySequence { pending, count }` + `push_count` / `count` / `clear_pending` (L01-10). `keymap` and `input` re-export them.
  3. `TuiAction` + `SceneProfileAction` (`input.rs:12-143`) -> `tui/action.rs`. `input.rs` re-exports them for the tests.
  4. `completion::compute(input, &CompletionSource)`: the model builds `CompletionSource { scenes, audio, profiles, collections, scene_profiles }` slices; `completion.rs` stops importing `TuiModel`. Replace the inline `crate::tui::completion::compute(&input, self)` at `model.rs:708`.
  5. `spawn_session_forwarder` (`app.rs:436-455`) -> `tui/session.rs`.
  6. Flip `tui_file_graph_is_acyclic` to hard. Delete the R15 rows and the R18 `actions -> app` row. The R18 `actions -> render::half_page` row stays until T-330 (critic fix: T-330 owns it).
- Acceptance: the file graph inside `src/tui` is acyclic; the model imports no widgets, input, keymap or app.
- Verify: G; `arch`; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering --test tui_session`.

##### T-322: `ObsMirror` read model
- Findings: L01-14
- Size: M. Depends: T-321. Parallel: 3A-3C, 3G. Contract: no
- Files: `src/tui/model/{obs_mirror,navigation,mod}.rs`, `src/tui/{completion,mouse}.rs`, `src/tui/widgets/logs.rs`
- Steps: per L01-14: the private snapshot, the visible-scene cache and the resource-index cache, with `set`/`clear`/`update` and a private `rederive()`. Replace the public `clamp_cursors` with named transitions that re-derive and then reclamp through `Navigation { focus, cursors }` (`navigation.rs`). Move the trivial accessors. Keep delegators on `TuiModel` for test call sites.
- Acceptance: the caches cannot be stale (no public re-derive entry point).
- Verify: G; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`.

##### T-323: Telemetry and log sub-states
- Findings: L01-08 (move part), L01-09, L01-12 (move part), L01-13 (move part), L01-19 (move part)
- Size: M. Depends: T-322. Parallel: 3A-3C, 3G. Contract: no
- Files: `src/tui/model/{metrics,meters,logs,status_line,mod}.rs`, `src/tui/event_applier.rs`
- Steps: `StreamMetrics` (5 `RollingSeries` + baseline + `record_metric_sample` + `stream_frame_drops`) -> `metrics.rs`; `AudioMeters` (map + `record_meter_level` + `meter`) -> `meters.rs`; `LogPane { entries, scroll }` -> `logs.rs`; `StatusLine { text, since_tick }` + reveal -> `status_line.rs`; `impl From<LogEvent> for TuiLogEntry` -> a private `log_entry` fn in `event_applier.rs` (L01-19). Behavior unchanged (sampling and pruning fixes are T-505/T-506).
- Acceptance: the model `mod.rs` loses about 25 fields to 4 sub-states.
- Verify: G; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering --test tui_session`.

##### T-324: Appearance prefs, ThemePicker, DaemonLink, palette encapsulation
- Findings: L01-11, L01-07, L01-25
- Size: M. Depends: T-323. Parallel: 3A-3C, 3G. Contract: no
- Files: `src/tui/appearance.rs` (new; `AppearancePrefs` only in this task), `src/tui/model/{theme_picker,daemon_link,palette,mod}.rs`, `src/tui/{app,actions,event_applier}.rs`
- Steps:
  1. `AppearancePrefs { theme, show_icons, advanced_ui }` replaces the loose fields and the bool-pair constructor (`with_appearance(AppearancePrefs)`). `palette_prefix` -> `CommandPaletteState`.
  2. `Option<ThemePicker { cursor, origin }>` replaces `settings_cursor` + `theme_preview_origin`. `View` stays data-free.
  3. `DaemonLink` replaces `pub connected_to_daemon`. The 6 write sites in 3 files become `mark_connected` / `mark_disconnected`.
  4. `CommandPaletteState` fields become private, with a `PaletteEdit` enum. Completions are re-derived inside every edit (L01-25).
- Acceptance: no `pub` field writes to these states from controllers.
- Verify: G; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`.

##### T-325: Scene-profile editor -> `tui/model/scene_profile/`
- Findings: L01-03, L01-16, L01-20, L01-01 (closure), X1-13 (closure)
- Size: L. Depends: T-316, T-324. Parallel: 3A-3C, 3G. Contract: no
- Files: `src/tui/model/scene_profile/{mod,catalog,rows,cycle,naming,tests}.rs`, `src/tui/model/mod.rs`, `src/tui/actions.rs`, `src/tui/input.rs`, `src/tui/render.rs`, `src/tui/widgets/scene_profile.rs`
- Steps:
  1. Move the 25 `scene_profile_*` methods into `impl SceneProfileEditor` methods that take a `SceneCatalog<'a>` parameter object (scenes + profiles). `TuiModel` keeps one-line delegators with the same names.
  2. Make the editor fields private (L01-16). Add `save_step()`, which returns the save request, so `actions` stops reading editor internals.
  3. Fix the latent misuse paths in `back` / `commit_name` and split the conflated error (L01-20). Use typed `SceneProfileNameError`; messages stay identical. This step is a logic change: give it its own commit after steps 1-2, with a failing test first (critic addition).
  4. Use `domain::scene_profiles::same_profile_name` (from T-316).
- Acceptance: `model/mod.rs` <= 300 prod lines; the editor is testable without `TuiModel`.
- Verify: G; `cargo test --lib tui::model`; `cargo test --test tui_widget_rendering`.

##### T-326: `UiMode`: one precedence for input, mouse and render
- Findings: L01-17 (refactor half), L02-10 (mode part)
- Size: M. Depends: T-325. Parallel: 3A-3C, 3G. Contract: no (current precedence preserved exactly; the disconnected-screen fix is T-504)
- Files: `src/tui/model/mode.rs` (new), `src/tui/{input,mouse,render}.rs`
- Steps: `enum UiMode` + `TuiModel::mode()` encode today's precedence of `render.rs` (draw), `input.rs` (keys) and `mouse.rs`. Where the three disagree today (L02-10), pin each current outcome with a test first. `mode()` returns the render precedence, and input/mouse keep their divergent branch behind a named method with a `TODO(T-504)`.
- Acceptance: one source of mode truth; tests pin the current divergences.
- Verify: G; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`.

##### T-327: Shared TUI test fixtures
- Findings: L01-24
- Size: S. Depends: T-325. Parallel: 3E. Contract: no
- Files: `src/tui/test_support.rs` (new, `#[cfg(test)]`), test modules in `src/tui/{model,actions,mouse,completion}.rs`
- Steps: one set of same-named builders replacing the duplicated fixtures.
- Acceptance: no duplicated builder names across TUI test modules.
- Verify: G; test-list diff.

#### 3E TUI control

##### T-330: `tui/hitboxes.rs`
- Findings: L01-22, L02-09, L03-18
- Size: M. Depends: T-321. Parallel: 3F (not T-343). Contract: no
- Files: `src/tui/hitboxes.rs` (new), `src/tui/{mouse,render,actions,app}.rs`, `src/tui/widgets/which_key.rs`, `src/tui/layout.rs`
- Steps: move `HitView`, `Hitboxes`, `ListOffsets`, the `Index` impls, `panel_at`, `contains`, `inner` (renamed `content_rect`), `index_at_row` and `index_at_content_row` (`mouse.rs:23-187`), plus `half_page` (`render.rs:120-142`) as `Hitboxes::half_page`. The one-cell border rule lives once in `content_rect`. `which_key` takes its anchor `Rect` from layout, not re-derived geometry (L03-18). Shim `tui::mouse::{HitView, Hitboxes, ListOffsets}`.
- Acceptance: `actions` no longer imports `render` (R18 row deleted); the border rule is defined once.
- Verify: G; `arch`; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`.

##### T-331: `tui/app.rs` -> `tui/app/`
- Findings: L02-22 (split + unreachable `None` arm)
- Size: M. Depends: T-321. Parallel: 3D, 3F. Contract: no
- Files: `src/tui/app/{mod,options,terminal,splash,event_loop,tasks}.rs`
- Steps: follow the L02 move table rows for `app.rs`. Remove the unreachable `ipc_rx` `None` arm. `cli/router.rs` keeps `tui::app::{TuiOptions, run}`.
- Acceptance: no file > 250 prod lines.
- Verify: G; `cargo test --lib tui::`; `cargo test --test cli_integration`.

##### T-332: Grouped `TuiAction` + `tui/update/`
- Findings: L02-05, L02-23, L02-17, L02-13, L02-01 (part), X1-21 (TUI part)
- Size: L. Depends: T-325, T-330, T-331. Parallel: 3F. Contract: no
- Files: `src/tui/action.rs`, `src/tui/update/{mod,effects,palette,navigation,audio,appearance,settings,scene_profile}.rs`, `src/tui/{actions,keymap,input}.rs`, `tests/tui_widget_rendering.rs` (paths only)
- Steps:
  1. Regroup the 56 flat variants into sub-enums (`Palette(..)`, `Nav(..)`, `Audio(..)`, `Appearance(..)`, `Settings(..)`, `SceneProfile(..)`, ...). The `tui::input::TuiAction` path stays via a shim.
  2. Split `actions.rs` per the L02 move table. `dispatch` keeps one exhaustive arm per group, delegating to `update/<group>.rs`. It stays synchronous; `DaemonWork` moves to `effects.rs`.
  3. `adjust_focused_volume` returns `()` (L02-17). Replace the unused `ActionCtx` fixture in dispatch tests with `DispatchEnv` and move the model-only test (L02-23). Replace the direct public-field mutations from controllers with model methods, one field per commit (L02-13).
  4. Keep `every_action_is_classified_without_a_daemon` green after every commit.
- Acceptance: `update/mod.rs` < 200 prod lines; no update file > 300; `actions.rs` deleted (or a shim).
- Verify: G; `arch`; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`.

##### T-333: `tui/input/` split per mode
- Findings: L02-10 (rest), L02-18, L02-19, L02-01 (part)
- Size: M. Depends: T-326, T-332. Parallel: 3F. Contract: no
- Files: `src/tui/input/{mod.rs, keys/{palette,scene_profile,pending,settings,dashboard,motion}.rs, mouse/{mod,scene_profile,settings,dashboard}.rs}`, `src/tui/{input,mouse,mod}.rs`
- Steps: follow the L02 move table. `handle_key` = global Ctrl-C pass + `match model.mode()`. Dedupe the wrapper / ctrl-guard / Ctrl-C repetition (L02-18) and the right-click Esc semantics (L02-19) into `escape_action()`. Shim `tui::mouse::handle_mouse`.
- Acceptance: one routing entry per mode; no duplicated Esc logic.
- Verify: G; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`.

##### T-334: `tui/gateway/` (replaces `tui/daemon.rs` + `tui/session.rs`)
- Findings: L02-06, L01-23, L02-08, L02-01 (closure), L02-24 (rule c)
- Size: M. Depends: T-109, T-321, T-332. Parallel: 3F. Contract: no
- Files: `src/tui/gateway/{mod,session,requests,replies,palette,scene_profiles,theme_persistence}.rs`, `src/tui/{daemon,session,actions or update/*}.rs`, `tests/architecture_boundaries/rules.rs`
- Steps:
  1. Follow the L02 move table for `daemon.rs`/`session.rs`/`persist_theme_choice`. `SessionHandle` (from T-109) + `spawn_session_forwarder` -> `gateway/session.rs`.
  2. Typed `RequestError` instead of already-localized `String`. `t!` is called only in `replies.rs`.
  3. Scene-profile replies deserialize into `SaveSceneProfileResult` / `SetSceneProfileResult` (L02-08). Replace the hand-written JSON fixtures with fixtures from T-008.
  4. Add the R18 gateway/update/input rows (L02-24 rule c).
- Acceptance: `tui/daemon.rs` and `tui/session.rs` are gone (or shims); no string-key reply parsing.
- Verify: G; `arch`; `cargo test --lib tui::`; `cargo test --test tui_session --test tui_widget_rendering`.

#### 3F TUI presentation

##### T-340: `widgets/chrome.rs` -> `widgets/chrome/` + `widgets/broadcast.rs`
- Findings: L03-03
- Size: M. Depends: T-011. Parallel: 3A-3E (not T-341). Contract: no
- Files: `src/tui/widgets/chrome/{mod,frame,label,meter,text}.rs`, `src/tui/widgets/broadcast.rs`
- Steps: follow the L03 move table rows for chrome. In this task the glyph policy fns stay in `chrome/mod.rs`; they move in T-341. `chrome::x` paths are kept by the facade.
- Acceptance: no chrome file > 250 prod lines.
- Verify: G; `cargo test --test tui_widget_rendering`.

##### T-341: `Appearance` render view; chrome and splash stop taking `TuiModel`
- Findings: L03-04, L03-24
- Size: L. Depends: T-324, T-340. Parallel: 3A-3E. Contract: no
- Files: `src/tui/appearance.rs`, `src/tui/widgets/chrome/*`, `src/tui/widgets/{splash,settings,live_bar}.rs`, `src/tui/model/mod.rs`, `tests/architecture_boundaries/rules.rs`
- Steps:
  1. `Appearance { prefs: AppearancePrefs, frame: u64 }` (Copy) with `rich`, `symbol`, `glyph`, `glyph_char`, `phrase`, `typographic`, `pulse`, plus `KeyPair { advanced, plain }`. `TuiModel::appearance()` lives in the model (the arrow points model -> appearance).
  2. Migrate chrome helpers one at a time from `&TuiModel` to `Appearance`. Splash builds an `Appearance` and drops its duplicated vocabulary.
  3. Replace the flag arguments (`heading` bold, `status_dot` fancy, splash `rich`, `include_badges`) with separate fns or enums (L03-24).
  4. Add R17.
- Acceptance: `widgets/chrome/**` and `appearance.rs` import no `tui::model`.
- Verify: G; `arch`; `cargo test --test tui_widget_rendering`.

##### T-342: Layout helpers: centering, card/overlay, `pad_end`, `compute(Rect)`
- Findings: L03-10, L03-09, L03-21, L03-19
- Size: M. Depends: T-340. Parallel: 3A-3E. Contract: no (pixel-identical output; the golden master from T-011 must stay identical)
- Files: `src/tui/layout.rs`, `src/tui/widgets/chrome/{frame,text}.rs`, `src/tui/widgets/{splash,scene_profile,which_key,audio,settings}.rs`, `src/tui/render.rs`
- Steps: the 3 popup-centering implementations -> `layout::{centered_rect, centered_share}`. The 6 hand-rolled bordered blocks -> `chrome::frame::{card, overlay, render_overlay}`. `which_key::fit_to_columns` -> `chrome::text::truncate_to_cells` (grapheme-aware) + `pad_end`. `layout::compute(area: Rect, show_stats)`; make `PALETTE_ROW_HEIGHT` private.
- Acceptance: one centering function, one card builder.
- Verify: G; `cargo test --test tui_widget_rendering`.

##### T-343: `widgets/audio.rs` -> `widgets/audio/`
- Findings: L03-06
- Size: M. Depends: T-330. Parallel: 3A-3E. Contract: no
- Files: `src/tui/widgets/audio/{mod,geometry,meter,strip}.rs`, `src/tui/hitboxes.rs`
- Steps: follow the L03 move table. `geometry.rs` (`STRIP_*`, `visible_strips`, `first_visible_strip`, `strip_layout`, `strip_index_at`) is used by `hitboxes` one way. dB policy -> `meter.rs`. Rendering -> `strip.rs`.
- Acceptance: hitboxes import only `widgets::audio::geometry`.
- Verify: G; `cargo test --test tui_widget_rendering`.

##### T-344: `tui/stream_health.rs`; stats render over it
- Findings: L03-07, L03-17
- Size: M. Depends: T-340. Parallel: 3A-3E. Contract: no
- Files: `src/tui/stream_health.rs` (new), `src/tui/widgets/{stats,live_bar}.rs`, `src/tui/widgets/chrome/frame.rs`
- Steps: `Health`, thresholds, `DropStat`, `StreamHealth::assess(&ObsStats)` (pure, no ratatui) from `stats.rs:31-74, 314-357`. Split the long render. Replace the 7-parameter `drop_line` and the other long parameter lists (`panel`, `meter`, splash) with parameter objects (L03-17; `MeterSpec`, `PanelTitle`).
- Acceptance: no fn with more than 5 parameters in widgets; `stream_health.rs` imports no ratatui.
- Verify: G; `cargo test --lib tui::stream_health`; `cargo test --test tui_widget_rendering`.

##### T-345: `widgets/logs.rs` -> `widgets/logs/{mod,highlight}`
- Findings: L03-08
- Size: S. Depends: T-321. Parallel: 3A-3E. Contract: no
- Files: `src/tui/widgets/logs/{mod,highlight}.rs`
- Steps: `highlight_message` + the next-token helpers, matchers, `KeywordClass`, `KEYWORDS` and `token_style` -> `highlight.rs`. Break the 85-line tokenizer loop into named matcher fns, with identical output (the perf rewrite is T-706).
- Acceptance: identical golden output.
- Verify: G; `cargo test --test tui_widget_rendering`.

##### T-346: `tui/theme/` + `tui/color.rs`; anim/spinner primitives
- Findings: L03-22, L02-15, L02-16
- Size: M. Depends: T-106, T-340. Parallel: 3A-3E. Contract: no
- Files: `src/tui/theme/{mod,catalog,custom,tokens}.rs`, `src/tui/color.rs`, `src/tui/{anim,spinner}.rs`, `src/tui/widgets/primitives/{mod,block_font,gradient,sparkline}.rs`
- Steps: follow the L03 theme split (`custom.rs` holds `parse_hex` with the T-106 guard). `blend` -> `color.rs`. `gradient_line` -> `primitives/gradient.rs`; `ramp_line` / `sparkline*` -> `primitives/sparkline.rs`; the block font -> `primitives/block_font.rs`. Delete the dead `AnimClock::spinner` (L02-15). Shim `tui::spinner::{block_word, block_width, BLOCK_HEIGHT}` and `tui::theme::*` for the tests.
- Acceptance: `theme` no longer imports `anim`; `anim.rs` = clock + pulse only; `spinner.rs` = broadcast spinners only.
- Verify: G; `cargo test --lib tui::theme`; `cargo test --test tui_widget_rendering`.

#### 3G Edge (CLI, config, support)

##### T-350: `cli/router.rs` -> startup / logging / exit / async_runtime / commands
- Findings: L07-01 (part), X1-16, L07-14, L07-26
- Size: L. Depends: T-014. Parallel: 3A-3F. Contract: no
- Files: `src/cli/{router,startup,logging,exit,async_runtime}.rs`, `src/cli/commands/{mod,init,validate,server,tui,service}.rs`, `src/cli/{mod,client_commands}.rs`
- Steps: follow the L07 move table. One tokio runtime builder module: `async_runtime::{multi_thread, current_thread}` replaces `tokio_runtime` and `ProxyCtx::rt` (L07-14). `exit.rs` holds `GENERIC_LOCAL_FAILURE_EXIT_CODE` + `fail`, used by all three generic-failure sites (same value). Dedupe the repeated test fixtures (shim x5, exec file x6, `Cli` literal x4) into per-module helpers (L07-26). History comments rewritten as they move.
- Acceptance: `router.rs` is about 40-80 prod lines of dispatch; no file > 250 prod lines.
- Verify: G; `cargo test --lib cli::`; `cargo test --test cli_integration`.

##### T-351: `cli/proxy/` absorbs `client_commands.rs`
- Findings: L07-01 (rest), L07-19
- Size: M. Depends: T-350, T-110. Parallel: 3A-3F. Contract: no (output byte-identical)
- Files: `src/cli/proxy/{mod,request,transport,report}.rs`, `src/cli/client_commands.rs` (deleted)
- Steps: follow the L07 move table. In `report.rs`, replace the string-typed error reporting and the tuple data clump with `ReportedCode` / `EnvelopeError`, and apply redaction at one site instead of 4 (L07-19).
- Acceptance: `client_commands.rs` deleted; redaction is called once on the reporting path.
- Verify: G; `cargo test --test cli_integration`.

##### T-352: `cli/setup_wizard.rs` with injected I/O
- Findings: L07-12 (A: extraction), X2-07 (move part)
- Size: S. Depends: T-350. Parallel: 3A-3F. Contract: no
- Files: `src/cli/setup_wizard.rs` (new), `src/cli/commands/server.rs`
- Steps: move `first_time_setup`, `prompt_port` and `prompt_line` into `setup_wizard::run(path, input: &mut impl BufRead, output: &mut impl Write)`. Add unit tests over in-memory I/O. Behavior unchanged (the security fixes are T-602).
- Acceptance: the wizard is testable without a TTY.
- Verify: G; `cargo test --lib cli::setup_wizard`.

##### T-353: `support/fs.rs` -> `support/fs/` + `support/process.rs`
- Findings: L07-07, X2-25, X2-22 (log open moves into `support::fs`)
- Size: M. Depends: T-013, T-303. Parallel: 3A-3F. Contract: no
- Files: `src/support/fs/{mod,path,private_dir,atomic,executable}.rs`, `src/support/process.rs`, `src/runtime/logger.rs`
- Steps: per C27. `open_safe_log_file` / `prepare_log_parent` (`logger.rs:112-152`) -> `fs::atomic::open_append_private_no_follow` + `fs::private_dir::ensure_private_dir_created`. The facade keeps every `support::fs::X` path. Update the R22 allow-list (delete the logger row).
- Acceptance: no fs file > 200 prod lines; the logger has no no-follow open of its own.
- Verify: G; `arch`; `cargo test --lib -- support::fs runtime::logger`.

##### T-354: `config/dump.rs` -> pure merge policy + `config/backup.rs`
- Findings: L07-17 (step 1)
- Size: S. Depends: none. Parallel: 3A-3F. Contract: no
- Files: `src/config/{dump,backup,mod}.rs`
- Steps: move `write_backup` + the `backup_*` tests (`dump.rs:174-216`) to `backup.rs`. `dump.rs` keeps `ObsResources` + merge policy only. The fake-success and collision fixes are T-610.
- Acceptance: `dump.rs` does no I/O.
- Verify: G; `cargo test --lib config::`.

**Checkpoint W3:** no production file > 400 prod lines except the ones listed in section 6 as accepted (re-measure the 300-400 band listed there); `KNOWN_VIOLATIONS` has only the `obs::state` rows (fixed in T-403) and, without the alias, the R11 rows (fixed in T-401); the TUI file graph is acyclic. Owner review of the new tree against section 2.3.

---
### Wave 4: DDD ownership moves

The files now have the right shape. This wave moves concepts to the context that owns them. Moves first, logic changes after. Every task here implicitly depends on Checkpoint W3 (section 0, item 6), because the `Files` lines use post-W3 paths.

#### T-401: `src/error.rs` error kernel
- Findings: X1-23, L06-02, X4-07 (phase 1)
- Size: M. Depends: W3 checkpoint (less import churn). Parallel: T-402..T-414. Contract: no (variants, strings and mappings verbatim)
- Files: `src/error.rs` (new, from `src/domain/errors.rs` + `src/domain/result.rs`), `src/domain/{errors,result,mod}.rs`, `src/lib.rs`, imports across `src/**` (batched)
- Steps: follow X1-23 steps 1-3. Shims `domain::errors::ObsctlError` / `domain::result::Result` stay until T-415. Migrate internal imports in batches of one top-level module per commit. Write an ADR note in `docs/adr/0001-context-map.md` (T-414) listing the three deliberate variant reuses (`ObsRequestFailed` for local serialization, `ConfigInvalid` for profile not found / name taken, `ObsUnavailable` for a dead channel).
- Ratchet (critic addition): migrate `service/*` to `crate::error` and delete the R11 `service -> domain::{errors,result}` rows. If the scanner aliases `domain::{errors,result}` to `error`, keep the alias until T-415 deletes the shims, then remove it in the same PR.
- Acceptance: `ObsctlError` lives in `src/error.rs`; the variant-count guard moved with it; R3 holds.
- Verify: G; `arch`.

#### T-402: Scene-profile catalog rules on the `Config` aggregate
- Findings: L05-04, X1-11 (steps 4-6)
- Size: M. Depends: T-311, T-316. Parallel: T-401, T-403..T-414. Contract: no (error constructors and messages identical)
- Files: `src/config/scene_profile_edits.rs` (new), `src/config/mod.rs`, `src/server/commands/scene_profiles.rs`
- Steps: `impl Config { fn find_scene_profile, scene_profile_position, activate_scene_profile, clear_scene_profile, save_scene_profile(name, hidden, rename_from) -> SaveOutcome { created, renamed }, delete_scene_profile(target) -> DeleteOutcome { deleted_name, deactivated } }`. Move the closures out of `edit_config_file` calls (rename refusal, active-profile rename, create-vs-replace, delete deactivates; L05-04) plus `scene_profile_not_found` and `scene_profile_name_taken`. Handlers become: decode args -> `config_store.edit(|cfg| cfg.save_scene_profile(..))` -> reply DTO. Add sync unit tests on `Config`.
- Acceptance: `commands/scene_profiles.rs` holds no catalog rule; the rules are unit-tested without I/O.
- Verify: G; `cargo test --lib config::`; `cargo test --test server_integration`.

#### T-403: `src/snapshot/`: the published language
- Findings: X1-07, L06-10
- Size: M. Depends: T-009, T-314. Parallel: T-401, T-402, T-404..T-414. Contract: no (wire byte-identical; the T-009 golden test proves it)
- Files: `src/snapshot/{mod,scenes,audio,stats,server_status}.rs` (new), `src/obs/{state,mod}.rs` (deleted / updated), `src/lib.rs`, every importer of `obs::state` (server, tui, tests), `CLAUDE.md`
- Steps: move `ObsSnapshot`, `SceneState`, `SceneProfileState`, `AudioState` (+ `set_level*`, `clear_level`), `ObsStats` (struct only; the decoder already moved in T-314) and `ServerStatus` verbatim. Serde attributes and field order unchanged. Update all importers in the same commit; no shim at `obs::state` (C1). CLAUDE.md: the architecture table row, the sentence "`ObsSnapshot` (in `obs::state`)" and the enforced-boundaries bullet "may use `obs::state` types" all change. Delete the R13 `obs::state` ratchet rows. R8 allows `obs -> snapshot::stats` only.
- Acceptance: the `tui` tree has no `crate::obs` reference; the golden test is green.
- Verify: G; `arch`; `cargo test --test tui_widget_rendering --test tui_session --test server_integration`.

#### T-404: Palette language -> `tui/palette/` + `config/ui.rs`
- Findings: X1-15, L06-14, L06-15, L02-21, L06-25
- Size: L. Depends: T-321, T-334. Parallel: T-401..T-403, T-405..T-414. Contract: no (`Connect` folded into `Reconnect` with identical behavior; the palette word `connect` still parses)
- Files: `src/config/ui.rs` (new), `src/config/{schema,model,mod}.rs`, `src/tui/palette/{mod,command,vocabulary,tokenizer,arguments,parse,completion}.rs` (from `domain/parser.rs`, `domain/command.rs`, `tui/completion.rs`), `src/domain/mod.rs`, `src/tui/{gateway/*,app/*,model/*}.rs`
- Steps:
  1. `config/ui.rs`: `PALETTE_PREFIXES`, `DEFAULT_PALETTE_PREFIX`, `is_supported_palette_prefix`, `palette_prefix_or_default` + tests. Config stops referencing `domain::parser` (`schema.rs:66-75`, `model.rs:270`).
  2. Split `domain/parser.rs` per the L06 layout under `tui/palette/` (vocabulary, tokenizer, arguments, parse); `domain/command.rs` -> `tui/palette/command.rs`; `tui/completion.rs` -> `tui/palette/completion.rs`.
  3. `quote_argument` and the opening-quote strip move from completion into `tokenizer.rs` (L06-15, L02-21). Completion calls the tokenizer instead of re-encoding the quoting and prefix grammar.
  4. Fold `Command::Connect` into `Reconnect` (L06-25): the vocabulary maps both words to one variant.
  5. No `domain::parser` shim (no external user). R4 row: domain imports neither tui nor config.
- Acceptance: `domain/` = names, aliases, scene_profiles, volume (+ the error shims until T-415); palette round-trip tests (MEMORY.md) green.
- Verify: G; `arch`; `cargo test --lib -- tui::palette config::`; `cargo test --test tui_widget_rendering --test config_compatibility`.

#### T-405: `VolumePercent` value object
- Findings: L06-12, L01-21
- Size: M. Depends: T-404, T-311. Parallel: T-401..T-403, T-406..T-414. Contract: no (error messages identical)
- Files: `src/domain/volume.rs`, `src/tui/palette/arguments.rs`, `src/tui/gateway/requests.rs`, `src/server/commands/args.rs`, `src/cli/router.rs` or `cli/proxy/request.rs`, `src/tui/model/mod.rs`, `src/tui/update/audio.rs`
- Steps: `pub struct VolumePercent(u8)` with `TryFrom<u8>` / `FromStr` (the `<= 100` rule once), `to_multiplier`, `from_multiplier`, `stepped(delta)` (from `model.rs:1128-1133`, `DEFAULT_PERCENT`; L01-21). Replace the 7 re-checks. The optimistic TUI volume update goes through the snapshot write path in `ObsMirror` (L01-21).
- Acceptance: `<= 100` appears once.
- Verify: G; `cargo test --lib domain::volume`; `cargo test --test server_integration --test cli_integration`.

#### T-406: Alias resolution without middle-man wrappers
- Findings: L06-19
- Size: S. Depends: T-104. Parallel: W4. Contract: no
- Files: `src/domain/aliases.rs`, its callers in `src/server/commands/obs_control.rs`
- Steps: replace `resolve` / `resolve_audio` wrappers and the kind switch with `resolve(target, entries, kind)`, using `ResourceKind::numbers_rows()`.
- Acceptance: one entry point.
- Verify: G; `cargo test --lib domain::aliases`; `cargo test --test server_integration`.

#### T-407: Cross-process locked config writes; TUI theme save off the UI loop
- Findings: X1-18, L07-29, L02-12 (step 1), X4-10, X3-15, L05-20
- Size: M. Depends: T-307, T-334. Parallel: W4. Contract: no
- Files: `src/config/store.rs` (new), `src/config/{writer,mod}.rs`, `src/server/shared/config_store.rs`, `src/tui/gateway/theme_persistence.rs`, `src/tui/update/settings.rs`
- Steps:
  1. `config::store::edit_config_file(path, f: impl FnOnce(&mut Config)) -> Result<Config>`: advisory `flock` (libc, already a dependency) on `<path>.lock`, created with private permissions through `support::fs`, around read-modify-write. Document the network-filesystem caveat.
  2. `ConfigStore::edit` takes its in-process mutex first and then `edit_config_file`, inside `tokio::task::spawn_blocking` (X3-15, L05-20).
  3. TUI `persist_theme_choice` uses `edit_config_file` inside `spawn_blocking`, so there is no sync I/O in the async fn (X4-10).
  4. Test: two threads (and two processes via `assert_cmd` if feasible) editing different fields both survive.
- Acceptance: no read-modify-write of the config file outside `config::store`; no blocking fsync on tokio workers.
- Verify: G; `cargo test --lib -- config::store tui::`; `cargo test --test server_integration`.

#### T-408: `ServerMessage` constructors, `publish_state`, `into_topic_event`
- Findings: L04-03, L04-12, L05-22, L04-14
- Size: M. Depends: T-301, T-302, T-305. Parallel: W4. Contract: no
- Files: `src/ipc/protocol/envelope.rs`, `src/ipc/broadcast.rs`, `src/server/state/mod.rs`, `src/ipc/unix_server/handlers.rs`, `src/server/commands/*`, `src/cli/proxy/transport.rs`, `src/tui/{gateway/*,event_applier}.rs`, `src/ipc/unix_client.rs`
- Steps: `ServerMessage::success(id, value)`, `failure(id, ErrorPayload)` and `into_outcome()` replace the about 8 hand-built `Response` sites (L04-03). `ServerMessage::state_event<T: Serialize>` + `BroadcastHub::publish_state<T>`. `publish(topic, msg)` becomes private, so the topic is no longer stated twice (L04-12, L05-22). `ServerMessage::into_topic_event()` moves payload decoding out of `tui/event_applier` (L04-14).
- Acceptance: no `ServerMessage::Response { .. }` literal outside `envelope.rs`; `StateStore` builds no envelope.
- Verify: G; `cargo test --lib ipc::`; `cargo test --test ipc_integration --test server_integration --test tui_session`.

#### T-409: Typed reply DTOs (stage 1, no wire change)
- Findings: L05-12 (stage 1), L04-17
- Size: M. Depends: T-008, T-311, T-408. Parallel: W4. Contract: no (JSON byte-identical; T-008 golden fixtures prove it)
- Files: `src/ipc/protocol/{replies,error_code}.rs`, `src/server/commands/{daemon_control,obs_control,config_admin,scene_profiles,reply}.rs`, `src/cli/proxy/report.rs`
- Steps: `MessageReply { message }`, `ObsStatusReply { connected, current_scene, obs_studio_version, obs_websocket_version, last_error }`, `ValidateConfigReply { valid, warnings }`, `ReloadConfigReply { message, warnings }`, with the same field names and order as the current `json!`. Return them through `serialize_result`. `ErrorPayload::public_code()` / `exit_code()` accessors; `from_code` doc-hidden (L04-17).
- Acceptance: no `json!` reply in `server/commands/*`; golden fixtures unchanged.
- Verify: G; `cargo test --lib ipc::protocol`; `cargo test --test server_integration --test cli_integration`.

#### T-410: `CommandOutcome` dispatch port
- Findings: L04-04, L04-05, X4-19 (unix_server part)
- Size: M. Depends: T-408, T-311. Parallel: W4. Contract: no
- Files: `src/ipc/dispatch.rs`, `src/ipc/unix_server/handlers.rs`, `src/server/commands/{mod,lanes}.rs`, `tests/ipc_integration.rs`, `tests/cli_integration.rs`
- Steps: `CommandDispatch` replies with `CommandOutcome = Result<Value, ErrorPayload>` instead of a whole `ServerMessage`. The handler wraps it with the request id, so `sanitize_response_id` and its unreachable third check go away (L04-05), as does the "malformed state-init" defensive path. Replace the `Result<(), ()>` channel with a named `ExecutorGone` error (X4-19).
- Acceptance: the executor cannot produce a response with a foreign id by construction.
- Verify: G; `cargo test --test ipc_integration --test cli_integration --test server_integration`.

#### T-411: Server log targets; `log_obs_event` through `ServerLog`
- Findings: L05-11 (rest), L05-18 (step 1)
- Size: S. Depends: T-309. Parallel: W4. Contract: no (log target strings identical; pin them with a test)
- Files: `src/server/log_relay.rs`, `src/server/supervisor/{event_adapter,mod}.rs`, `src/server/{daemon}.rs`, `src/server/commands/*`
- Steps: `log_relay::targets` holds the wire log-target constants plus a pin test. `log_obs_event(&ServerLog, ..)` replaces direct `hub.publish_log`. A connect failure is logged once (L05-18 step 1).
- Acceptance: no wire target literal outside `log_relay.rs`.
- Verify: G; `cargo test --lib server::log_relay`; `cargo test --test server_integration`.

#### T-412: IPC API trims
- Findings: L04-11, L04-16, L04-19
- Size: S. Depends: T-302, T-301. Parallel: W4. Contract: no
- Files: `src/ipc/{socket_path/mod,protocol/error_code,broadcast,unix_client,codec}.rs`, `src/cli/proxy/transport.rs`, `src/tui/gateway/session.rs`, `tests/server_integration/*`
- Steps: remove the middle-man wrappers (`next_request_id`, `parse_*`, `subscribe_*`, `send_command_within_timeout`), or narrow their visibility (L04-11). `IpcClient::subscribe_topics(&[Topic])`; callers migrate (L04-16). `codec::encode` gets a doc note that it bypasses the frame cap, or `#[doc(hidden)]` (L04-19).
- Acceptance: no public fn that only forwards.
- Verify: G; `cargo test --lib ipc::`; `cargo test --test server_integration --test ipc_integration`.

#### T-413: Shared CLI/TUI command-to-wire mapping (optional)
- Findings: L02-14
- Size: M. Depends: T-351, T-334, T-404. Parallel: W4. Contract: no
- Files: `src/cli/proxy/request.rs`, `src/tui/gateway/requests.rs`, optional new `src/ipc/requests.rs`
- Steps: if the two tables still map the same domain intents after T-404, extract one `CommandPayload` builder per intent into `ipc::protocol::command` constructors (preferred over a new `src/client/` module). Otherwise record "kept separate: different vocabularies" in the PR and close.
- Acceptance: either one mapping or a recorded decision.
- Verify: G; `cargo test --test cli_integration`; `cargo test --lib tui::`.

#### T-414: Context-map ADR
- Findings: X1-21 (step 1)
- Size: S. Depends: T-403. Parallel: W4. Contract: no
- Files: `docs/adr/0001-context-map.md` (new), `CLAUDE.md` (architecture section link)
- Steps: record section 2.1 (contexts, subdomain classes, relationships), the rule table summary, the workspace revisit triggers (section 7) and the error-variant reuse decisions from T-401.
- Acceptance: the ADR matches the code; CLAUDE.md links it.
- Verify: docs only; G unaffected.

#### T-415: Narrow visibility; delete shims
- Findings: X1-25, L02-25, X4-14, L05-14 (shim removal)
- Size: M. Depends: every other W3/W4 task. Parallel: none. Contract: no (library paths are not a public contract; the binary is unchanged)
- Files: `src/lib.rs`, `src/{server,obs,tui,ipc,config,domain}/mod.rs`, `tests/**` imports
- Steps:
  1. Migrate test imports to the new paths, then delete every shim listed in sections 2.3 and 3 (`server::{state_store, command_executor, command_lanes, obs_supervisor, obs_event_adapter, client_registry}`, `config::paths`, `domain::{errors, result}`, `ipc::session`, `tui::{mouse, input::TuiAction, spinner::block_word}`).
  2. `pub(crate)` for modules with no integration-test user (grep `tests/`): `cli`, `localization`, `runtime`, `service`, `support`, `server::{log_relay, ...}`, `obs::validation`, `tui::{anim, series, render, update, gateway}`.
  3. Fix every `dead_code` warning that surfaces: delete, or `#[cfg(test)]` (X4-14 list: dead `obs::protocol` items, `DumpConfigFailed` never constructed (handled in T-803), ...).
- Acceptance: no shim left; G green with `-D warnings`.
- Verify: G; `arch`.

**Checkpoint W4:** `KNOWN_VIOLATIONS` is empty; every rule R1-R22 is hard; CLAUDE.md architecture table matches section 2.3; ADR merged. Owner review.

---

### Wave 5: Smell cleanup and UX fixes

Every visible change (colour, glyph, text, key behavior) is its own PR with a failing test written first. Every user string goes through `t!`, with keys in `locales/en.yml` and `contrib/locales/uk.yml`.

#### T-501: Dead-code batch
- Findings: L01-15, L03-20, L06-09, L07-08
- Size: S. Depends: T-415 (rustc can see dead code once modules are narrowed). Parallel: W5. Contract: no
- Files: `src/tui/model/*` (`server_status`, test-only `move_up/down`), `src/tui/widgets/connection.rs` (`render`; maintainer approval required), `src/obs/protocol.rs`, `src/support/fs/*`, `src/service/systemd_user_service.rs`, `src/lib.rs`
- Steps: delete each item after a grep over `src` and `tests`. Non-unix `cfg` branches that fail open (L07-08) become one crate-level `#[cfg(not(unix))] compile_error!` in `lib.rs`.
- Acceptance: the items are gone; the build is unix-only by explicit statement.
- Verify: G.

#### T-502: Comment rot
- Findings: L03-26, L04-25, L07-21
- Size: S. Depends: none (do most of it inside the move commits). Parallel: W5. Contract: no
- Files: any file still holding "used to / previously / earlier version" comments, stale line references or orphan docs
- Steps: rewrite each as a present-tense invariant, or delete it. `grep -rniE "used to|previously|earlier version|no longer" src` must return only real invariants.
- Acceptance: the grep is clean.
- Verify: G.

#### T-503: `StatusLine` severity instead of an `"error"` text prefix
- Findings: L03-02, L01-12 (rest)
- Size: M. Depends: T-323, T-334. Parallel: W5. Contract: yes (user-visible colour/icon; locale comment). Change set: `locales/en.yml` (remove the coupling comment at about 265-267), `contrib/locales/uk.yml`, widget tests
- Files: `src/tui/model/status_line.rs`, `src/tui/widgets/command_palette.rs`, `src/tui/app/*`, `src/tui/gateway/replies.rs`, `src/tui/update/*`
- Steps: follow L03-02, using `model/status_line.rs` (C20). The interim `set_last_result` keeps the `starts_with("error")` classification while producers migrate to `set_error` / `set_ok`. Then delete the fallback.
- Acceptance: an error line without an "error" prefix, and a uk-locale error, both render with the danger colour and a distinct icon pair.
- Verify: G; `cargo test --test tui_widget_rendering`.

#### T-504: Disconnected screen: keys match what is drawn
- Findings: L02-11, L01-17 (behavior)
- Size: S. Depends: T-326, T-333. Parallel: W5. Contract: no (behavior fix; README keys section if documented)
- Files: `src/tui/model/mode.rs`, `src/tui/input/keys/disconnected.rs` (new), `src/tui/input/mod.rs`, `src/tui/render.rs`
- Steps: tests first. On the disconnected screen, `:` does not open an invisible palette, which-key does not open, and dashboard commands (`r` -> ReloadConfig) are not sent. Only retry, quit and help are active. Remove the `TODO(T-504)` branches from T-326.
- Acceptance: the input precedence equals the render precedence in every mode.
- Verify: G; `cargo test --lib tui::`; `cargo test --test tui_widget_rendering`.

#### T-505: Sample metric history per stats poll; drop the write-only `frame_time_history`
- Findings: L01-18, X3-06, L01-08 (behavior part)
- Size: S. Depends: T-323. Parallel: W5. Contract: no
- Files: `src/tui/model/{metrics,mod}.rs`, `src/tui/event_applier.rs`
- Steps: test first (a burst of 10 volume state pushes with unchanged stats adds 0 samples). Sample only when the stats generation or timestamp changes. Delete `frame_time_history`, which is write-only.
- Acceptance: sparklines advance once per poll.
- Verify: G; `cargo test --lib tui::model`.

#### T-506: Prune audio meters; use `VecDeque` for queues
- Findings: L01-13 (behavior), X3-20
- Size: S. Depends: T-323. Parallel: W5. Contract: no
- Files: `src/tui/model/{meters,logs}.rs`, `src/tui/series.rs`
- Steps: drop meter entries for inputs no longer in the snapshot (on snapshot apply). The log buffer and `RollingSeries` become `VecDeque`.
- Acceptance: the meter map size is bounded by the input count.
- Verify: G; `cargo test --lib tui::`.

#### T-507: Frame scheduler; ignored events do not redraw
- Findings: X3-07, L01-19 (behavior)
- Size: M. Depends: T-331. Parallel: W5. Contract: no
- Files: `src/tui/app/{frame_scheduler,event_loop}.rs`, `src/tui/event_applier.rs`
- Steps: `event_applier` returns `Redraw::{Yes, No}`; ignored event variants return `No`. `FrameScheduler` = dirty flag + minimum frame interval (for example 16 ms); the loop draws at most once per interval.
- Acceptance: one volume event leads to at most one redraw; an ignored event leads to none.
- Verify: G; `cargo test --lib tui::`.

#### T-508: Daemon effects off the UI loop
- Findings: L02-02, X3-08, X3-24, X4-19 (TUI part)
- Size: L. Depends: T-332, T-334, T-407. Parallel: W5. Contract: no (documented: replies may arrive out of order; the status line shows the last one)
- Files: `src/tui/update/effects.rs`, `src/tui/gateway/worker.rs` (new), `src/tui/app/{event_loop,tasks}.rs`, `src/tui/gateway/session.rs`
- Steps: follow L02-02 steps 1-7 with `gateway/worker.rs` as the sequential executor (X3-08 perform/apply split). It reuses one `IpcClient` connection across commands (X3-24), and the volume debouncer sends through it. `String` error channels become typed (X4-19).
- Acceptance: a 30 s daemon stall does not freeze keys, redraw or Ctrl-C (test with a fake daemon that never answers + paused clock).
- Verify: G; `cargo test --lib tui::`; `cargo test --test tui_session`.

#### T-509: TUI hidden count matches the daemon
- Findings: L01-05 (behavior), X1-11 (divergence fix)
- Size: S. Depends: T-316, T-325. Parallel: W5. Contract: no (UI count only)
- Files: `src/tui/model/scene_profile/rows.rs` (or `catalog.rs`)
- Steps: replace `scenes_matching` with `domain::scene_profiles::count_scenes_hidden`. Flip the T-012 test `picker_counts_duplicate_spellings_twice_currently` to the new expectation.
- Acceptance: `hidden: ["Main","main"]` shows "1 hidden" in the picker and in the daemon reply.
- Verify: G; `cargo test --lib tui::model`.

#### T-510: ASCII-mode correctness
- Findings: L03-11, L03-14, L03-15, L03-25
- Size: M. Depends: T-341. Parallel: W5. Contract: yes (rendered text in ASCII mode; locale keys). Change set: `locales/en.yml`, `contrib/locales/uk.yml`, widget tests
- Files: `src/tui/appearance.rs`, `src/tui/widgets/{scene_profile,command_palette,which_key}.rs`, `src/tui/widgets/chrome/frame.rs`, `src/tui/gateway/replies.rs`, `src/tui/update/*`
- Steps: (a) carets and arrows use the `symbol` switch (icons), not `glyph` (advanced UI) (L03-11). `KeyPair` enforces the `_ascii` key pairing; add a guard row if feasible. (b) Palette results contain no Unicode in ASCII mode (L03-14). (c) Focus in ASCII mode gets a non-colour cue (`ASCII_BORDER_FOCUSED`) (L03-15). (d) Remove the overlapping typographic-over-`_ascii` fallbacks (L03-25). One commit per item, each test first.
- Acceptance: no non-ASCII char in any widget buffer when `rich_ui = false` (one state-matrix assertion).
- Verify: G; `cargo test --test tui_widget_rendering`.

#### T-511: User-facing literals through `t!`
- Findings: L03-12, L03-13, L07-20
- Size: M. Depends: T-340, T-351. Parallel: W5. Contract: yes (locale keys). Change set: `locales/en.yml`, `contrib/locales/uk.yml`, tests
- Files: `src/tui/widgets/{stats,live_bar,header,settings,logs,splash}.rs`, `src/cli/{router,proxy/*,args}.rs`
- Steps: replace each literal listed in L03-12 and L07-20 with a key. In the settings preview title, use `theme.display_label()` (L03-13). Add a test that renders in the `uk` locale to catch misses where feasible.
- Acceptance: `grep` for English user strings in those files is clean (clap help text excepted if the project keeps it in English; record the decision).
- Verify: G; `cargo test --test tui_widget_rendering --test cli_integration`.

#### T-512: Contrast and design tokens
- Findings: L03-16, L03-27
- Size: M. Depends: T-346. Parallel: W5. Contract: yes (visual). Change set: widget tests
- Files: `src/tui/color.rs`, `src/tui/theme/tokens.rs`, `src/tui/widgets/{settings,splash,live_bar,header}.rs`, `src/tui/widgets/chrome/label.rs`
- Steps: `luminance` / `contrast_ratio` in `color.rs`. A `muted_text(theme)` token guarantees >= 4.5:1 on `surface`, with a unit test over all 28 themes (L03-16). Replace the off-token visuals (preview selection, splash badge foreground, idle red heading, frame counter) with tokens (L03-27).
- Acceptance: the contrast test passes for every theme.
- Verify: G; `cargo test --lib -- tui::color tui::theme`.

#### T-513: Theme lookups without silent fallbacks
- Findings: L03-23
- Size: S. Depends: T-346. Parallel: W5. Contract: no
- Files: `src/tui/theme/{mod,catalog}.rs`, `src/tui/model/mod.rs`
- Steps: `Theme::index -> Option<usize>`; `by_id` returns `Option`. Callers decide the fallback explicitly and log once.
- Acceptance: no hidden default inside lookups.
- Verify: G; `cargo test --lib tui::theme`.

#### T-514: Which-key with typed keys
- Findings: L02-20
- Size: S. Depends: T-321. Parallel: W5. Contract: no
- Files: `src/tui/keymap.rs`, `src/tui/widgets/which_key.rs`
- Steps: table keys become `char`; group lookup works at any depth.
- Acceptance: no `&str` key comparisons.
- Verify: G; `cargo test --lib tui::keymap`; `cargo test --test tui_widget_rendering`.

#### T-515: Restore the terminal on panic
- Findings: L02-22 (behavior)
- Size: S. Depends: T-331. Parallel: W5. Contract: no
- Files: `src/tui/app/terminal.rs`
- Steps: install a panic hook that restores raw mode and the alternate screen before the default hook runs. Test the guard logic in-crate.
- Acceptance: a panic leaves the terminal usable.
- Verify: G; manual: inject a panic once and check the terminal.

#### T-516: Typed palette parse errors, translated
- Findings: L06-17
- Size: L. Depends: T-404. Parallel: W5. Contract: yes (user-visible text). Change set: `locales/en.yml`, `contrib/locales/uk.yml`, `localization::SUPPORTED_LOCALES` unchanged, tests
- Files: `src/tui/palette/{error,parse,arguments}.rs`, `src/tui/gateway/{palette,replies}.rs`
- Steps: `enum PaletteParseError { .. }` replaces English `String`s. Presentation maps each variant to a `t!` key. Keep the English text identical in `en.yml`.
- Acceptance: no English parse-error string outside `en.yml`.
- Verify: G; `cargo test --lib tui::palette`.

#### T-517: Logger: TTY-aware ANSI, one registry build
- Findings: L07-23
- Size: S. Depends: T-353. Parallel: W5. Contract: no (journald output loses escape codes; note it in the changelog)
- Files: `src/runtime/logger.rs`
- Steps: ANSI only when stderr is a TTY. Build the registry once for the server and CLI variants.
- Acceptance: `obsctl server 2>file` contains no escape codes.
- Verify: G; `cargo test --lib runtime::logger`.

#### T-518: Localization loader hardening
- Findings: L06-23
- Size: S. Depends: T-202, T-353. Parallel: W5. Contract: no
- Files: `src/localization.rs`
- Steps: split the long loader. Cap the override file read through `support::fs::read_file_no_follow` with a size limit. Make a double init explicit (return or log instead of silent).
- Acceptance: an oversized override is rejected with a logged warning.
- Verify: G; `cargo test --lib localization`.

#### T-519: Config model hygiene
- Findings: L07-18
- Size: M. Depends: T-402. Parallel: W5. Contract: maybe (only if the legacy field changes serialization). Characterization in `tests/config_compatibility.rs` first
- Files: `src/config/{model,schema}.rs`, `tests/config_compatibility.rs`
- Steps: follow L07-18. Step 1: name the version magic number `CONFIG_VERSION`; reduce the 4 edits per top-level key with a table. Step 2, after characterization: handle the legacy `reconnect` field in `ConnectionConfig` with an explicit migration that stays compatible with the Crystal shared schema (8250acc).
- Acceptance: the Crystal round-trip fixture is unchanged.
- Verify: G; `cargo test --test config_compatibility`.

#### T-520: Lints stage 2; checked geometry casts
- Findings: X4-13 (stage 2), X4-25, X4-21
- Size: M. Depends: T-018, T-341, T-343. Parallel: W5. Contract: no
- Files: `Cargo.toml`, `src/tui/geometry.rs` (new), `src/tui/widgets/{splash,audio/*,chrome/*,stats,scene_profile}.rs`, `src/tui/anim.rs`, `src/server/supervisor/reconnect_policy.rs`
- Steps: `tui/geometry.rs` with checked ratio -> cell and midpoint helpers replaces the unchecked casts (X4-25). Fix the `u32 -> i32` wrap-capable cast in `reconnect_policy` (X4-21). Then enable the section 3.4 stage-2 lints, one per commit, each at zero hits.
- Acceptance: the `cast_*` lints are on for `src/tui`.
- Verify: G.

#### T-521: Atomic-write API without a flag argument
- Findings: L07-06, X2-16 (API part)
- Size: S. Depends: T-353. Parallel: W5. Contract: no
- Files: `src/support/fs/atomic.rs`, `src/config/{writer,backup}.rs`, `src/service/installer.rs`
- Steps: replace `write_atomic_with_temp_file(.., overwrite: bool, ..)` (long parameter list + flag) with `AtomicWrite { mode, overwrite: Overwrite::{Replace, Refuse} }` or two named fns. Remove the duplicate flush/sync in the installer.
- Acceptance: no bool parameter in the atomic-write API.
- Verify: G; `cargo test --lib -- support::fs config:: service::`.

**Checkpoint W5:** G green; the visible changes each have a test; locales updated in both files.

---
### Wave 6: Security hardening

Built on the split trust-boundary modules from W3. Each task is a behavior change with tests. Limits that users can hit are documented in README in the same PR.

#### T-601: Redact at every log sink
- Findings: X2-08, X4-20, L07-24, X2-09
- Size: S. Depends: T-411, T-353. Parallel: W6. Contract: no
- Files: `src/server/log_relay.rs`, `src/runtime/logger.rs`, `src/support/redaction.rs`, `src/cli/proxy/report.rs`, `CLAUDE.md`
- Steps: `ServerLog` redacts once and then writes the same redacted text to tracing and IPC (X2-08, X4-20). Add a `RedactingWriter` in the logger as defense in depth (L07-24). `redact_json_value` is used where JSON payloads are logged, or deleted if no such site exists; the redundant message redaction in three layers collapses to the boundary (X2-09). Redaction stays idempotent. Update the CLAUDE.md redaction paragraph if the list of entry points changes.
- Acceptance: a log line containing `password=...` is redacted in stderr, the file and the IPC logs topic (test with a captured writer).
- Verify: G; `cargo test --lib -- server::log_relay runtime::logger support::redaction`.

#### T-602: Setup wizard: hidden password, no trimming, host validated first
- Findings: L07-12 (B), X2-07
- Size: M. Depends: T-352. Parallel: W6. Contract: yes (interactive prompts). Change set: `locales/en.yml`, `contrib/locales/uk.yml`, wizard tests
- Files: `src/cli/setup_wizard.rs`, `src/config/secrets.rs`
- Steps: read the password without echo (libc termios on a TTY, falling back to a visible prompt only when stdin is not a TTY, with a warning). Stop trimming secrets. Validate the host before asking for anything else. Offer `password_env` instead of storing plaintext, with plaintext as the explicit second choice.
- Acceptance: unit tests with injected I/O; no password echoed on a TTY (manual check).
- Verify: G; `cargo test --lib cli::setup_wizard`.

#### T-603: Bound the OBS WebSocket; refuse a silent auth downgrade
- Findings: X2-10
- Size: S. Depends: T-313. Parallel: W6. Contract: no (logs + error variant reused: `ObsAuthFailed` or the existing equivalent)
- Files: `src/obs/connection.rs`, `src/obs/{client,identify}.rs`, `src/server/supervisor/mod.rs`
- Steps: `connect_async_with_config` with `max_message_size` and `max_frame_size` set to documented caps (X2-10 values). If a password is configured and OBS sends no auth block, fail the handshake instead of continuing unauthenticated.
- Acceptance: tests with the fake OBS (no-auth hello + configured password -> error; oversized frame -> error).
- Verify: G; `cargo test --test obs_client_integration`.

#### T-604: IPC session cap, write and idle timeouts, peer-credential check
- Findings: X2-03, L04-21, X2-04
- Size: M. Depends: T-304, T-108. Parallel: W6. Contract: yes (new limits). Change set: README IPC Protocol section (limits), `ipc/protocol/limits.rs`, ipc_integration tests
- Files: `src/ipc/unix_server/{mod,connection,writer}.rs`, `src/ipc/protocol/{limits,topic}.rs`, `README.md`
- Error codes (critic addition): reject with an **existing** `PublicErrorCode` (`SERVER_UNAVAILABLE` for the session cap; `IPC_PROTOCOL_ERROR` where a frame is sent for an idle or credential refusal; or close without a frame). A new code or `ObsctlError` variant turns this into a Wave 8 one-unit change that needs owner sign-off.
- Steps: a semaphore caps concurrent sessions (reject with a framed error). A write timeout on `SessionWriter`. An idle timeout for sessions with no subscription. `SO_PEERCRED`: refuse peers whose uid differs from the daemon uid (X2-04). Bound topic allocation before the cap check (L04-21).
- Acceptance: tests for each limit.
- Verify: G; `cargo test --test ipc_integration`.

#### T-605: Reject group-writable "private" directories
- Findings: X2-05
- Size: M. Depends: T-353. Parallel: W6. Contract: yes (setups with group-writable dirs now fail). Change set: README (directory permission requirements), error messages via `t!`, tests
- Files: `src/support/fs/private_dir.rs`, `README.md`
- Steps: `is_private_dir_metadata` requires owner == euid and no group/other write bits. Introduce a `DirTrust` result with a reason, so callers (socket parent, config dir, log dir) report which rule failed.
- Acceptance: unit tests for 0700 (accepted) and 0770 / 0775 (rejected).
- Verify: G; `cargo test --lib support::fs`; `cargo test --test ipc_integration --test config_compatibility`.

#### T-606: The snapshot always fits in one frame
- Findings: X2-06, X3-11
- Size: M. Depends: T-316, T-403, T-304. Parallel: W6. Contract: yes (config validation caps). Change set: README config section, `locales/*` for the new validation messages, `config_compatibility` + server_integration tests
- Files: `src/domain/scene_profiles.rs` (`MAX_SCENE_PROFILES`), `src/config/schema.rs`, `src/server/commands/args.rs`, `src/ipc/unix_server/writer.rs`, `README.md`
- Steps: follow X2-06 steps 1-5. Add a worst-case test: a snapshot built from the caps plus realistic scene/input counts (fake OBS `with_scenes(n)`) encodes under `MAX_IPC_LINE_BYTES`; lower the caps until it fits. An oversized `state` event publishes a warn `LogEvent` instead of disappearing (X3-11). Consider warn-only for configs above the cap in the first release.
- Acceptance: no silent drop of state events.
- Verify: G; `cargo test --test server_integration --test config_compatibility`.

#### T-607: Single-instance lock
- Findings: X2-12
- Size: M. Depends: T-303. Parallel: W6. Contract: no (a second daemon now fails fast with the existing error code)
- Files: `src/ipc/socket_path/lifecycle.rs` (`InstanceLock`), `src/server/daemon.rs`
- Steps: `flock` on `<socket>.lock`, taken before the stale-socket probe and held for the daemon lifetime. That closes the probe race. The refusal message goes through `t!` (new key in both locale files) and reuses an existing local `ObsctlError` classification. No new variant (critic addition).
- Acceptance: a second daemon on the same socket exits non-zero with a clear message; a test covers it.
- Verify: G; `cargo test --test server_integration`.

#### T-608: systemd unit: split, correct escaping, hardening
- Findings: L07-11, X2-13
- Size: M. Depends: T-112. Parallel: W6. Contract: yes (generated unit file content). Change set: README service section, installer tests
- Files: `src/service/{unit_file,systemctl,systemd_user_service,installer}.rs`
- Steps:
  1. Move only: `unit_file_content` + `quote_exec_path` -> `unit_file.rs`; the runner -> `systemctl.rs`.
  2. Verify the `\$` vs `$$` claim with `systemd-analyze verify` on a generated unit (L07-11 is PLAUSIBLE). Fix it only if confirmed.
  3. Reject non-UTF-8 exec paths instead of converting them lossily.
  4. Add hardening directives that work for user units (`NoNewPrivileges=yes`, `PrivateTmp=yes`, ... per X2-13; check each one against `systemd --user` support).
- Acceptance: `systemd-analyze verify` passes on the generated unit (manual or CI-less script).
- Verify: G; `cargo test --lib service::`.

#### T-609: Executable trust check covers owner and parent directory
- Findings: X2-14
- Size: S. Depends: T-353. Parallel: W6. Contract: no (message via `t!`)
- Files: `src/support/fs/executable.rs`
- Steps: the executable must be owned by euid or root, and its parent directory must not be group/other writable.
- Acceptance: unit tests.
- Verify: G; `cargo test --lib -- support::fs service::`.

#### T-610: Atomic-write durability; reliable backups
- Findings: X2-16 (rest), X2-15, L07-17 (steps 2-3)
- Size: M. Depends: T-521, T-354. Parallel: W6. Contract: no (backup naming documented in README)
- Files: `src/support/fs/atomic.rs`, `src/config/backup.rs`, `src/server/commands/config_admin.rs`
- Steps: the no-overwrite branch uses `link` / `O_EXCL` semantics, not check-then-rename; fsync the parent dir after rename (X2-16). Backups get collision-free names (timestamp + counter); `write_backup` returns the path it really wrote, or an error, never a fake path (L07-17, X2-15). Prune backups to N (document N).
- Acceptance: two dumps in the same second keep two backups; tests for the error paths.
- Verify: G; `cargo test --lib -- support::fs config::`; `cargo test --test server_integration`.

#### T-611: Strip control characters from untrusted text in CLI output
- Findings: X2-19
- Size: S. Depends: T-351. Parallel: W6. Contract: no (only control chars are affected)
- Files: `src/support/redaction.rs` (`strip_control_chars`), `src/cli/proxy/report.rs`
- Steps: apply to OBS-originated and daemon-originated strings in text mode. `--json` output is already escaped by serde.
- Acceptance: a scene named `"\x1b[2J"` prints harmlessly.
- Verify: G; `cargo test --test cli_integration`.

#### T-612: OBS names: no user-input trimming; one bad name does not fail the whole refresh
- Findings: X2-20
- Size: M. Depends: T-314, T-315. Parallel: W6. Contract: no
- Files: `src/obs/responses/{mod,names}.rs`, `src/obs/{requests,events/decode}.rs`
- Steps: names coming from OBS use a validator that rejects control characters but does not trim. A name that fails validation is skipped with a warning; it does not fail the refresh.
- Acceptance: the fake OBS with one bad scene name -> the other scenes still load.
- Verify: G; `cargo test --test server_integration`.

#### T-613: Remove the predictable `/tmp` fallbacks
- Findings: L05-19, X2-21
- Size: S. Depends: T-203. Parallel: W6. Contract: yes (behavior without `XDG_RUNTIME_DIR` / `HOME`). Change set: README paths section, tests
- Files: `src/platform/socket_path.rs`, `src/server/daemon.rs`, `README.md`
- Steps: without a safe runtime or config dir, fail with a clear error instead of falling back to a shared `/tmp` path that the daemon later rewrites. The message goes through `t!` (both locale files) and reuses an existing local classification. Check the README Exit Codes table against the code it produces (critic addition).
- Acceptance: a test with the env vars unset -> a clear error.
- Verify: G; `cargo test --lib platform::`; `cargo test --test cli_integration`.

#### T-614: Bounded log file
- Findings: X2-22
- Size: S. Depends: T-353, T-018. Parallel: W6. Contract: yes if a size option is added (README)
- Files: `src/runtime/logger.rs`
- Steps: size-capped rotation at open time (rotate to `.1` when the file exceeds the cap). No new dependency unless T-711 decides otherwise.
- Acceptance: the file size stays bounded across restarts.
- Verify: G; `cargo test --lib runtime::logger`.

#### T-615: Typed token and subscribe errors; consistent rejection
- Findings: L04-18, L04-20 (part a)
- Size: S. Depends: T-301, T-304. Parallel: W6. Contract: no (wire text identical; part b is T-804)
- Files: `src/ipc/protocol/{token,topic}.rs`, `src/ipc/unix_server/handlers.rs`, `src/ipc/unix_client.rs`
- Steps: typed errors replace `String`; the duplicated wire diagnostic literals become consts. Subscribe errors go through `SessionWriter::reject`, with the same bytes on the wire.
- Acceptance: no string-typed protocol error.
- Verify: G; `cargo test --lib ipc::`; `cargo test --test ipc_integration`.

**Checkpoint W6:** security changes documented in README; tests for each limit.

---

### Wave 7: Performance (measure first)

No optimisation lands without a before/after number from T-701 in the PR description. Items marked "only if measured" close as "not needed" when the numbers do not justify them.

#### T-701: Bench and soak harness
- Findings: X3-23
- Size: M. Depends: T-004. Parallel: W7. Contract: no
- Files: `Cargo.toml` (criterion dev-dep, `[[bench]]`), `benches/{broadcast_fanout,tui_render}.rs`, `tests/soak_daemon.rs` (every test `#[ignore]`), `CLAUDE.md` (how to run)
- Steps: fan-out bench (N subscribers x snapshot size), TUI render bench (log pane with K resources), soak test (reconnect loop + event flood; checks `active_connections`, task count and memory). Add tracing spans on the hot paths.
- Acceptance: `cargo bench --no-run` builds; the soak test runs with `--ignored`.
- Verify: G; `cargo bench --no-run`.

#### T-702: Encode broadcast frames once
- Findings: X3-04, X4-15, L04-22
- Size: M. Depends: T-701, T-408. Parallel: W7. Contract: no (bytes on the wire identical)
- Files: `src/ipc/broadcast.rs`, `src/ipc/unix_server/{connection,writer}.rs`, `src/server/state/mod.rs`
- Steps: `BroadcastFrame(Arc<str>)` is encoded once per publish, outside the write lock. Subscribers write the shared frame (no deep clone, no re-encode).
- Acceptance: the bench shows a reduced per-subscriber cost; golden wire tests green.
- Verify: G; `cargo bench --bench broadcast_fanout`.

#### T-703: Initial state before live events; lazy receivers
- Findings: L04-15, X3-10
- Size: M. Depends: T-304. Parallel: W7. Contract: no (documented ordering guarantee: initial snapshot first)
- Files: `src/ipc/unix_server/{connection,handlers}.rs`, `tests/ipc_integration.rs`
- Steps: create topic receivers at subscribe time, not at session start (no pre-subscribe backlog replay). Await the initial-state send inline before forwarding live broadcasts. Test: a live broadcast racing a subscribe never arrives before the initial snapshot.
- Acceptance: the ordering test is green 100 times in a loop.
- Verify: G; `cargo test --test ipc_integration`.

#### T-704: Change detection for volume and connect/disconnect
- Findings: X3-05, X3-18
- Size: S. Depends: T-305. Parallel: W7. Contract: no (fewer duplicate frames)
- Files: `src/server/state/{reducer,mod}.rs`, `src/server/supervisor/event_adapter.rs`
- Steps: `InputVolumeChanged` reports "changed" only when the value changed. `mark_connected` / `mark_disconnected` commit and broadcast only on a real change. Assert the snapshot content, not just the broadcast (CLAUDE.md).
- Acceptance: a repeated identical volume event -> 0 state frames.
- Verify: G; `cargo test --lib server::state`; `cargo test --test server_integration`.

#### T-705: Avoid needless clones and serialization under the lock
- Findings: X3-13, X3-14, L05-15
- Size: S. Depends: T-305, T-309. Parallel: W7. Contract: no
- Files: `src/server/supervisor/event_pump.rs`, `src/server/state/mod.rs`, `src/server/commands/*`
- Steps: the event pump moves the event instead of cloning it (meter vectors included). Add `StateStore::read(|s| ..)` projections so handlers stop cloning the whole snapshot to read one field. Serialize outside the write guard where `commit` allows it.
- Acceptance: bench or allocation count shows the reduction.
- Verify: G; `cargo test --test server_integration`.

#### T-706: Log highlighter in linear time
- Findings: X3-09
- Size: M. Depends: T-345, T-701. Parallel: W7. Contract: no (identical spans; the golden master proves it)
- Files: `src/tui/widgets/logs/highlight.rs`, `src/tui/model/resource_index.rs`
- Steps: bucket resource names by first byte or use one pre-built matcher, scan each line once, and merge spans without a `String` per char.
- Acceptance: the TUI render bench improves; golden output unchanged.
- Verify: G; `cargo bench --bench tui_render`; `cargo test --test tui_widget_rendering`.

#### T-707: Issue independent OBS requests concurrently
- Findings: X3-19
- Size: S. Depends: T-314. Parallel: W7. Contract: no
- Files: `src/server/supervisor/{refresh,stats_poller}.rs`
- Steps: `tokio::join!` the independent requests in a full refresh and in a stats poll. Keep the fail-vs-degrade policy.
- Acceptance: refresh latency in the soak test drops; tests green.
- Verify: G; `cargo test --test server_integration`.

#### T-708: Separate meter and discrete-event channels (only if measured)
- Findings: X3-12
- Size: S. Depends: T-702, T-701. Parallel: W7. Contract: no
- Files: `src/ipc/broadcast.rs`, `src/server/supervisor/event_pump.rs`
- Steps: only if the soak test shows discrete events lagged out by meter floods, give meters their own ring.
- Acceptance: measured improvement, or closed as not needed.
- Verify: G.

#### T-709: OBS client never blocks responses on the event channel; drop the cancel channel
- Findings: L06-07, X4-16
- Size: M. Depends: T-313. Parallel: W7. Contract: no
- Files: `src/obs/client.rs`, `src/obs/pending.rs`
- Steps: the client loop uses `try_send` for meter events (drop on full, count the drops) and keeps awaiting discrete events, or uses a separate bounded channel. Responses are never delayed behind events. Replace the cancel channel middle man by pruning closed oneshots in `PendingRequests` (X4-16).
- Acceptance: a test with a flood of meter events plus one request -> the response arrives within its timeout.
- Verify: G; `cargo test --test obs_client_integration`.

#### T-710: Refresh overlap (reproduce first)
- Findings: L05-10
- Size: M. Depends: T-309, T-701. Parallel: W7. Contract: no
- Files: `src/server/supervisor/refresh.rs`, `src/server/state/mod.rs`
- Steps: first write a test that makes the connect-path refresh and the worker overlap (gated fake responses). If the stale overwrite reproduces, route the connect-path refresh through the worker, or compare the generation before commit. If it does not reproduce, close with the test kept.
- Acceptance: the test exists; the fix only if it was red.
- Verify: G; `cargo test --test server_integration`.

#### T-711: Non-blocking file log writer (only if measured)
- Findings: X3-16
- Size: S. Depends: T-701, T-018. Parallel: W7. Contract: no
- Files: `src/runtime/logger.rs`, `Cargo.toml`
- Steps: if the soak test shows log writes stalling workers, re-add `tracing-appender` `non_blocking` (lossy = false) and hold the guard for the daemon lifetime. Otherwise close.
- Acceptance: measured, or closed.
- Verify: G.

#### T-712: Clients decode every frame twice (deferred)
- Findings: X3-21
- Size: S. Depends: T-701, T-408. Parallel: W7. Contract: no
- Files: `src/ipc/unix_client.rs`, `src/tui/event_applier.rs`
- Steps: only if the TUI render/apply profile shows decode cost: decode once into `ServerMessage` and pass the typed topic event (builds on `into_topic_event` from T-408).
- Acceptance: measured, or closed.
- Verify: G.

**Checkpoint W7:** every perf PR carries numbers; the soak test is clean (no growth in connections, tasks or memory).

---

### Wave 8: Public contract changes (owner sign-off; one unit each)

Each task changes a public contract, so it touches all of these in one PR (CLAUDE.md): `error::ObsctlError` (if needed), `ipc::protocol::PublicErrorCode`, the CLI exit-code mapping, the `--json` envelope, the README tables (Exit Codes / IPC Error Codes / IPC Protocol), `locales/en.yml` + `contrib/locales/uk.yml`, and the integration tests. The `OBSCTL_ERROR_VARIANT_COUNT` assertions must be updated deliberately. No task starts without a written owner decision in the issue or PR.

#### T-801: Structured replies; CLI renders them through `t!` (stage 2)
- Findings: L05-12 (stage 2)
- Size: M. Depends: T-409, T-351. Contract: yes (new reply fields, CLI text)
- Files: `src/ipc/protocol/replies.rs`, `src/server/commands/*`, `src/cli/proxy/report.rs`, `README.md`, `locales/*`, `tests/{cli_integration,server_integration}/*`
- Steps: follow L05-12 stage 2. Add `action` + `target` next to `message`; the CLI uses `t!("cli.reply.<action>", ..)` and falls back to `message`. Golden fixtures re-blessed (T-008).
- Acceptance: the CLI prints localized replies in `uk`.
- Verify: G.

#### T-802: UI-settings IPC command; the daemon is the only config writer
- Findings: L02-12 (step 2), X1-18 (long term)
- Size: M. Depends: T-407, T-508. Contract: yes (new IPC command row in `COMMANDS`, README IPC table, error codes if any)
- Files: `src/ipc/protocol/command.rs`, `src/server/commands/config_admin.rs`, `src/tui/gateway/theme_persistence.rs`, `README.md`, tests
- Steps: add a `set_ui_theme` command (or a generic `set_ui_settings`). The TUI sends it instead of writing the file. Remove the TUI dependency on `config::store` write paths (add a guard row: `tui` must not import `config::{writer, store}`).
- Acceptance: the TUI never writes the config file.
- Verify: G; `arch`.

#### T-803: Internal error code; per-context error enums
- Findings: X4-17, X4-07 (phases 2-4)
- Size: L (one PR per phase). Depends: T-401, T-415. Contract: yes (new or repurposed public error code; exit code table)
- Files: `src/error.rs`, `src/domain/errors.rs` (`DomainError`), `src/obs/error.rs` (`ObsError`), `src/ipc/error.rs` (`IpcError`), `src/ipc/protocol/error_code.rs`, `README.md`, tests
- Steps: phase A (X4-17): repurpose the never-constructed `DumpConfigFailed` as `Internal` for local serialization and dead-channel faults, which today borrow OBS codes. Phases B-D (X4-07): `DomainError`, `ObsError` and `IpcError` with every `From` impl in `src/error.rs` (the aggregate depends on the contexts, never the reverse). Then flip R4 to forbid `domain -> crate::error`.
- Acceptance: each phase green; README tables updated.
- Verify: G; `arch`.

#### T-804: Subscribe rejection semantics
- Findings: L04-20 (part b)
- Size: S. Depends: T-615. Contract: yes (wire error for a bad subscribe)
- Files: `src/ipc/unix_server/handlers.rs`, `src/ipc/protocol/topic.rs`, `README.md`, `tests/ipc_integration.rs`
- Steps: as L04-20 part b describes; document it in the README IPC Protocol section.
- Acceptance: tests pin the new frames.
- Verify: G.

#### T-805: Replace the undocumented `_serialization_error` payload
- Findings: L04-13
- Size: S. Depends: T-702. Contract: yes (removes an undocumented payload shape)
- Files: `src/ipc/protocol/envelope.rs`, `src/ipc/broadcast.rs`, `README.md`
- Steps: on a serialization failure, drop the frame and publish a warn `LogEvent` (one policy for every topic), instead of emitting `_serialization_error`.
- Acceptance: no `_serialization_error` in the code; a test covers the drop+warn path.
- Verify: G.

#### T-806: Alias resolution classifies a bad typed target correctly
- Findings: L06-18
- Size: S. Depends: T-406. Contract: yes (error code / exit code for a malformed target)
- Files: `src/domain/aliases.rs`, `src/error.rs`, `README.md`, tests
- Steps: a malformed user target maps to the command-parse classification, not `ConfigInvalid`; update the exit-code table.
- Acceptance: the cli_integration test pins the new exit code.
- Verify: G.

#### T-807: `--json` on config-load failure; TUI failure exit code
- Findings: L07-13, X4-22
- Size: S. Depends: T-351. Contract: yes (observable exit code / envelope)
- Files: `src/cli/proxy/mod.rs`, `src/cli/commands/tui.rs`, `README.md`, `tests/cli_integration.rs`
- Steps: owner decides between envelope and documented exit 1 (L07-13 step 1). Implement L07-13 steps 2-5. In `commands/tui.rs`, use `e.exit_code()` instead of the literal `1` (X4-22), or keep `GENERIC_LOCAL_FAILURE_EXIT_CODE` if the owner wants the old code; record which.
- Acceptance: `json_flag_wraps_config_load_failure_in_envelope` (or its documented alternative) is green.
- Verify: G.

#### T-808: Global flags scoping; clap usage exit code
- Findings: L07-27
- Size: S. Depends: T-350. Contract: yes (CLI surface, exit code 2 collision)
- Files: `src/cli/args.rs`, `README.md`, `tests/cli_integration.rs`
- Steps: either scope `--force` / `--json` to the commands that honor them, or document that the others ignore them. Resolve the collision between clap's usage exit code 2 and the Config error exit code 2 (map clap errors explicitly, or document it).
- Acceptance: README matches behavior; tests pin it.
- Verify: G.

**Checkpoint W8:** each contract change is released with a changelog entry and a minor version bump per `git-workflow-and-versioning`.

---
## 5. Rules for implementers (all tasks)

1. **Moves and logic changes never share a commit.** A refactor PR changes structure only. Do not edit a test's expectations to make a refactor pass: that means behavior changed, so stop and split the change (refactoring-guru). Bug fixes, visible changes and contract changes are separate PRs with a failing test first.
2. **One god file per PR.** Split as a stack: `git mv x.rs x/mod.rs` (commit), then one submodule per commit, each green under G.
3. **Facades and shims.** Every moved item that `tests/` imports keeps its old path through `pub use` in the same commit. Migrate tests in a follow-up. Delete shims in T-415. Exception: `obs::state` gets no shim (C1), and no re-export may create a forbidden edge (for example `support -> config`).
4. **No wire-format change during restructure.** `ObsSnapshot`, `ServerMessage`, reply DTOs and error codes stay byte-identical until Wave 8. Golden tests T-008 and T-009 are the proof. `ObsSnapshot` lives in `snapshot/` and is a wire contract (update CLAUDE.md in T-403).
5. **Public contracts change as one unit** (CLAUDE.md "Conventions"). Error variant, IPC command, error code, exit code, `--json` envelope, README tables, locales and integration tests go together. `OBSCTL_ERROR_VARIANT_COUNT` assertions exist in `error.rs` (after T-401) and `ipc/protocol/error_code.rs`.
6. **i18n.** Every user-facing string goes through `rust_i18n::t!`. Add keys to `locales/en.yml` and `contrib/locales/uk.yml` in the same PR. Keep `localization::SUPPORTED_LOCALES` in sync. Log lines on the `logs` topic count as user-visible: keep the text identical during moves.
7. **Redaction at the boundary.** Use `support::redaction` when building log lines and IPC payloads, not only when printing. Keep it idempotent.
8. **Validation at trust boundaries.** Untrusted input goes through `support::validation` / `domain::names`. Paths go through `platform` + `support::fs`.
9. **Guards.** A new module gets a rule row; a fixed violation deletes its ratchet row; a new violation is a rejected PR. Run `cargo test --test architecture_boundaries`.
10. **Tests.** Fixtures come from the real server path or the fake OBS server, never hand-written protocol JSON. No sleep-based readiness. When an event should change state, assert the changed snapshot, not just that a broadcast arrived. Widgets need connected / disconnected / empty / error / ASCII coverage.
11. **Size targets** (stop conditions): directory `mod.rs` <= 250 prod lines; a file in a split directory <= 300 prod lines (400 hard ceiling); fn <= 80 lines; <= 5 parameters (otherwise a parameter object). Count production lines only (above `#[cfg(test)]`).
12. **Visibility.** New items are `pub(super)` or `pub(crate)` unless they were `pub` before.
13. **Commits**: conventional commits as in `git log`: `refactor(server): split command executor into context handlers`, `fix(ipc): keep accepting after a transient accept error`, `test(server): characterize set_volume and toggle_mute`, `chore: drop unused anyhow and tracing-appender`, `feat(ipc)!: ...` for a breaking contract change. Imperative subject <= 72 chars. Body: what and why, plus `Refs: T-xxx, <finding ids>`. Follow repository attribution policy.
14. **Do not commit or push** unless the session's user allows it. Never commit `.env`, credentials or `.claude/settings.local.json`.
15. **CLAUDE.md and README** are kept in sync in the PR that changes the described thing (module table, enforced boundaries, commands, contract tables).
16. **Stop and ask** when a step would change a public contract that is not listed for the task, when a lane line reference cannot be matched to code, or when two tasks would edit the same hot file at once (`tui/model*`, `server/commands*`).

## 6. Risk register and rollback

| # | Risk | Likelihood | Impact | Mitigation | Rollback |
|---|---|---|---|---|---|
| R-1 | Silent wire drift during the protocol/snapshot moves | medium | high (TUI or Crystal clients break) | Golden tests T-008/T-009 before the moves; serde attributes untouched; no renames | Revert the move commit; the facade keeps the old paths |
| R-2 | Integration tests break on deep-path imports | high | low | Shims in the same commit; test migration in follow-ups; T-415 last | Restore the shim line |
| R-3 | Lock-order regression (config file vs config mutex; reconnecting flag vs client install) | low | high (deadlock or stale client) | `ConfigStore` and `ObsLink` encode the order; keep `Ordering::Relaxed` and the install order from 96a1236; server_integration reconnect/shutdown tests | Revert T-306/T-307 |
| R-4 | `flock` semantics on network filesystems (T-407) | low | medium | Advisory lock documented; in-process mutex still taken first; fall back to the in-process lock with a warning if flock returns ENOLCK | Revert T-407; daemon behavior unchanged |
| R-5 | The syn scanner gives false positives or negatives | medium | medium | Self-tests first (section 3.1); ratchet seeded from a real run; a temporary forbidden import is tried manually in each guard PR | Revert T-001/T-002 (the old files are in git) |
| R-6 | Behavior changes hidden inside refactor PRs | medium | high | Rule 5.1; characterization before splits; reviewers check that the diff only moves code (`git diff --color-moved`) | Revert the PR; re-split |
| R-7 | Parallel tasks conflict on hot files | high | medium | Section 4 lanes; 3D and 3B are serial; tasks name their files | Rebase; never resolve by dropping hunks |
| R-8 | Exit-code or locale changes surprise users | medium | medium | Only in tasks marked Contract yes; README and changelog in the same PR | Revert the contract PR (each is one unit) |
| R-9 | TUI effects made async reorder replies (T-508) | medium | low | Documented; the status line shows the last reply to arrive; sequential worker keeps submission order | Revert T-508; T-109 alone still fixes the forwarder leak |
| R-10 | New caps reject existing user configs (T-606, T-605) | medium | medium | Warn-only first release where L-lane suggests; README; owner sign-off | Revert or relax the cap |
| R-11 | Lints flood the build (T-520) | medium | low | One lint per commit at zero hits | Remove the lint line |
| R-12 | Scope creep into a vertical-slice rewrite | medium | high | Context grouping inside layers only (X1-21); "do not do" list | Stop at the checkpoint and ask |

Accepted exceptions after Wave 3: `tui/widgets/splash.rs` (509 prod lines) stays over 400 until T-341 removes its duplicated vocabulary. Re-check after T-341. If it is still > 400, split it into `splash/{mod,art,layout}.rs` as a follow-up.

Coverage audit (critic, production lines above the first `#[cfg(test)] mod` at `89a1e92`):
- Every file over 400 prod lines has a split task: `tui/model.rs` 1703 (T-320..T-326), `server/command_executor.rs` 1054 (T-311), `ipc/protocol.rs` 905 (T-301), `tui/actions.rs` 709 (T-332), `server/state_store.rs` 696 (T-305), `cli/router.rs` 654 (T-350), `widgets/audio.rs` 638 (T-343), `widgets/chrome.rs` 578 (T-340), `ipc/unix_server.rs` 541 (T-304), `tui/daemon.rs` 537 (T-334), `domain/parser.rs` 525 (T-404), `widgets/splash.rs` 508 (accepted above), `tui/app.rs` 494 (T-331), `server/obs_supervisor.rs` 474 (T-309), `support/fs.rs` 454 (T-353), `widgets/logs.rs` 448 (T-321 + T-345), `tui/input.rs` 437 (T-321 + T-333), `tui/theme.rs` 419 (T-346), `tui/mouse.rs` 413 (T-330 + T-333), `obs/client.rs` 412 (T-312 + T-313), `server/snapshot_refresh.rs` 410 (T-309 + T-314).
- Files in the 300-400 band have no split task, and that is justified: `widgets/scene_profile.rs` 393 (one widget; T-342 moves its card and centering code out, so it shrinks), `config/model.rs` 380 (the aggregate; T-402 adds behavior in a sibling file, so it does not grow), `widgets/stats.rs` 369 (T-344 moves `StreamHealth` out), `ipc/unix_client.rs` 346 (one cohesive client), `config/schema.rs` 314 and `ipc/socket_path.rs` 314 (shrunk or split by T-014/T-204 and T-203/T-303), `widgets/live_bar.rs` 311 (one widget). Re-measure each one at Checkpoint W3. A file that grew past 400 gets a follow-up split task.

## 7. Do not do

- **No Cargo workspace now.** Revisit when (a) zero top-level cycles have held for one release with the ratchet at zero, and (b) build time is a measured pain or a second consumer of the wire contract appears. The first extraction would then be `obsctl-protocol` (error kernel + `ipc::protocol` + `snapshot`) (X1 section 4.6).
- **No `Replace Conditional with Polymorphism` for the `ObsEvent` matches.** Keep the twin `ObsEvent` / `ObsEventPayload` enums (ACL) and the exhaustive matches; only co-locate them (X1-27).
- **No renaming or splitting of `ObsctlError` variants during moves.** The per-context split is gated (T-803).
- **No `From` impls inside `domain`** for the aggregate error (X4 verifier correction 2).
- **No shim at `obs::state`** and no re-export that creates a forbidden edge (`support -> config`, `obs -> ipc`).
- **No sibling test file** (`#[cfg(test)] mod x;` in another file) before T-001 lands (C25).
- **Do not move `MAX_IPC_LINE_BYTES` into `codec`.** It is a published limit; codec depends on protocol, not the reverse (L04 verifier).
- **Do not move `stream_health` into `domain`.** It would make domain depend on snapshot stats (L03).
- **Do not forbid `tui::palette::completion` from the model.** The model may call the pure completion fn; completion must not import the model (L01 verifier correction 1).
- **Do not add a server-side `obs_gateway.rs`.** The ACL is `src/obs` (C2).
- **No `DaemonPort` trait** in `tui/update/effects.rs` unless a test needs a fake (L02 lists it as optional). No generic event bus, no plugin system, no config-driven dispatch.
- **No `test-util` self-dev-dependency** (L08 fallback); use `DaemonInputs` seeding.
- **Do not widen `tui::render` visibility** for tests; use an in-crate test (L08-05 adjusted).
- **Do not migrate off `serde_yaml`** in this programme (Crystal compatibility, 8250acc).
- **Do not "fix" the hidden-count divergence, the disconnected-screen precedence, or the palette error text inside a refactor.** Each has its own behavior task (T-509, T-504, T-516).
- **Do not re-propose done work** (X1 section 3; X3 section 2): `ServerLog`, `SessionWriter`, the `command_args` seam, the existence of `stats_poller` / `snapshot_refresh`, the keymap single table, `StateStore::commit()` + generation fence, the `Startup` struct, the chrome vocabulary, `PublicErrorCode::ALL` derivation, per-connection lanes, `join_all` over per-input fetches, the capacity-1 coalescing refresh channel, no-redraw for meter events, cached visible scenes, the oversized-response fallback, the cancellation-safe `FrameReader`, `series.rs`.
- **Unproven claims stay gated:** L05-10 (refresh overlap: reproduce first, T-710), L07-11 (unit escaping: verify with `systemd-analyze`, T-608), L04-15 and L06-07 (PLAUSIBLE: tests first, T-703 / T-709), X3-12 / X3-16 / X3-21 (only if measured).
- **Refuted or downgraded during verification (remember them):**
  - L02-23 sub-claim refuted: `toggling_a_scene_changes_what_the_rows_report` calls `dispatch` three times and is a valid dispatch test. Keep it.
  - L02-03 downgraded from high to medium: the stale-error flip is transient, because `event_applier.rs:25` sets `connected_to_daemon = true` on the next state push. The real issue is duplicate delivery plus a task leak.
  - X4-06 downgraded to low: only the exit code changes; no message is doubled.
  - L07-13 downgraded to medium: the divergence was frozen deliberately; it needs an owner decision, not a silent fix.
  - X4 verifier: the socket policy is not pure (it calls `ensure_private_dir`), so it cannot go into `config`; it goes to `platform` (C3).
  - L04 verifier: a separate `protocol/wire_tests.rs` would be scanned as production code by the old guard; the golden tests stay inline.

## 8. Finding index

Every confirmed finding (319) maps to at least one task. Tick the box when all listed tasks for the finding are merged. Lane file = `lanes/<file>`; search for `### <ID>`.


### L01 (`lanes/L01-tui-state.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | L01-01 | TuiModel is a god type (30 fields, ~75 methods, 11 concerns) | T-325 (closure of T-320..T-326) |
| [ ] | L01-02 | model.rs is a 2948-line god file (1703 prod + 1245 tests, 14 pub types) | T-320 |
| [ ] | L01-03 | The scene-profile editor workflow (~540 lines, 25 `scene_profile_*` methods) lives on TuiModel | T-325 |
| [ ] | L01-04 | `same_scene_profile_name` is duplicated word for word in the TUI model and the server executor | T-316 |
| [ ] | L01-05 | The picker's "N hidden" count and the daemon's save count use different rules | T-012, T-316, T-509 |
| [ ] | L01-06 | The state module depends on view and controller modules (cycles model <-> widgets::logs, input, keymap, completion) | T-321 |
| [ ] | L01-07 | The daemon-connection state is a `pub bool` written from six places in three files | T-324 |
| [ ] | L01-08 | Stream telemetry is a data clump on TuiModel; `frame_time_history` is write-only | T-323, T-505 |
| [ ] | L01-09 | Log pane state is spread as raw fields on the aggregate | T-323 |
| [ ] | L01-10 | Vim key-sequence state lives on the model while its types live in keymap/input | T-321 |
| [ ] | L01-11 | Appearance preferences and theme-picker state are loose fields; the constructor takes a bool pair | T-324 |
| [ ] | L01-12 | The status line is a two-field clump with a typewriter rule on the aggregate | T-323, T-503 |
| [ ] | L01-13 | Audio meter telemetry is stored on the aggregate; the map is never pruned | T-323, T-506 |
| [ ] | L01-14 | Mirrored server state, derived caches and ~20 trivial accessors are mixed with UI state; `clamp_cursors` is a misnamed public re-derive | T-322 |
| [ ] | L01-15 | Dead and test-only code in the model | T-501 |
| [ ] | L01-16 | Scene-profile editor encapsulation exists only in comments; actions read editor internals to build the save request | T-325 |
| [ ] | L01-17 | UI mode is implicit across five fields with different precedence orders; the disconnected screen hides an open palette | T-326, T-504 |
| [ ] | L01-18 | Metric histories are sampled on every state broadcast, not on each stats poll | T-505 |
| [ ] | L01-19 | Wire-to-model translation is split between event_applier and model (`From<LogEvent>` lives in the model) | T-323, T-507 |
| [ ] | L01-20 | Scene-profile transitions have latent misuse paths and a conflated error | T-325 |
| [ ] | L01-21 | The optimistic volume update bypasses the snapshot write path; volume arithmetic sits outside domain::volume | T-405 |
| [ ] | L01-22 | Hitboxes/HitView/ListOffsets are defined in mouse.rs; the paging policy `half_page` is in render.rs and used by actions | T-330 |
| [ ] | L01-23 | The IPC session adapter sits in the TUI root next to presentation modules | T-334 |
| [ ] | L01-24 | Duplicated test fixtures across the model, actions, mouse and completion tests | T-327 |
| [ ] | L01-25 | CommandPaletteState fields are public while completions must stay in step through edit_palette | T-324 |

### L02 (`lanes/L02-tui-control.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | L02-01 | TUI control layer is sliced by technical role; every feature is Shotgun Surgery across 6-11 files | T-332, T-333, T-334 |
| [ ] | L02-02 | Event loop awaits daemon round-trips inline; input, redraw and IPC intake freeze for up to 30 s | T-508 |
| [ ] | L02-03 | RetryConnect while connected spawns a second session forwarder; the old one is never cancelled | T-109 |
| [ ] | L02-04 | Action vocabulary lives in input.rs and creates module cycles | T-321 |
| [ ] | L02-05 | dispatch() is a 238-line Switch Statement over a flat 56-variant enum | T-332 |
| [ ] | L02-06 | tui/daemon.rs mixes gateway, validation, wire mapping, reply presentation and a use case | T-334 |
| [ ] | L02-07 | MAX_HIDDEN_SCENES_PER_PROFILE duplicated between TUI and server | T-316 |
| [ ] | L02-08 | Scene-profile replies are re-parsed by string key; test fixtures are hand-written JSON | T-334 |
| [ ] | L02-09 | Frame geometry type and the one-cell border rule are scattered across mouse, render and actions | T-330 |
| [ ] | L02-10 | Input mode is derived three times with different precedence | T-326, T-333 |
| [ ] | L02-11 | Disconnected screen hides palette and which-key, but keys still route to them and to dashboard commands | T-504 |
| [ ] | L02-12 | TUI rewrites the config file itself: blocking I/O on the async loop and a lost-update race with the daemon | T-407, T-802 |
| [ ] | L02-13 | Controllers mutate TuiModel public fields directly | T-332 |
| [ ] | L02-14 | Command-to-wire mapping duplicated between TUI and CLI | T-413 |
| [ ] | L02-15 | anim.rs mixes clock state, colour math, span builder and chart rendering; AnimClock::spinner is dead | T-346 |
| [ ] | L02-16 | spinner.rs bundles broadcast-state spinners with an unrelated block font | T-346 |
| [ ] | L02-17 | adjust_focused_volume returns an Option<String> that is always None | T-332 |
| [ ] | L02-18 | Key routing repeats wrappers, ctrl guards and Ctrl-C handling across modes | T-333 |
| [ ] | L02-19 | Right-click "Esc" semantics re-implemented in mouse instead of reusing the key router | T-333 |
| [ ] | L02-20 | which-key tables use &str keys and a depth-1 group lookup | T-514 |
| [ ] | L02-21 | Completion re-encodes the parser's quoting and prefix grammar | T-404 |
| [ ] | L02-22 | app.rs combines terminal ownership, options, splash, event loop and background tasks; unreachable arm; no panic hook | T-331, T-515 |
| [ ] | L02-23 | Dispatch tests depend on a fake ActionCtx with unused channels; one model-only test is misplaced | T-332 |
| [ ] | L02-24 | No architecture guard protects TUI-internal layering or the transport rule beyond obs::client | T-002, T-334 |
| [ ] | L02-25 | Every tui module is `pub mod`, exposing controller internals as library API (verifier-added) | T-415 |

### L03 (`lanes/L03-tui-presentation.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | L03-01 | `theme::parse_hex` panics on non-ASCII custom colours | T-106 |
| [ ] | L03-02 | palette result colour keyed on the literal `"error"` prefix of translated text | T-503 |
| [ ] | L03-03 | `widgets/chrome.rs` does six unrelated jobs | T-340 |
| [ ] | L03-04 | chrome helpers and widgets take the whole `TuiModel` to read four fields | T-341 |
| [ ] | L03-05 | model imports a widget type (`widgets::logs::ResourceIndex`) | T-321 |
| [ ] | L03-06 | audio.rs mixes dB policy, hit-test geometry and rendering | T-343 |
| [ ] | L03-07 | stream-health policy inside the stats widget; long render; seven-parameter drop_line | T-344 |
| [ ] | L03-08 | logs `highlight_message` is an 85-line tokenizer loop in the rendering file | T-345 |
| [ ] | L03-09 | bordered-block chain hand-rolled outside chrome | T-342 |
| [ ] | L03-10 | three popup-centring implementations | T-342 |
| [ ] | L03-11 | glyph and symbol switch mixed up for the same glyph class | T-510 |
| [ ] | L03-12 | user-facing literals bypass `t!` | T-511 |
| [ ] | L03-13 | settings preview title uses `theme.label`, not `display_label()` | T-511 |
| [ ] | L03-14 | palette result leaks Unicode in ASCII mode | T-510 |
| [ ] | L03-15 | focus shown only by colour in ASCII mode | T-510 |
| [ ] | L03-16 | muted text below WCAG 4.5:1 on the panel surface in most themes | T-512 |
| [ ] | L03-17 | Long Parameter Lists in presentation helpers | T-344 |
| [ ] | L03-18 | which_key and mouse re-derive geometry that layout and chrome already decided | T-330 |
| [ ] | L03-19 | `layout::compute` takes `&Frame` but only reads `area()` | T-342 |
| [ ] | L03-20 | `connection::render` is dead in production | T-501 |
| [ ] | L03-21 | `which_key::fit_to_columns` duplicates `truncate_to_cells`; both truncate by char | T-342 |
| [ ] | L03-22 | theme.rs mixes catalog, config parsing, i18n and tokens, and borrows blend from anim | T-346 |
| [ ] | L03-23 | silent fallbacks in theme lookup | T-513 |
| [ ] | L03-24 | flag arguments | T-341 |
| [ ] | L03-25 | two overlapping ASCII fallbacks applied to the same text | T-510 |
| [ ] | L03-26 | comment rot | T-502 |
| [ ] | L03-27 | off-token or misleading visuals | T-512 |
| [ ] | L03-28 | widget imports the systemd service module | T-208 |
| [ ] | L03-29 | 2736-line widget test monolith with state gaps | T-016 |

### L04 (`lanes/L04-ipc.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | L04-01 | `protocol.rs` is a god file. Eight unrelated wire concerns sit in 905 production lines plus 1173 test lines | T-301 |
| [ ] | L04-02 | The transport imports daemon internals: `ipc::unix_server` depends on `server::client_registry` | T-201 |
| [ ] | L04-03 | `ServerMessage::Response` is a data clump rebuilt by hand. There are no canonical constructors and no decoder | T-408 |
| [ ] | L04-04 | The `CommandDispatch` reply carries a whole `ServerMessage`, so the session must police the id and variant of its own executor's answer | T-410 |
| [ ] | L04-05 | Unreachable third check in `sanitize_response_id` | T-410 |
| [ ] | L04-06 | The accept loop breaks on the first accept error. The daemon then exits 0 and systemd does not restart it | T-102 |
| [ ] | L04-07 | The session handlers thread the same (subs, command_tx, writer) triple through five free functions, and the dispatch helper returns `Result<(), ()>` | T-304 |
| [ ] | L04-08 | Socket-file policy has two homes. `IpcServer::bind` re-implements checks that live in `socket_path` | T-303 |
| [ ] | L04-09 | `socket_path.rs` mixes location resolution, path-safety policy, and daemon socket lifecycle. Lifecycle errors are pre-formatted Strings | T-303 |
| [ ] | L04-10 | `validate_socket_path` runs up to four times on the prepare path | T-303 |
| [ ] | L04-11 | Pass-through wrappers and over-wide visibility in the ipc API | T-412 |
| [ ] | L04-12 | `BroadcastHub::publish(topic, msg)` lets the topic argument disagree with `msg.topic`. State events are hand-built in two places | T-408 |
| [ ] | L04-13 | `serialize_payload` emits an undocumented `_serialization_error` object as event data | T-805 |
| [ ] | L04-14 | Topic -> payload decoding lives in the TUI instead of beside the encoders | T-408 |
| [ ] | L04-15 | (PLAUSIBLE): Each session subscribes to all three broadcast channels at connect time. Pre-subscribe backlog is replayed, and initial-state ordering is not enforced | T-703 |
| [ ] | L04-16 | `IpcClient::subscribe` takes `&[&str]`, validates into `Topic`, then converts back to strings | T-412 |
| [ ] | L04-17 | `ErrorPayload.code` is a raw String with a public `from_code` escape hatch | T-409 |
| [ ] | L04-18 | Wire-visible diagnostic strings are ad-hoc literals and stringly-typed errors | T-615 |
| [ ] | L04-19 | `codec::encode` is public and bypasses the frame-size rule | T-412 |
| [ ] | L04-20 | Rejection semantics are inconsistent. Subscribe errors bypass `writer.reject` | T-615, T-804 |
| [ ] | L04-21 | Server-side hardening gaps: no peer-credential check, no connection cap, no idle timeout. Subscribe topics are allocated before the count check | T-604 |
| [ ] | L04-22 | Broadcasts are deep-cloned and re-serialized per session. Volume meters share the 64-slot events channel with discrete events | T-702 |
| [ ] | L04-23 | The `_obsctl_error_variant_guard` in the protocol tests is redundant; the enum and table lists are maintained in parallel | T-301 |
| [ ] | L04-24 | Test smells: misplaced tests, a tautological OR assertion, fixed /tmp paths, sleep-forced races | T-005 |
| [ ] | L04-25 | Comments narrate history instead of current rationale | T-502 |
| [ ] | L04-26 | The architecture guards parse only `use` lines, do not cover ipc -> server/tui/cli, and duplicate about 200 lines of scanner helpers across two test files | T-001 |
| [ ] | L04-27 | `ipc/session.rs` is misnamed and mixes three concepts: fan-out hub, inbound command port, per-session subscription set | T-302 |

### L05 (`lanes/L05-server.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | L05-01 | Per-connection tasks are not scoped to the connection: reconnect leaks the old WebSocket and duplicates the event pump, stats poller and refresh worker | T-101 |
| [ ] | L05-02 | `ExecutorLanes`' `JoinSet` never reaps finished lanes | T-103 |
| [ ] | L05-03 | `CommandExecutor` is a god type: four use-case groups, 12 fields, ~1,054 production lines | T-311 |
| [ ] | L05-04 | Scene-profile domain rules live in the IPC command handler and duplicate `Config`'s name rule | T-402 |
| [ ] | L05-05 | `state_store.rs` is a god file (the `StateStore` struct itself is cohesive) | T-305 |
| [ ] | L05-06 | Shared mutable state is passed around as raw primitives | T-306, T-307, T-308 |
| [ ] | L05-07 | The config-file read-modify-write sequence is written three times, with three different missing-path errors | T-307 |
| [ ] | L05-08 | `dump-config` reloads the config into memory but never re-projects it into the snapshot | T-105 |
| [ ] | L05-09 | OBS wire-JSON parsing is scattered across server modules (no anti-corruption layer) | T-314 |
| [ ] | L05-10 | The connect-path refresh and the refresh worker can run concurrently; an older full refresh can overwrite a newer one and still report itself current | T-710 |
| [ ] | L05-11 | `spawn_event_pump` is misplaced; wire log-target literals are duplicated; `log_obs_event` bypasses `ServerLog` | T-309, T-411 |
| [ ] | L05-12 | Success replies are untyped `json!` with free-form English; the CLI prints them verbatim, outside i18n | T-409, T-801 |
| [ ] | L05-13 | Small duplications in the executor; a doc comment attached to the wrong function | T-311 |
| [ ] | L05-14 | `daemon::run` is a Long Method composition root, and the test harness copies the wiring six times, some with sleep-based readiness | T-003, T-415 |
| [ ] | L05-15 | Whole-snapshot clones for one-field reads; full-snapshot JSON serialization under the write lock on every change | T-705 |
| [ ] | L05-16 | Reconnect requests queue (capacity 4, awaited send) and replay as back-to-back reconnects | T-308 |
| [ ] | L05-17 | Dead or test-only surface: `ServerOptions.headless` is never read; `seed_for_tests` is public production API | T-013, T-208 |
| [ ] | L05-18 | Connect failure logged twice to the file log; a request failure reported as a "malformed response" | T-314, T-411 |
| [ ] | L05-19 | Daemon falls back to a predictable, shared `/tmp` config path that it later rewrites | T-613 |
| [ ] | L05-20 | Synchronous file I/O on tokio worker threads while holding async mutexes | T-407 |
| [ ] | L05-21 | Sentinel `""` in the refresh model; name validation re-inlined in argument parsing | T-314 |
| [ ] | L05-22 | `StateStore` hand-builds the IPC `state` envelope and states the topic twice | T-408 |
| [ ] | L05-23 | No architecture guard protects the server-internal layering | T-002 (rows R19/R20), T-305, T-314 |
| [ ] | L05-24 | Supervisor run loop: reconnect config read twice; `reconnecting` writes spread over five sites | T-310 |

### L06 (`lanes/L06-obs-domain.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | L06-01 | Scene row-number resolution counts hidden scenes; TUI numbers only visible scenes | T-104 |
| [ ] | L06-02 | `ObsctlError` and `Result` are a crate-wide app error living in `domain` | T-401 |
| [ ] | L06-03 | OBS response JSON decoded in server; obs adapter returns raw `serde_json::Value` | T-314 |
| [ ] | L06-04 | `ObsEvent` lives in restricted `obs::client`; `client <-> event_decoder` cycle | T-312 |
| [ ] | L06-05 | `obs/client.rs` mixes handshake, transport, request loop; hosts decoder tests | T-313 |
| [ ] | L06-06 | Pending-request map is a primitive data clump; magic numbers | T-313 |
| [ ] | L06-07 | OBS client loop blocks on the event channel (plausible) | T-709 |
| [ ] | L06-08 | `ObsEvent::Other` forwards raw JSON that no consumer reads | T-312 |
| [ ] | L06-09 | Unused obs-websocket protocol items | T-501 |
| [ ] | L06-10 | `ObsSnapshot` published language and `ServerStatus` live inside the OBS adapter | T-403 |
| [ ] | L06-11 | Scene-profile rules duplicated across tui, server, config | T-316 |
| [ ] | L06-12 | Volume percent is a primitive `u8` re-checked in seven places | T-405 |
| [ ] | L06-13 | Target names re-validated; identical sanitize helpers in parser, CLI, TUI | T-315 |
| [ ] | L06-14 | `domain::parser`/`domain::command` are the TUI palette language under generic names | T-404 |
| [ ] | L06-15 | Palette quoting (inverse of `tokenize`) lives in `tui::completion` | T-404 |
| [ ] | L06-16 | Three overlapping "resource kind" enums, two named `ResourceKind` | T-321 |
| [ ] | L06-17 | Palette parse errors are untranslated English shown in a translated frame | T-516 |
| [ ] | L06-18 | Alias resolution classifies a bad typed target as `ConfigInvalid` | T-806 |
| [ ] | L06-19 | `resolve`/`resolve_audio` middle-man wrappers and kind switch | T-406 |
| [ ] | L06-20 | Name-validation rule re-spelled instead of `domain::names::checked_name` | T-315 |
| [ ] | L06-21 | `obs::connection` maps config to params; adapter depends on config schema | T-205 |
| [ ] | L06-22 | `ObsSnapshot` is a 20-field data bag with unpinned wire shape | T-009 |
| [ ] | L06-23 | localization: long loader, unbounded override read, silent double init | T-518 |
| [ ] | L06-24 | Redundant and misplaced tests in domain modules | T-005 |
| [ ] | L06-25 | `Command::Connect` and `Command::Reconnect` are one intent | T-404 |
| [ ] | L06-26 | Domain and thin-client guards are deny-lists | T-002 |

### L07 (`lanes/L07-edge.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | L07-01 | `cli/router.rs` is a god file | T-350, T-351 |
| [ ] | L07-02 | Tests in the wrong module | T-014 |
| [ ] | L07-03 | `config` imports `ipc`; `schema` <-> `loader` cycle; `validate()` is impure | T-204 |
| [ ] | L07-04 | `support::validation` owns config-context password rules; mapping duplicated | T-206 |
| [ ] | L07-05 | Test-only env helpers inside production `validation.rs`; socket_path re-implements them | T-013 |
| [ ] | L07-06 | `write_atomic_with_temp_file`: 5 params + flag argument; installer duplicates flush/sync | T-521 |
| [ ] | L07-07 | `support/fs.rs` bundles six concerns; socket guard is ipc's; logger duplicates the no-follow open | T-303, T-353 |
| [ ] | L07-08 | Non-unix cfg branches are dead and fail open | T-501 |
| [ ] | L07-09 | Shutdown fires when Ctrl-C handler registration fails | T-107 |
| [ ] | L07-10 | `obsctl service status` fails and drops output for an inactive unit | T-112 |
| [ ] | L07-11 | Unit-file escaping writes `\$`; systemd documents `$$` | T-608 |
| [ ] | L07-12 | Setup wizard: echoed plaintext password, trimmed input, host validated last, untestable I/O | T-352, T-602 |
| [ ] | L07-13 | `--json` ignored when config load fails (proxy) and literal exit 1 | T-807 |
| [ ] | L07-14 | Two tokio runtime builders; "generic failure = 1" spelled three ways | T-350 |
| [ ] | L07-15 | Daemon-start hint duplicated in CLI and TUI | T-208 |
| [ ] | L07-16 | `config` <-> `localization` cycle; locale-membership rule written twice | T-202 |
| [ ] | L07-17 | `config/dump.rs` mixes merge policy with backup I/O; fake-success path; same-second overwrite | T-354, T-610 |
| [ ] | L07-18 | Legacy field in runtime `ConnectionConfig`; 4 edits per top-level key; version magic number | T-519 |
| [ ] | L07-19 | Proxy error reporting is string-typed | T-351 |
| [ ] | L07-20 | User-facing literals bypass `rust_i18n` | T-511 |
| [ ] | L07-21 | History-narration comments | T-502 |
| [ ] | L07-22 | `runtime/reconnect_policy.rs` belongs to the server context | T-207 |
| [ ] | L07-23 | Logger forces ANSI on stderr; subscriber assembly duplicated | T-517 |
| [ ] | L07-24 | No redaction at the log sinks | T-601 |
| [ ] | L07-25 | Unused dependencies `anyhow`, `tracing-appender` | T-018 |
| [ ] | L07-26 | Repeated test fixtures | T-350 |
| [ ] | L07-27 | Global flags ignored outside their command; clap usage errors exit 2 = "Config error" | T-808 |
| [ ] | L07-28 | Resource-name rule re-spelled outside `domain::names` (cross-lane) | T-315 |
| [ ] | L07-29 | Config file written by several processes without coordination | T-407 |
| [ ] | L07-30 | CLAUDE.md lists a non-existent `support::json` | T-001 |

### L08 (`lanes/L08-tests.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | L08-01 | Seven hand-copied daemon composition roots, diverging from `server::daemon::run` | T-003 |
| [ ] | L08-02 | `server_integration.rs` is a 2759-line god test file | T-015 |
| [ ] | L08-03 | `tui_widget_rendering.rs` is a 2736-line god test file that also holds mouse tests | T-016 |
| [ ] | L08-04 | Render-and-stringify boilerplate repeated ~80 times; redundant local imports | T-016 |
| [ ] | L08-05 | Dashboard tests hand-compose the frame instead of calling the production renderer | T-011 |
| [ ] | L08-06 | Widget state-matrix gaps; no golden master before TUI splits | T-011 |
| [ ] | L08-07 | Tautological and disjunctive assertions that cannot fail | T-005 |
| [ ] | L08-08 | Architecture guard scanner duplicated byte for byte, plus a third naive guard | T-001 |
| [ ] | L08-09 | Boundary scanner blind spots | T-001 |
| [ ] | L08-10 | Boundary rules cover 3 edges; inverted dependencies exist unguarded | T-002 |
| [ ] | L08-11 | Sleep-based and side-effecting readiness waits | T-003 |
| [ ] | L08-12 | Timing-window sleeps for ordering and wall-clock assertions | T-006 |
| [ ] | L08-13 | Fake OBS request log is a bounded channel awaited inside the handler | T-004 |
| [ ] | L08-14 | Fake OBS server API smells, including silent success for unknown requests | T-004 |
| [ ] | L08-15 | Connected-OBS fixture duplicated 4x with misdocumented session lifetimes | T-004 |
| [ ] | L08-16 | CLI tests answer with hand-written daemon payloads | T-008 |
| [ ] | L08-17 | Fake IPC daemon implemented twice; thread and runtime leak per call | T-017 |
| [ ] | L08-18 | Integration test calls `unsafe set_var` under a false safety claim | T-005 |
| [ ] | L08-19 | `command_executor.rs` lacks characterization for 7 of 23 IPC commands | T-007 |
| [ ] | L08-20 | TuiModel unit tests reach private fields via struct literals; public fns lack direct tests | T-010 |
| [ ] | L08-21 | Test modules dominate several large src files; loader tests misplaced in schema.rs | T-014, T-301 (and each split task) |
| [ ] | L08-22 | Test-only hooks in the production surface | T-013 |
| [ ] | L08-23 | Snapshot/model fixture builders duplicated and diverging | T-016 |
| [ ] | L08-24 | `tui_session.rs` is misnamed; no test drives `TuiEventSession` against a daemon | T-017 |
| [ ] | L08-25 | obs_client_integration boilerplate | T-017 |
| [ ] | L08-26 | Copy-paste toggle tests and a 300-line multi-scenario routing test | T-015 |
| [ ] | L08-27 | Tests re-derive harness-internal socket filenames | T-003 |
| [ ] | L08-28 | Fixed global /tmp path and a vacuous negative assertion | T-005 |
| [ ] | L08-29 | Wall-clock timestamps in TUI fixtures | T-011 |
| [ ] | L08-30 | config_compatibility repeats permission boilerplate | T-017 |

### X1 (`lanes/X1-architecture-ddd.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | X1-01 | Top-level module graph has a 6-module dependency cycle | T-002, T-209 |
| [ ] | X1-02 | IPC transport imports the server layer for a connection counter | T-201 |
| [ ] | X1-03 | Config loader depends on `ipc::socket_path`; socket_path mixes path policy with socket-file lifecycle | T-203 |
| [ ] | X1-04 | `config <-> localization` cycle through `config::paths` | T-202 |
| [ ] | X1-05 | OBS adapter depends on the config schema (`ObsConnectionParams::from_config`) | T-205 |
| [ ] | X1-06 | `runtime::reconnect_policy` depends on config and has a single server consumer | T-207 |
| [ ] | X1-07 | Published IPC language lives in the OBS adapter and embeds obs-websocket parsing | T-009 (golden pin), T-403 |
| [ ] | X1-08 | `ipc/protocol.rs` is a Large Module with eight concerns | T-301 |
| [ ] | X1-09 | obs-websocket response keys are parsed in the server layer | T-314 |
| [ ] | X1-10 | `CommandExecutor` is a god type | T-311 |
| [ ] | X1-11 | Scene-profile domain rules live in the application layer and are duplicated (and already diverge) | T-012, T-316, T-402, T-509 |
| [ ] | X1-12 | `state_store.rs` mixes store, reducer, config projection, refresh DTOs and snapshot builder | T-305 |
| [ ] | X1-13 | `TuiModel` is a god class | T-320..T-326 (closure T-325) |
| [ ] | X1-14 | TUI has internal dependency cycles; state depends on view and controller modules | T-321 |
| [ ] | X1-15 | Palette grammar and UI command vocabulary are filed under `domain` | T-404 |
| [ ] | X1-16 | `cli/router.rs` mixes composition root, startup, init wizard, validate-config, service routing and proxy payload table | T-350 |
| [ ] | X1-17 | Daemon shared state passed as a data clump of `Arc<Mutex<..>>`/`AtomicBool` | T-306 |
| [ ] | X1-18 | Config file has two uncoordinated writers across processes | T-407, T-802 |
| [ ] | X1-19 | Wire limit `MAX_HIDDEN_SCENES_PER_PROFILE` duplicated in server and TUI | T-316 |
| [ ] | X1-20 | Name-validation rule re-spelled instead of `domain::names::checked_name`; multiplier rule duplicated | T-315 |
| [ ] | X1-21 | Code is organised by technical layer only; bounded contexts are not visible | T-311, T-332, T-414 |
| [ ] | X1-22 | Architecture guards cover 3 rules, duplicate ~200 lines of scanner, miss inline paths and cycles | T-001, T-002 |
| [ ] | X1-23 | `ObsctlError` (crate-wide shared kernel) is filed under `domain` | T-401 |
| [ ] | X1-24 | obs internal cycle `client <-> event_decoder`; `client.rs` mixes event enum, handshake and request task | T-312 |
| [ ] | X1-25 | Library exposes every internal module as `pub`; tests bind to deep paths | T-415 |
| [ ] | X1-26 | Dead field `ServerOptions.headless`; TUI widget imports the systemd adapter for a hint string | T-208 |
| [ ] | X1-27 | Four exhaustive matches over `ObsEvent` in two files; twin `ObsEvent`/`ObsEventPayload` enums | T-309 |
| [ ] | X1-28 | Connection password resolution (config-specific) lives in generic `support::validation` | T-206 |

### X2 (`lanes/X2-security.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | X2-01 | Accept error ends the accept loop and the daemon exits 0 | T-102 |
| [ ] | X2-02 | Finished lane tasks retained in JoinSet until shutdown | T-103 |
| [ ] | X2-03 | No session cap, no write timeout, no idle timeout | T-604 |
| [ ] | X2-04 | No SO_PEERCRED check | T-604 |
| [ ] | X2-05 | is_private_dir_metadata accepts group-writable directories | T-605 |
| [ ] | X2-06 | Snapshot unbounded while frames are capped at 64 KiB | T-606 |
| [ ] | X2-07 | First-time setup echoes and stores the OBS password in plaintext | T-352, T-602 |
| [ ] | X2-08 | ServerLog redacts only the IPC copy | T-601 |
| [ ] | X2-09 | redact_json_value unused in production; message redaction repeated | T-601 |
| [ ] | X2-10 | OBS WebSocket default size limits and silent auth downgrade | T-603 |
| [ ] | X2-11 | native-tls feature unused | T-018 |
| [ ] | X2-12 | No single-instance lock; stale probe races | T-607 |
| [ ] | X2-13 | systemd unit `$` escaping, lossy paths, no hardening directives | T-608 |
| [ ] | X2-14 | Executable trust ignores owner and parent directory | T-609 |
| [ ] | X2-15 | dump-config backups collide, fake success, never pruned | T-610 |
| [ ] | X2-16 | write_atomic_with_temp_file flag argument, racy no-overwrite, no dir fsync | T-521, T-610 |
| [ ] | X2-17 | Secret policy in support::validation; obs depends on config::schema | T-206 |
| [ ] | X2-18 | Inverted dependencies and mixed socket module | T-201, T-203, T-204, T-303 |
| [ ] | X2-19 | CLI text output prints untrusted strings with control characters | T-611 |
| [ ] | X2-20 | OBS names trimmed; one bad name fails the whole refresh | T-612 |
| [ ] | X2-21 | Predictable /tmp fallbacks | T-613 |
| [ ] | X2-22 | Unbounded log file; tracing-appender unused; file open outside support::fs | T-018, T-353, T-614 |
| [ ] | X2-23 | Duplicated scanners in guard tests; no security guards | T-001, T-002 |
| [ ] | X2-24 | ipc/unix_server.rs holds five responsibilities | T-304 |
| [ ] | X2-25 | support/fs.rs mixes seven concerns | T-353 |
| [ ] | X2-26 | Config writes spread over CommandExecutor and CLI; lock in-process only | T-307 |

### X3 (`lanes/X3-performance.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | X3-01 | Per-connection OBS tasks are never cancelled on `reconnect` | T-101 |
| [ ] | X3-02 | Any `accept()` error ends the IPC accept loop and the daemon exits 0 | T-102 |
| [ ] | X3-03 | `ExecutorLanes` keeps every finished lane task in its `JoinSet` | T-103 |
| [ ] | X3-04 | Snapshot serialized to `Value` under the write lock, then deep-cloned and re-encoded per subscriber | T-702 |
| [ ] | X3-05 | One `InputVolumeChanged` = 3 frames per client, and the store always reports "changed" | T-704 |
| [ ] | X3-06 | TUI sparklines sample on every state broadcast, not on every stats poll | T-505 |
| [ ] | X3-07 | TUI redraws once per IPC message, including ignored event variants | T-507 |
| [ ] | X3-08 | TUI loop awaits daemon round-trips and a blocking fsync inline | T-508 |
| [ ] | X3-09 | Log-pane highlighting is O(chars x resources) per visible line per frame | T-706 |
| [ ] | X3-10 | Initial-state push races live broadcasts; every session subscribes to all topics at accept | T-703 |
| [ ] | X3-11 | Snapshot size cliff at `MAX_IPC_LINE_BYTES` (64 KiB) with no signal and no test | T-606 |
| [ ] | X3-12 | Events topic shares one 64-slot ring between meters and discrete events | T-708 |
| [ ] | X3-13 | Event pump clones every OBS event before applying it | T-705 |
| [ ] | X3-14 | Command handlers clone the whole `ObsSnapshot` to read one or two fields | T-705 |
| [ ] | X3-15 | Config writes (fsync) run synchronously on tokio workers | T-407 |
| [ ] | X3-16 | Blocking file log writer; `tracing-appender` declared but unused | T-018, T-711 |
| [ ] | X3-17 | Reconnect loop can busy-spin | T-113 |
| [ ] | X3-18 | `mark_connected` / `mark_disconnected` broadcast even when nothing but `updated_at` changes | T-704 |
| [ ] | X3-19 | Full refresh and stats poll issue independent OBS requests sequentially | T-707 |
| [ ] | X3-20 | Unpruned TUI meter map; `Vec` used as a queue | T-506 |
| [ ] | X3-21 | Clients decode every frame twice | T-712 |
| [ ] | X3-22 | `server/state_store.rs` mixes five responsibilities | T-305 |
| [ ] | X3-23 | No performance measurement infrastructure | T-004, T-701 |
| [ ] | X3-24 | Connection per TUI command; debouncer sends sequentially | T-508 |

### X4 (`lanes/X4-rust-contracts.md`)

| Done | Finding | Title | Task(s) |
|---|---|---|---|
| [ ] | X4-01 | Per-connection OBS tasks and the old WebSocket outlive `reconnect-obs` | T-101 |
| [ ] | X4-02 | A transient `accept()` error stops the daemon with exit 0 | T-102 |
| [ ] | X4-03 | ExecutorLanes `JoinSet` keeps every finished lane until shutdown | T-103 |
| [ ] | X4-04 | IPC sessions never see the shutdown signal | T-108 |
| [ ] | X4-05 | The CLI proxy swallows the real IPC connect error | T-110 |
| [ ] | X4-06 | Daemon startup re-wraps a typed load error as `ConfigInvalid`, which changes the exit code | T-111 |
| [ ] | X4-07 | `ObsctlError` is a god error enum living in `domain` | T-401, T-803 |
| [ ] | X4-08 | Dependency cycles `ipc → server` and `config → ipc` | T-002, T-201, T-203 |
| [ ] | X4-09 | Shared daemon state passed around as a data clump | T-003, T-307 |
| [ ] | X4-10 | TUI does blocking config I/O in an async fn and bypasses the daemon's file lock | T-407 |
| [ ] | X4-11 | Unused dependencies `anyhow` and `tracing-appender` | T-018 |
| [ ] | X4-12 | The tokio-tungstenite `native-tls` feature pulls in OpenSSL, though only ws:// is used | T-018 |
| [ ] | X4-13 | No `[lints]` table, `clippy.toml` or `rust-version` | T-018, T-520 |
| [ ] | X4-14 | Dead or test-only items in the production API, hidden by `pub` modules | T-415 |
| [ ] | X4-15 | The state broadcast deep-clones and re-serialises the whole snapshot per subscriber | T-702 |
| [ ] | X4-16 | The OBS client uses a second channel only to drop timed-out pending entries | T-709 |
| [ ] | X4-17 | Internal failures borrow OBS error codes | T-803 |
| [ ] | X4-18 | A duplicated env-mutation helper with undocumented unsafe blocks; a false safety claim in an integration test | T-005 |
| [ ] | X4-19 | `Result<(), ()>` and a `String` error channel across async boundaries | T-410, T-508 |
| [ ] | X4-20 | `ServerLog` sends the unredacted message to tracing and redacts only the IPC copy | T-601 |
| [ ] | X4-21 | `reconnect_policy` casts `u32 → i32` with possible wrap | T-520 |
| [ ] | X4-22 | The TUI failure exit code is a literal `1` | T-807 |
| [ ] | X4-23 | Manifest bloat (tokio `full`, test-only `time` macros, duplicate rand trains, deprecated serde_yaml) | T-018 |
| [ ] | X4-24 | `ObsEvent` lives inside the restricted `obs::client` module | T-312 |
| [ ] | X4-25 | Unchecked numeric casts in TUI geometry and animation code | T-520 |

### Task -> findings (reverse index)

| Task | Findings |
|---|---|
| T-001 | L04-26, L07-30, L08-08, L08-09, X1-22, X2-23 |
| T-002 | L02-24, L05-23, L06-26, L08-10, X1-01, X1-22, X2-23, X4-08 |
| T-003 | L05-14, L08-01, L08-11, L08-27, X4-09 |
| T-004 | L08-13, L08-14, L08-15, X3-23 |
| T-005 | L04-24, L06-24, L08-07, L08-18, L08-28, X4-18 |
| T-006 | L08-12 |
| T-007 | L08-19 |
| T-008 | L08-16 |
| T-009 | L06-22, X1-07 |
| T-010 | L08-20 |
| T-011 | L08-05, L08-06, L08-29 |
| T-012 | L01-05, X1-11 |
| T-013 | L05-17, L07-05, L08-22 |
| T-014 | L07-02, L08-21 |
| T-015 | L08-02, L08-26 |
| T-016 | L03-29, L08-03, L08-04, L08-23 |
| T-017 | L08-17, L08-24, L08-25, L08-30 |
| T-018 | L07-25, X2-11, X2-22, X3-16, X4-11, X4-12, X4-13, X4-23 |
| T-101 | L05-01, X3-01, X4-01 |
| T-102 | L04-06, X2-01, X3-02, X4-02 |
| T-103 | L05-02, X2-02, X3-03, X4-03 |
| T-104 | L06-01 |
| T-105 | L05-08 |
| T-106 | L03-01 |
| T-107 | L07-09 |
| T-108 | X4-04 |
| T-109 | L02-03 |
| T-110 | X4-05 |
| T-111 | X4-06 |
| T-112 | L07-10 |
| T-113 | X3-17 |
| T-201 | L04-02, X1-02, X2-18, X4-08 |
| T-202 | L07-16, X1-04 |
| T-203 | X1-03, X2-18, X4-08 |
| T-204 | L07-03, X2-18 |
| T-205 | L06-21, X1-05 |
| T-206 | L07-04, X1-28, X2-17 |
| T-207 | L07-22, X1-06 |
| T-208 | L03-28, L05-17, L07-15, X1-26 |
| T-209 | X1-01 |
| T-301 | L04-01, L04-23, L08-21, X1-08 |
| T-302 | L04-27 |
| T-303 | L04-08, L04-09, L04-10, L07-07, X2-18 |
| T-304 | L04-07, X2-24 |
| T-305 | L05-05, L05-23, X1-12, X3-22 |
| T-306 | L05-06, X1-17 |
| T-307 | L05-06, L05-07, X2-26, X4-09 |
| T-308 | L05-06, L05-16 |
| T-309 | L05-11, X1-27 |
| T-310 | L05-24 |
| T-311 | L05-03, L05-13, X1-10, X1-21 |
| T-312 | L06-04, L06-08, X1-24, X4-24 |
| T-313 | L06-05, L06-06 |
| T-314 | L05-09, L05-18, L05-21, L05-23, L06-03, X1-09 |
| T-315 | L06-13, L06-20, L07-28, X1-20 |
| T-316 | L01-04, L01-05, L02-07, L06-11, X1-11, X1-19 |
| T-320 | L01-02 |
| T-321 | L01-06, L01-10, L02-04, L03-05, L06-16, X1-14 |
| T-322 | L01-14 |
| T-323 | L01-08, L01-09, L01-12, L01-13, L01-19 |
| T-324 | L01-07, L01-11, L01-25 |
| T-325 | L01-01, L01-03, L01-16, L01-20, X1-13 |
| T-326 | L01-17, L02-10 |
| T-327 | L01-24 |
| T-330 | L01-22, L02-09, L03-18 |
| T-331 | L02-22 |
| T-332 | L02-01, L02-05, L02-13, L02-17, L02-23, X1-21 |
| T-333 | L02-01, L02-10, L02-18, L02-19 |
| T-334 | L01-23, L02-01, L02-06, L02-08, L02-24 |
| T-340 | L03-03 |
| T-341 | L03-04, L03-24 |
| T-342 | L03-09, L03-10, L03-19, L03-21 |
| T-343 | L03-06 |
| T-344 | L03-07, L03-17 |
| T-345 | L03-08 |
| T-346 | L02-15, L02-16, L03-22 |
| T-350 | L07-01, L07-14, L07-26, X1-16 |
| T-351 | L07-01, L07-19 |
| T-352 | L07-12, X2-07 |
| T-353 | L07-07, X2-22, X2-25 |
| T-354 | L07-17 |
| T-401 | L06-02, X1-23, X4-07 |
| T-402 | L05-04, X1-11 |
| T-403 | L06-10, X1-07 |
| T-404 | L02-21, L06-14, L06-15, L06-25, X1-15 |
| T-405 | L01-21, L06-12 |
| T-406 | L06-19 |
| T-407 | L02-12, L05-20, L07-29, X1-18, X3-15, X4-10 |
| T-408 | L04-03, L04-12, L04-14, L05-22 |
| T-409 | L04-17, L05-12 |
| T-410 | L04-04, L04-05, X4-19 |
| T-411 | L05-11, L05-18 |
| T-412 | L04-11, L04-16, L04-19 |
| T-413 | L02-14 |
| T-414 | X1-21 |
| T-415 | L02-25, L05-14, X1-25, X4-14 |
| T-501 | L01-15, L03-20, L06-09, L07-08 |
| T-502 | L03-26, L04-25, L07-21 |
| T-503 | L01-12, L03-02 |
| T-504 | L01-17, L02-11 |
| T-505 | L01-08, L01-18, X3-06 |
| T-506 | L01-13, X3-20 |
| T-507 | L01-19, X3-07 |
| T-508 | L02-02, X3-08, X3-24, X4-19 |
| T-509 | L01-05, X1-11 |
| T-510 | L03-11, L03-14, L03-15, L03-25 |
| T-511 | L03-12, L03-13, L07-20 |
| T-512 | L03-16, L03-27 |
| T-513 | L03-23 |
| T-514 | L02-20 |
| T-515 | L02-22 |
| T-516 | L06-17 |
| T-517 | L07-23 |
| T-518 | L06-23 |
| T-519 | L07-18 |
| T-520 | X4-13, X4-21, X4-25 |
| T-521 | L07-06, X2-16 |
| T-601 | L07-24, X2-08, X2-09, X4-20 |
| T-602 | L07-12, X2-07 |
| T-603 | X2-10 |
| T-604 | L04-21, X2-03, X2-04 |
| T-605 | X2-05 |
| T-606 | X2-06, X3-11 |
| T-607 | X2-12 |
| T-608 | L07-11, X2-13 |
| T-609 | X2-14 |
| T-610 | L07-17, X2-15, X2-16 |
| T-611 | X2-19 |
| T-612 | X2-20 |
| T-613 | L05-19, X2-21 |
| T-614 | X2-22 |
| T-615 | L04-18, L04-20 |
| T-701 | X3-23 |
| T-702 | L04-22, X3-04, X4-15 |
| T-703 | L04-15, X3-10 |
| T-704 | X3-05, X3-18 |
| T-705 | L05-15, X3-13, X3-14 |
| T-706 | X3-09 |
| T-707 | X3-19 |
| T-708 | X3-12 |
| T-709 | L06-07, X4-16 |
| T-710 | L05-10 |
| T-711 | X3-16 |
| T-712 | X3-21 |
| T-801 | L05-12 |
| T-802 | L02-12, X1-18 |
| T-803 | X4-07, X4-17 |
| T-804 | L04-20 |
| T-805 | L04-13 |
| T-806 | L06-18 |
| T-807 | L07-13, X4-22 |
| T-808 | L07-27 |
