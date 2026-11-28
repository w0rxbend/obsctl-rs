# Lane X1 — Architecture and DDD (whole `src/` module graph)

- Lane: X1-architecture-ddd
- Scope: all of `src/` — structure, top-level and file-level dependency graph, `mod.rs` files, `use` statements and inline `crate::` paths, public items, bounded contexts.
- Date: 2026-11-28
- Repo: `/home/worxbend/Projects/obsctl-rs` (crate `obsctl-rs`, lib `obsctl_rs`, binary `obsctl`, edition 2024, HEAD `89a1e92`)
- Status of this file: reviewer output adversarially verified line by line against HEAD. 28 findings in, 28 kept (18 CONFIRMED, 10 ADJUSTED), 0 refuted.

## 1. Skills applied

| Skill | How it was applied |
|---|---|
| architecture | Ranked quality attributes (evolvability > enforceability > churn cost). Compared "one crate + rule-table guards" vs "Cargo workspace"; chose the first with explicit revisit triggers (section 4.6). |
| strategic-ddd | Classified subdomains (core / supporting / generic), wrote the context map from existing code, named relationships (ACL for `obs`, Open Host Service + Published Language for `ipc::protocol`, shared kernel for `ObsctlError` and the config file schema). |
| architecture-patterns | Modular monolith, dependency rule pointing inward, mechanical enforcement via source-scanning tests, incremental migration with `pub use` shims. |
| code-review-and-quality | Five-axis pass; "does the refactor relocate or reduce complexity" check drove the prior-round assessment; file size as presumptive blocker for god files. |
| rust-systems-contracts | `pub mod` surface + deep integration-test imports treated as a compatibility contract (hence shims); lock-ordering and `Ordering::Relaxed` invariants called out. |
| refactoring-guru | Every finding names the smell, the smallest technique, and a stop condition. Characterization tests required where TUI and daemon rules diverge. |
| clean-code-guard / code-perfection / code-complete | Smell vocabulary (Large Class, Divergent Change, Data Clumps, Feature Envy, Duplicate Code, Dead Code) applied to the verified evidence. |

Did not apply:
- architecture-review: needs the Ontoly CLI/MCP; `which ontoly` returned not found. The graph and SCCs were computed instead by a script over production source (comments and `#[cfg(test)]` modules stripped, grouped `use crate::{..}` expanded, inline `crate::` paths counted, Tarjan SCC at module and file level).
- security-best-practices: per-framework references are Python/JS/Go only; not applicable to this Rust crate.
- frontend-* / performance-engineering / workflow-authoring: out of this lane's scope (TUI internals are lanes L01/L02, performance is X3).
- No cargo commands were run (lane is read-only).

## 2. Summary

Severity counts: high 7, medium 12, low 9. Refuted 0.

1. **Top-level module graph is cyclic** (X1-01, high). Six modules form one strongly connected component: `config, ipc, localization, obs, runtime, server`. Five back-edges cause it (X1-02..X1-06). None is caught by today's guards.
2. **`ipc` imports `server`** for a 55-line counter (`ClientRegistry`) (X1-02, high). Pure move fixes it.
3. **The published IPC language lives in the OBS adapter** (X1-07, high). `ObsSnapshot`, `ServerStatus`, `SceneProfileState` are defined in `obs::state`, nothing in `src/obs` uses them, and `ObsStats::from_response` parses obs-websocket keys inside a wire type.
4. **The OBS anti-corruption layer covers events but not responses** (X1-09, high). obs-websocket keys (`sceneName`, `outputActive`, `inputVolumeMul`, ...) are parsed in `server/snapshot_refresh.rs`, `server/stats_poller.rs`, `server/command_executor.rs`; scene/input list extraction is duplicated.
5. **Three god types/files survive the prior split rounds**: `CommandExecutor` (1054 prod lines, 7 contexts, X1-10), `TuiModel` (1703 prod lines, ~120 methods, X1-13), `ipc/protocol.rs` (905 prod lines, 8 concerns, X1-08). Plus `state_store.rs` (X1-12) and `cli/router.rs` (X1-16).
6. **Scene-profile rules are duplicated and already diverge** (X1-11, high). Name equality written 3 times; "hidden count" computed by two different algorithms in daemon and TUI.
7. **TUI has internal cycles** (model -> widgets/input/keymap/completion; actions <-> app) (X1-14).
8. **Config file has two uncoordinated cross-process writers** (TUI theme save vs daemon edits), so a lost update is possible (X1-18).
9. **Guards enforce 3 rules, duplicate ~200 lines of scanner, ignore inline paths and cycles** (X1-22). Fix this first so every later step can ratchet.
10. No module corresponds to a bounded context; a scene-profile change touches ~22 files (X1-21).

## 3. Prior refactor assessment

Checked with `git show --stat` and file-size history (model / executor / actions / protocol / state_store at `d10cb6f` = 1519/868/672/1645/1149 lines; at `b011b90` and HEAD = 2948/1117/1327/2079/1478).

Verdict: the rounds removed real duplication and fixed real bugs, but most "splits" moved code into sibling files of the same technical folder. They added no directory modules, no dependency rules, no context boundaries. Two god files regrew from feature work between rounds.

- `c516762`: `ServerLog` (`log_relay`) and `SessionWriter` are real consolidations. `obs/event_decoder.rs` is a real ACL for events, but request/response JSON parsing stayed in the server (X1-09).
- `5ba49a8`: dedupe / i18n / dead-code pass. Cosmetic for architecture. Made `public_error_code` the single entry (good).
- `b011b90` "split oversized modules": `obs_supervisor` -> `stats_poller` + `snapshot_refresh` is a real job separation, but raw obs-websocket keys moved with it (ACL leak now in two files). `command_args.rs` is a real pure-decoding seam. Executor handlers were not split (still 1054 prod lines). It **added** +239 lines to `ipc/protocol.rs` (result DTOs) and +138 to `tui/model.rs` (`apply_snapshot`). Keymap single table is a real duplication fix.
- `2e30b98` (Sonar): cognitive-complexity extractions and macros. Guard-test scanners split into helpers but stayed duplicated across `tests/architecture_boundaries.rs` and `tests/dependency_boundaries.rs` (X1-22).
- `96a1236`: `StateStore::commit()` single write path and exhaustive `needs_full_refresh` are real invariant work. `daemon.rs` shrank by moving socket lifecycle into `ipc::socket_path` — the origin of config's ipc dependency (X1-03).
- `26c7d26`: `Startup` resolution centralised (real), but `router.rs` is still a 654-line multi-mode file (X1-16).
- `d10cb6f`: `app.rs` split into `actions` / `daemon` / `render` by technical role. Introduced the `actions <-> app` cycle (`spawn_session_forwarder`). `actions.rs` later doubled (672 -> 1327) and `model.rs` doubled (1519 -> 2948) with the scene-profile commits (`e9b9b16`, `0d43db1`).
- `64156bb`: `widgets/chrome` shared vocabulary is a real presentation abstraction. Keep.
- `1d71ff0`: feature (design tokens), not a refactor.

Do not re-propose: `ServerLog`, `SessionWriter`, `command_args` extraction, existence of `stats_poller` / `snapshot_refresh`, keymap single table, `StateStore::commit()`, `Startup` struct, chrome vocabulary, `PublicErrorCode::ALL` derivation.

## 4. Proposed module split

### 4.1 Context map (from code)

- Core: Scene control (scenes, program scene, aliases/shortcuts/row numbers), Audio control (inputs, mute, volume, meters), Scene profiles (obsctl-specific visibility sets).
- Supporting: Outputs and telemetry (stream/record, stats, bitrate), OBS selections (profiles, scene collections), Configuration (file format shared with Crystal obsctl), Daemon IPC (Open Host Service + Published Language = `ipc::protocol`), OBS link (supervisor, refresh, reconnect).
- Generic: obs-websocket (external context behind ACL = `src/obs`), Service management (systemd), Localization.
- Relationships: `server -> obs` = ACL (leaky for responses, X1-09). `cli/tui -> server` = OHS via `ipc::protocol`, clients conformist. Daemon and TUI share the config file schema = shared kernel (two writers today, X1-18). `ObsctlError` = shared kernel across all layers (X1-23).

Layers, inner to outer: `error`/`platform`/`support` -> `domain` -> adapters (`obs`, `ipc`, `config`, `localization`, `service`, `runtime`) -> application (`server`) -> presentation (`cli`, `tui`). Composition roots: `cli::router`, `server::daemon`, `tui::app`.

### 4.2 Before tree (relevant parts, HEAD)

```
src/
  lib.rs main.rs localization.rs
  cli/      args.rs router.rs(1155) client_commands.rs
  config/   model.rs schema.rs(1051) loader.rs writer.rs dump.rs paths.rs
  domain/   command.rs parser.rs(999) aliases.rs names.rs volume.rs scene_profiles.rs errors.rs result.rs
  ipc/      protocol.rs(2079) codec.rs session.rs unix_server.rs(1066) unix_client.rs socket_path.rs(853)
  obs/      client.rs(760) connection.rs auth.rs requests.rs state.rs protocol.rs validation.rs event_decoder.rs
  runtime/  logger.rs shutdown.rs reconnect_policy.rs
  server/   client_registry.rs command_args.rs command_executor.rs(1117) command_lanes.rs daemon.rs
            log_relay.rs obs_event_adapter.rs obs_supervisor.rs options.rs snapshot_refresh.rs
            state_store.rs(1478) stats_poller.rs
  service/  installer.rs systemd_user_service.rs
  support/  fs.rs redaction.rs validation.rs json.rs
  tui/      app.rs actions.rs(1327) model.rs(2948) input.rs(1066) keymap.rs mouse.rs completion.rs
            daemon.rs session.rs event_applier.rs render.rs layout.rs theme.rs anim.rs spinner.rs series.rs widgets/*
```

### 4.3 After tree

`NEW` = new file; `<-` = moved from; `shim` = `pub use` at old path until tests migrate.

```
src/
  lib.rs                      + pub mod error; pub mod platform;
  error.rs        NEW <- domain/errors.rs + domain/result.rs            [X1-23]
  platform/       NEW leaf (deps: support only)
    mod.rs
    paths.rs      <- config/paths.rs                                   [X1-04]
    socket_path.rs <- ipc/socket_path.rs resolution half               [X1-03]
  support/        fs.rs redaction.rs validation.rs(minus password) json.rs   [X1-28]
  domain/         (pure; deps: error, support)
    names.rs aliases.rs volume.rs
    scene_profiles/ mod.rs(SceneVisibility) naming.rs catalog.rs effects.rs  [X1-11]
    errors.rs result.rs       shims -> crate::error
  ipc/            (deps: error, domain, support, platform)
    protocol/ mod.rs limits.rs envelope.rs commands.rs topics.rs events.rs
              logs.rs results.rs errors.rs state.rs(<- obs/state.rs)   [X1-07, X1-08, X1-19]
    client_registry.rs <- server/client_registry.rs                    [X1-02]
    socket_path.rs     lifecycle only + re-export platform::socket_path [X1-03]
    codec.rs session.rs unix_client.rs unix_server.rs
  obs/            (ACL; deps: error, domain, support)
    client.rs handshake.rs(NEW) events.rs(NEW, ObsEvent)               [X1-24]
    queries.rs(NEW typed response decoding)                            [X1-09]
    connection.rs(from_config removed) event_decoder.rs requests.rs protocol.rs auth.rs validation.rs  [X1-05]
  config/         (deps: error, domain, support, platform, localization)
    model.rs schema.rs loader.rs writer.rs dump.rs
    ui.rs(NEW <- domain/parser.rs prefix items)                        [X1-15]
    secrets.rs(NEW <- support/validation.rs password resolution)       [X1-28]
    store.rs(NEW cross-process locked read-modify-write)               [X1-18]
    paths.rs  shim
  localization.rs (deps: support, platform)
  runtime/        logger.rs shutdown.rs                                [X1-06]
  service/        installer.rs systemd_user_service.rs hints.rs(NEW)   [X1-26]
  server/         (application; deps: all except cli, tui)
    mod.rs  (+ shims: command_executor, command_args, command_lanes, state_store, client_registry)
    daemon.rs options.rs(headless removed) log_relay.rs
    context.rs NEW (ObsLink, SharedConfig)                             [X1-17]
    commands/ mod.rs args.rs lanes.rs reply.rs status.rs scenes.rs selections.rs
              audio.rs outputs.rs config_admin.rs scene_profiles.rs lifecycle.rs   [X1-10]
    state/    mod.rs store.rs reducer.rs projection.rs refresh_model.rs metrics.rs [X1-12]
    obs_link/ mod.rs supervisor.rs snapshot_refresh.rs stats_poller.rs
              event_adapter.rs reconnect_policy.rs connection_params.rs        [X1-05, X1-06, X1-27]
  tui/            (deps: error, domain, ipc::{protocol,unix_client,codec}, config, localization, support, platform, service::hints)
    app.rs action.rs(NEW leaf: TuiAction, SceneProfileAction)          [X1-14]
    model/ mod.rs focus.rs snapshot_view.rs resource_index.rs meters.rs metrics.rs palette.rs
           text_field.rs logs.rs theme_picker.rs key_sequence.rs scene_profile_editor.rs  [X1-13]
    palette/ grammar.rs(<- domain/parser.rs) command.rs(<- domain/command.rs) completion.rs(<- tui/completion.rs)  [X1-14, X1-15]
    actions/ mod.rs scene_profile.rs theme.rs                          [X1-21]
    settings_store.rs NEW (persist_theme_choice)                       [X1-18]
    daemon.rs session.rs(+spawn_session_forwarder) event_applier.rs
    input.rs keymap.rs mouse.rs render.rs layout.rs theme.rs anim.rs spinner.rs series.rs widgets/*
  cli/            args.rs router.rs startup.rs init_wizard.rs validate.rs service_cmd.rs proxy.rs client_commands.rs  [X1-16]
```

### 4.4 Move table (summary; exact items in each finding)

| Item | From | To | Finding |
|---|---|---|---|
| `ClientRegistry`, `ClientGuard` | `src/server/client_registry.rs` | `src/ipc/client_registry.rs` | X1-02 |
| `default_socket_path`, `require_absolute`, `validate_socket_path`, `parse_server_socket_path`, `parse_optional_server_socket_path`, `resolve_server_socket_path`, `is_valid_runtime_dir`, `SocketPathValidationError` | `src/ipc/socket_path.rs` | `src/platform/socket_path.rs` | X1-03 |
| `default_config_path`, `config_path`, `locales_dir` | `src/config/paths.rs` | `src/platform/paths.rs` | X1-04 |
| `ObsConnectionParams::from_config` (+ its unit tests) | `src/obs/connection.rs:29-44` | `src/server/obs_link/connection_params.rs` | X1-05 |
| `ReconnectPolicy` | `src/runtime/reconnect_policy.rs` | `src/server/obs_link/reconnect_policy.rs` | X1-06 |
| `ObsSnapshot`, `SceneState`, `AudioState`, `ObsStats`, `SceneProfileState`, `ServerStatus` | `src/obs/state.rs` | `src/ipc/protocol/state.rs` | X1-07 |
| `ObsStats::from_response` | `src/obs/state.rs:103` | `src/obs/queries.rs` (`decode_stats`) | X1-07/X1-09 |
| protocol groups (limits, envelope, commands, topics, events, logs, results, errors) | `src/ipc/protocol.rs` | `src/ipc/protocol/*.rs` | X1-08 |
| `fetch_*`, `ListingRequest`, response key parsing | `src/server/snapshot_refresh.rs`, `stats_poller.rs`, `command_executor.rs` | `src/obs/queries.rs` | X1-09 |
| `cmd_*` handlers by context | `src/server/command_executor.rs` | `src/server/commands/*.rs` | X1-10 |
| `same_scene_profile_name`, hidden-count, catalog invariants | `server/command_executor.rs`, `tui/model.rs`, `config/model.rs` | `src/domain/scene_profiles/*` | X1-11 |
| store / reducer / projection / refresh DTOs / metrics | `src/server/state_store.rs` | `src/server/state/*.rs` | X1-12 |
| sub-states of `TuiModel` | `src/tui/model.rs` | `src/tui/model/*.rs` | X1-13 |
| `ResourceIndex` | `src/tui/widgets/logs.rs:219` | `src/tui/model/resource_index.rs` | X1-14 |
| `TuiAction`, `SceneProfileAction` | `src/tui/input.rs:13,114` | `src/tui/action.rs` | X1-14 |
| `spawn_session_forwarder` | `src/tui/app.rs:436` | `src/tui/session.rs` | X1-14 |
| palette prefix items | `src/domain/parser.rs:8-43` | `src/config/ui.rs` | X1-15 |
| palette grammar / command | `src/domain/parser.rs`, `src/domain/command.rs` | `src/tui/palette/` | X1-15 |
| CLI modes | `src/cli/router.rs` | `src/cli/{startup,init_wizard,validate,service_cmd,proxy}.rs` | X1-16 |
| `persist_theme_choice` | `src/tui/actions.rs:677-690` | `src/tui/settings_store.rs` | X1-18 |
| `MAX_HIDDEN_SCENES_PER_PROFILE` | `server/command_args.rs:66`, `tui/daemon.rs:268` | `src/ipc/protocol/limits.rs` | X1-19 |
| `ObsctlError`, `Result` | `src/domain/errors.rs`, `src/domain/result.rs` | `src/error.rs` | X1-23 |
| `ObsEvent`; handshake fns | `src/obs/client.rs` | `src/obs/events.rs`; `src/obs/handshake.rs` | X1-24 |
| `SYSTEMCTL_ENABLE_HINT` | `src/service/systemd_user_service.rs:14` | `src/service/hints.rs` | X1-26 |
| `PasswordConfigError`, `resolve_connection_password` | `src/support/validation.rs:84-138,253` | `src/config/secrets.rs` | X1-28 |

### 4.5 Dependency rules to encode (X1-22)

Scan `use` statements **and** inline `crate::` paths, production source only.

- R1 `support` -> `support` only.
- R2 `platform` -> `support`, `platform`.
- R3 `error` -> nothing in crate.
- R4 `domain` -> `error`, `support`, `domain`.
- R5 `localization` -> `support`, `platform`.
- R6 `ipc` -> `error`, `domain`, `support`, `platform`, `ipc` (no `obs`, `server`, `config`, `tui`, `cli`, `service`).
- R7 `obs` -> `error`, `domain`, `support`, `obs` (no `config`, `ipc`, `server`, `tui`, `cli`).
- R8 `config` -> `error`, `domain`, `support`, `platform`, `localization`, `config`.
- R9 `runtime` -> `support`, `platform`, `runtime`.
- R10 `service` -> `error`, `support`, `platform`, `service`.
- R11 `server` -> anything except `tui`, `cli`.
- R12 `tui` -> `error`, `domain`, `ipc::{protocol,unix_client,codec}`, `config`, `localization`, `support`, `platform`, `service::hints`, `tui`.
- R13 `cli` -> anything; only `cli/router.rs` and `cli/service_cmd.rs` may import `server`, `tui::app`, `service::installer`.
- R14 `tui/model*` must not import `tui::{input, keymap, mouse, actions, widgets, render, app, palette::completion}`.
- R15 `tui/widgets` must not import `tui::{actions, app, input, mouse, daemon}`.
- R16 top-level module graph acyclic (Tarjan).

Introduce as a ratchet: a `KNOWN_VIOLATIONS` list that must only shrink; each fix removes its entries.

Coherence check by verifier: the rules are consistent with the after-tree. `config -> localization` (schema validates `ui.locale` against `SUPPORTED_LOCALES`) and `localization -> platform` give no cycle once `paths` leaves `config`. `ipc -> domain` is needed by `AudioState` (`domain::volume`) after X1-07, and is allowed. `tui -> obs` disappears after X1-07, so R12 is stricter than today's guard; until X1-07 lands, keep `obs::state` in `KNOWN_VIOLATIONS`.

### 4.6 Migration order (each step independently green)

1. X1-22 guard infrastructure with ratchet.
2. Cycle breakers: X1-02, X1-04, X1-03, X1-05, X1-06, X1-28, X1-26 (pure moves). X1-01 closes when the SCC is empty.
3. X1-08 protocol split, X1-09 obs queries, then X1-07 snapshot move.
4. X1-24 obs split, X1-20 rule dedupe, X1-19 constant.
5. X1-17 context objects, X1-12 state split, X1-10 commands split, X1-11 scene-profile domain, X1-27 co-location.
6. TUI: X1-14 cycles, X1-15 palette move, X1-13 model extract, X1-18 config writer, X1-21 actions per context.
7. X1-16 CLI split.
8. X1-23 error kernel, X1-25 visibility narrowing, delete shims.

Workspace split: not now. Single binary, single owner, ~23k prod lines; the top-level SCC blocks any crate extraction; tests bind deep paths. Revisit when (a) zero top-level cycles held for one release with the ratchet at zero, and (b) build time is a measured pain or a second wire-contract consumer appears. First extraction then: `obsctl-protocol` (error kernel + `ipc::protocol` incl. `ObsSnapshot`), then `obsctl-domain`.

Shim policy for every move: keep `pub mod old { pub use crate::new::*; }` at the old path in the same commit (integration tests import deep paths such as `obsctl_rs::server::client_registry::ClientRegistry`, `obsctl_rs::server::command_executor::*`, `obsctl_rs::obs::connection::*`, `obsctl_rs::tui::{model,input,mouse,theme,layout,spinner}`). Migrate tests in a follow-up commit, then delete shims. Exception: X1-07 (a shim at `obs::state` would add an `obs -> ipc` edge; update imports in the same commit instead).

Standard verification for every step:

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
cargo test --test architecture_boundaries --test dependency_boundaries
```

## 5. Findings

Ordered by severity, then ID.

---

### X1-01 — Top-level module graph has a 6-module dependency cycle

- Severity: high. Category: boundary-violation. Effort: M (umbrella; the work is in X1-02..X1-06).
- Smell: Cyclic Dependency / Inappropriate Intimacy between layers.
- Locations:
  - `src/ipc/unix_server.rs:20` — `use crate::server::client_registry::ClientRegistry;`
  - `src/config/loader.rs:5` — `use crate::ipc::socket_path::resolve_server_socket_path;`
  - `src/config/schema.rs:80,84` — inline `crate::localization::SUPPORTED_LOCALES`
  - `src/localization.rs:41,189` — inline `crate::config::paths::locales_dir`
  - `src/obs/connection.rs:3-4` — `use crate::config::model::ConnectionConfig; use crate::config::schema::validate_connection_config;`
  - `src/runtime/reconnect_policy.rs:5` — `use crate::config::model::ReconnectConfig;`
- Evidence: top-level edges (production source): `cli->{config,domain,ipc,localization,runtime,server,service,support,tui}`, `config->{domain,ipc,localization,support}`, `domain->{support}`, `ipc->{domain,server,support}`, `localization->{config,support}`, `obs->{config,domain,support}`, `runtime->{config,support}`, `server->{config,domain,ipc,obs,runtime,support}`, `service->{domain,support}`, `tui->{config,domain,ipc,obs,service}`. Tarjan SCC = `{config, ipc, localization, obs, runtime, server}`.
- Impact: no module in the SCC can be reasoned about, tested or extracted in isolation; infrastructure adapters (`obs`, `ipc`) transitively depend on the application layer (`server`). Current guards catch none of these edges.
- Recommendation:
  1. Land X1-02, X1-04, X1-03, X1-05, X1-06 as five independent commits, each with shims.
  2. After each, re-run the graph guard from X1-22 and confirm the SCC shrinks.
  3. Target: DAG `support/platform/error -> domain -> {ipc, obs, config, localization, service, runtime} -> server -> cli`; `tui -> {ipc, config, domain, localization}`.
  4. Turn on rule R16 (acyclic) in `tests/dependency_boundaries.rs` once the SCC is empty.
- Technique: Move Module / Move Function per back-edge, then an acyclicity fitness function.
- Target paths: `src/platform/`, `src/ipc/client_registry.rs`, `src/server/obs_link/`, `tests/dependency_boundaries.rs`.
- Risk: low per step with shims.
- depends_on: X1-02, X1-03, X1-04, X1-05, X1-06, X1-22.
- Verification: standard set; guard asserts zero top-level SCCs.
- Skills: architecture, architecture-patterns, rust-systems-contracts.
- Verifier: ADJUSTED — all six edges confirmed at the cited lines; the reviewer referenced the graph guard as "X1-24", the guard is X1-22 (X1-24 is the obs split). depends_on fixed.

---

### X1-02 — IPC transport imports the server layer for a connection counter

- Severity: high. Category: boundary-violation. Effort: S.
- Smell: Misplaced Class / Inappropriate Intimacy.
- Locations: `src/server/client_registry.rs:1-55` (whole file, 55 lines incl. tests); `src/ipc/unix_server.rs:20`; `src/server/command_executor.rs:43`; `src/server/daemon.rs:14`; `src/server/command_lanes.rs:113` (test module).
- Evidence: `ClientRegistry` is an `AtomicUsize` counter with an RAII guard; no server dependencies. It is the only reason `ipc` depends on `server`.
- Impact: closes the `ipc <-> server` cycle; `ipc` cannot be compiled/tested alone; existing guard only forbids `ipc -> obs`.
- Recommendation:
  1. `git mv src/server/client_registry.rs src/ipc/client_registry.rs`; add `pub mod client_registry;` to `src/ipc/mod.rs`.
  2. In `src/server/mod.rs` replace `pub mod client_registry;` with `pub mod client_registry { pub use crate::ipc::client_registry::*; }` (keeps `obsctl_rs::server::client_registry::ClientRegistry` used by `tests/server_integration.rs`).
  3. Update `unix_server.rs:20`, `command_executor.rs:43`, `daemon.rs:14`, `command_lanes.rs:113` to `crate::ipc::client_registry`.
  4. Add rule "`src/ipc` must not import `crate::server`" to `tests/dependency_boundaries.rs`.
  5. Follow-up commit: migrate tests to the new path, delete shim.
- Technique: Move Module.
- Target paths: `src/ipc/client_registry.rs`, `src/ipc/mod.rs`, `src/server/mod.rs`.
- Risk: very low.
- depends_on: none.
- Verification: `cargo test --lib ipc::`; `cargo test --test server_integration`; `cargo test --test dependency_boundaries`.
- Skills: refactoring-guru, architecture-patterns.
- Verifier: CONFIRMED (added the `command_lanes.rs:113` test import).

---

### X1-07 — Published IPC language lives in the OBS adapter and embeds obs-websocket parsing

- Severity: high. Category: ddd-misplacement. Effort: M.
- Smell: Misplaced Class; leaky anti-corruption layer.
- Locations: `src/obs/state.rs` (239 lines; prod 1-123: `ObsSnapshot` from line 6, `ObsStats` + `from_response` at 103, `SceneProfileState` ~130, `SceneState`/`AudioState`, `ServerStatus` ~199); importers: `src/server/command_executor.rs:39`, `src/server/state_store.rs`, `src/server/stats_poller.rs:63`, `src/tui/model.rs:8`, `src/tui/event_applier.rs`, `src/tui/{actions,completion,mouse}.rs`, `src/tui/widgets/{audio,logs,scenes}.rs`, `src/ipc/protocol.rs:909` (test module only), `tests/tui_session.rs`, `tests/tui_widget_rendering.rs`.
- Evidence: CLAUDE.md: `ObsSnapshot` crosses IPC as the `state` topic payload (wire contract). No file under `src/obs` other than `state.rs` references `ObsSnapshot`/`ObsStats` (verified by grep). `ServerStatus` is daemon status (pid, socket path, client count). `obs/state.rs:124` doc says `SceneProfileState` lives there only because `obs::state` is the module the TUI may import. `ObsStats::from_response` reads obs-websocket keys (`cpuUsage`, `renderSkippedFrames`, ...) inside a wire type, so the TUI compiles OBS protocol parsing.
- Impact: Open Host Service contract owned by the wrong module; wire changes invisible in `ipc::protocol` review; TUI depends on `obs`.
- Recommendation:
  1. Prereq X1-09: move `ObsStats::from_response` body into `src/obs/queries.rs` as `pub fn decode_stats(v: &serde_json::Value) -> ObsStats`; update `stats_poller.rs:63`; move its two unit tests (`obs/state.rs:214-238`).
  2. Prereq X1-08: create `src/ipc/protocol/state.rs`. Move `ObsSnapshot`, `SceneState`, `AudioState` (+ `set_level`/`set_level_with_db`/`clear_level`), `ObsStats` (struct only), `SceneProfileState`, `ServerStatus` verbatim. Serde attributes and field order unchanged, so the wire is byte-identical.
  3. `pub use state::*;` from `ipc::protocol`.
  4. In the same commit update all importers listed above (no shim at `obs::state`: it would add an `obs -> ipc` edge). Delete `src/obs/state.rs`; remove from `src/obs/mod.rs`.
  5. Update CLAUDE.md (architecture table: `obs::state` row and "`ObsSnapshot` (in `obs::state`)" sentence; enforced-boundaries bullet "may use `obs::state` types") in the same change.
  6. Guard: `src/tui` must not import `crate::obs::*` (R12).
  7. Add a unit test in `ipc/protocol/state.rs` that serializes `ObsSnapshot::default()` and asserts the key set (pin it before the move from the old location).
- Technique: Move Module + Move Function.
- Target paths: `src/ipc/protocol/state.rs`, `src/obs/queries.rs`, `src/obs/mod.rs`, `CLAUDE.md`.
- Risk: wire contract — do not touch serde attributes; rely on `server_integration` snapshot assertions from the real server path.
- depends_on: X1-08, X1-09.
- Verification: `cargo test --all-targets --all-features`; `cargo test --test tui_widget_rendering --test tui_session --test server_integration`; `cargo test --test architecture_boundaries`.
- Skills: strategic-ddd, rust-systems-contracts, architecture-patterns.
- Verifier: CONFIRMED (noted the test-only `ipc/protocol.rs:909` import and CLAUDE.md lines that must change together).

---

### X1-09 — obs-websocket response keys are parsed in the server layer

- Severity: high. Category: ddd-misplacement. Effort: M.
- Smell: Feature Envy; Primitive Obsession (`serde_json::Value` crosses the adapter boundary); Duplicate Code.
- Locations:
  - `src/server/snapshot_refresh.rs:214` (`"scenes","sceneName"`), `:220-230` (`currentProgramSceneName` + token validation), `:245` (`inputName`), `:269-304` (`ListingRequest`, `currentProfileName`, inline `crate::obs::protocol::RequestData`, `crate::obs::validation::extract_string_array`), `:333-342` (`outputActive`), `:361-398` (`inputMuted`, `inputVolumeMul`, finiteness check).
  - `src/server/stats_poller.rs:60-102` (`outputActive`, `outputBytes`, `outputDuration`).
  - `src/server/command_executor.rs:35-41` (`use crate::obs::{protocol::RequestData, validation::extract_resource_names, ...}`), `:350-365` (`outputActive` on toggle), `:414-424` (`scenes`/`sceneName`, `inputs`/`inputName` — duplicate of `snapshot_refresh.rs:214/245`).
  - `src/obs/state.rs:103-117` (`ObsStats::from_response`).
- Evidence: verified by grep for each key. `c516762` created `obs/event_decoder.rs` to keep event keys inside `src/obs`; responses never got the same treatment.
- Impact: an obs-websocket field rename needs edits in 4 server files; duplicated list extraction; server tests need hand-written OBS JSON.
- Recommendation:
  1. Create `src/obs/queries.rs` with async typed reads on `&ObsClient`: `scene_list() -> Result<Vec<String>>`, `current_program_scene() -> Result<String>` (incl. the token validation at `snapshot_refresh.rs:229`), `input_list() -> Result<Vec<String>>`, `input_mute(name) -> Option<bool>`, `input_volume(name) -> Option<f64>` (filtered by `domain::volume::is_valid_multiplier`), `named_listing(kind) -> (Vec<String>, Option<String>)`, `output_status(kind) -> OutputStatus { active: Option<bool>, bytes: Option<u64>, duration_ms: Option<u64> }`, `stats() -> ObsStats` (absorbs `from_response`), `toggle_output(kind) -> Option<bool>`.
  2. Keep every `warn!()` text identical (log lines are user-visible via the `logs` topic).
  3. Move `ListingRequest` and the field-or-warn helper into `queries.rs`.
  4. Rewrite `snapshot_refresh.rs` `fetch_*` to call `queries`; the server keeps the fail-vs-degrade policy (scene list fatal; profiles/collections/outputs default).
  5. Replace `command_executor.rs:350-365` and `:414-424`, and `stats_poller.rs:60-102`, with `queries` calls.
  6. Guard: `src/server` must not import (or inline-reference) `crate::obs::protocol` or `crate::obs::validation`.
  7. Port the existing per-field unit tests (e.g. `stats_poller.rs:111-117`) rather than rewriting.
- Technique: Extract Module + Move Function; Introduce typed result objects.
- Target paths: `src/obs/queries.rs`, `src/server/snapshot_refresh.rs`, `src/server/stats_poller.rs`, `src/server/command_executor.rs`.
- Risk: must keep which failures are fatal and the exact warn texts.
- depends_on: none.
- Verification: `cargo test --test server_integration --test obs_client_integration`; `cargo test --lib obs::`; `cargo test --lib server::`.
- Skills: strategic-ddd, refactoring-guru, architecture-patterns.
- Verifier: ADJUSTED — inline `obs::protocol`/`obs::validation` references in `snapshot_refresh.rs` are at 269, 304, 333, 361 (reviewer cited 266/327); everything else confirmed.

---

### X1-10 — `CommandExecutor` is a god type

- Severity: high. Category: god-type. Effort: L.
- Smell: Large Class / Divergent Change / Long Parameter List (`CommandExecutorConfig`).
- Locations: `src/server/command_executor.rs` (prod 1-1054, tests 1055-1117): `53` `DumpReloadOutcome`; `58` `CommandExecutorConfig`; `71-97` fields; `133` `handle` dispatch; `190-228` status; `230` scenes; `245-283` selections; `285-333` audio; `335-365` outputs; `369-537` config admin (`cmd_dump_config`, `fetch_dumpable_obs_resources` 414, `reload_after_dump` 431, `edit_config_file` 469); `541-759` scene profiles; `761-827` validate/reload; `829-854` lifecycle; `856-873` helpers; `878-1053` free helpers (`ConfigWriteBase`, `config_write_base` 903, `config_file_would_change` 936, `serialize_result` 960, `scenes_hidden_by` 965, `same_scene_profile_name` 984, `find_scene_profile` 992, `scene_profile_position` 1000, `scene_profile_not_found` 1014, `scene_profile_name_taken` 1021, `NamedSelection` 1029).
- Evidence: 23 handlers over 7 contexts; struct holds state, obs handle, config, config path, socket path, registry, reconnecting flag, started_at, reconnect/shutdown senders, log, config-file lock. Only 2 unit tests. Misplaced doc comment: lines 943-954 document `scenes_hidden_by` but are attached to `serialize_result` (955-963) — rustdoc merges both blocks.
- Impact: any context change risks the others; every handler reaches every collaborator; handlers untestable without the full daemon.
- Recommendation (one context per commit; keep `CommandExecutor`, `CommandExecutorConfig` and the `server::command_executor` path used by `tests/server_integration.rs`):
  1. `git mv src/server/command_executor.rs src/server/commands/mod.rs`; shim `pub mod command_executor { pub use crate::server::commands::*; }` in `server/mod.rs`. Move `command_args.rs -> commands/args.rs`, `command_lanes.rs -> commands/lanes.rs` with the same shim pattern (tests import `server::command_lanes::ExecutorLanes`).
  2. `commands/reply.rs`: `serialize_result`, `warning_messages`, `log_config_warnings`. Fix the misplaced doc comment (move lines 943-954 above `scenes_hidden_by`).
  3. `commands/status.rs`: `cmd_server_status`, `cmd_obs_status`, `cmd_get_snapshot` (as an `impl CommandExecutor` block in that file — Rust allows split impl blocks within the crate).
  4. `commands/scenes.rs`: `cmd_set_scene`. `commands/selections.rs`: `cmd_set_profile`, `cmd_set_scene_collection`, `cmd_set_named_selection`, `NamedSelection`.
  5. `commands/audio.rs`: `cmd_set_mute`, `cmd_toggle_mute`, `cmd_set_volume`, `resolve_audio_target`. `commands/outputs.rs`: `cmd_toggle_stream`, `cmd_toggle_record`, `toggle_output`.
  6. `commands/config_admin.rs`: introduce `ConfigFile` (owns config path, the `config_file: Mutex<()>`, and `Arc<Mutex<Config>>`) with `edit(..)`, `reload()`, `dump(..)`; move `ConfigWriteBase`, `config_write_base`, `config_file_would_change`, `DumpReloadOutcome`, `cmd_dump_config`, `fetch_dumpable_obs_resources`, `reload_after_dump`, `edit_config_file`, `cmd_validate_config`, `cmd_reload_config`, `reload_config_from_disk`, plus the two `config_write_base_*` tests.
  7. `commands/scene_profiles.rs`: `cmd_set/clear/save/delete/list_scene_profile(s)` + `scenes_hidden_by`, `find_scene_profile`, `scene_profile_position`, `scene_profile_not_found`, `scene_profile_name_taken` (pure rules then go to domain in X1-11).
  8. `commands/lifecycle.rs`: `cmd_reconnect_obs`, `cmd_shutdown_server`.
  9. `commands/mod.rs` keeps the struct, `new()`, `serve()`, `handle()` dispatch, `require_obs`.
  Stop when `commands/mod.rs` < 250 prod lines and each context file < 300.
- Technique: Extract Class per context (application services) / Move Function.
- Target paths: `src/server/commands/{mod,args,lanes,reply,status,scenes,selections,audio,outputs,config_admin,scene_profiles,lifecycle}.rs`.
- Risk: lock-ordering invariant (config_file before config; comment at 93-95) must live inside `ConfigFile` with its comment.
- depends_on: X1-17 (optional but recommended first, so field groups move as objects).
- Verification: after each step `cargo test --test server_integration`; `cargo test --lib server::`; clippy. Add one unit test per extracted context where the collaborator set becomes small.
- Skills: refactoring-guru, architecture-patterns, code-review-and-quality.
- Verifier: ADJUSTED — reviewer listed depends_on X1-21 "fields grouped via X1-21"; field grouping is X1-17, and X1-21 itself depends on X1-10 (would be a cycle). Fixed to X1-17. Line map re-verified.

---

### X1-11 — Scene-profile domain rules live in the application layer and are duplicated (and already diverge)

- Severity: high. Category: duplication / ddd-misplacement. Effort: M.
- Smell: Duplicate Code + Anemic Domain Model + Shotgun Surgery.
- Locations:
  - `src/server/command_executor.rs:541-759` (catalog invariants inside closures passed to `edit_config_file`: rename refusal ~633-635, active-profile rename ~638-650, create-vs-replace ~652-660, delete deactivates ~715-722), `:965-976` `scenes_hidden_by`, `:984-989` `same_scene_profile_name`, `:992-1023` lookup/error helpers.
  - `src/tui/model.rs:294-298` (`SceneProfileEditor::hides`), `:369-376` (`same_scene_profile_name` copy), `:1404-1416` (`scenes_matching`), `:1430` (`scene_profile_stale_hidden`).
  - `src/config/model.rs:110-115` (`active_scene_profile` inline normalized match).
  - `src/domain/scene_profiles.rs` (holds only `SceneVisibility`).
- Evidence: name-equality rule (`normalized_name(a) == normalized_name(b)`, unusable matches nothing) written three times. Hidden count diverges:
  - Daemon `scenes_hidden_by` iterates **snapshot scenes** and counts those hidden by a `SceneVisibility` set — duplicate spellings collapse.
  - TUI `scenes_matching` iterates **hidden entries** and counts entries that match any scene — two spellings of one scene count twice.
  The daemon's own doc (943-954) claims it agrees "with the TUI's own badge"; for duplicate spellings it does not.
- Impact: rules drift between daemon and TUI; domain rules untestable without file I/O; the core subdomain has the thinnest domain model.
- Recommendation:
  1. Characterization first: unit tests pinning both functions on inputs with duplicate / case-variant spellings. Record the divergence; fixing it is a separate bug-fix change, not part of this refactor.
  2. Add `pub fn same_profile_name(a: &str, b: &str) -> bool` to `src/domain/scene_profiles.rs` (body of `command_executor.rs:984-989`); replace the three copies (`config/model.rs:110-115` becomes a `find` using it).
  3. Add `pub fn effective_hidden_count<'a>(scene_names: impl IntoIterator<Item = &'a str>, hidden: &[String]) -> usize` with the daemon algorithm; switch `scenes_hidden_by`. Switch the TUI only after the bug-fix decision.
  4. Domain catalog over a domain type `SceneProfile { name, hidden }`: `upsert(profiles, active, name, hidden, rename_from) -> Result<SaveOutcome { created, renamed }>`, `remove(.., target) -> Result<RemoveOutcome { deleted_name, deactivated }>`, `activate(.., target) -> Result<ActivateOutcome>` with the exact existing error constructors and messages (`ConfigInvalid`). `config::model::SceneProfileConfig` converts to/from `SceneProfile` so `domain` never imports `config`.
  5. Handlers become: decode args -> `ConfigFile::edit(|cfg| catalog::upsert(..))` -> result DTO.
  6. Guard: `domain` must not import `config` (R4).
  Optional split: `domain/scene_profiles/{mod.rs, naming.rs, catalog.rs, effects.rs}`.
- Technique: Move Function; Extract Class (catalog returning outcome values).
- Target paths: `src/domain/scene_profiles.rs` (or `/scene_profiles/`), `src/server/commands/scene_profiles.rs`, `src/tui/model/scene_profile_editor.rs`, `src/config/model.rs`.
- Risk: divergence must be surfaced, not silently unified.
- depends_on: X1-10.
- Verification: `cargo test --lib domain::scene_profiles`; `cargo test --lib tui::model`; `cargo test --test server_integration --test tui_widget_rendering`.
- Skills: strategic-ddd, refactoring-guru, code-review-and-quality.
- Verifier: CONFIRMED (divergence re-derived from both function bodies; added `hides()` call site).

---

### X1-13 — `TuiModel` is a god class

- Severity: high. Category: god-type. Effort: L.
- Smell: Large Class / Divergent Change / Data Clumps.
- Locations: `src/tui/model.rs` (prod 1-1703, tests 1704-2948): `21-104` FocusPanel/View; `106-169` MeterReading/FrameCounters; `171-199` TextField; `201-376` scene-profile editor types; `378-467` `TuiModel` fields; `469-486` PanelCursors; `526-643` TuiLogEntry / CommandPaletteState; `645-1172` core methods; `1174-1703` `scene_profile_*` methods.
- Evidence: ~32 fields covering snapshot cache + derived caches, server status, logs + scroll, palette + last result, daemon flag, focus/cursors/view, meters, theme/icons/advanced UI, five `RollingSeries` histories + stream frame baseline, anim clock, scene flash, settings cursor + theme preview origin, pending key sequence + count, palette prefix, scene-profile editor. Scene-profile editor alone ~700 lines. 1519 lines at `d10cb6f`, 2948 now.
- Impact: every TUI feature edits this file; tests build the whole model for one sub-state; invariants enforced only by convention.
- Recommendation:
  Phase A (Extract Class, owned state; each commit compiles):
  1. Move all `scene_profile_*` logic into `impl SceneProfileEditor` methods taking `&[SceneState]` / `&[SceneProfileState]`; `TuiModel` keeps thin delegators with the same names (tests call `model.scene_profile_*` ~30 times).
  2. `MetricHistory { cpu, memory, bitrate, fps, frame_time: RollingSeries, stream_frame_baseline }` + `record_metric_sample`.
  3. `MeterBank` + `record_meter_level` / `meter` (+ `PEAK_*` consts).
  4. `ThemePicker { settings_cursor, origin: Option<Theme> }` + open/cancel/apply/preview.
  5. `KeySequence { pending: Pending, count: Option<u32> }` + `push_count` / `count` / `clear_pending`; move `MAX_COUNT` here from `tui/input.rs:10` (fixes model->input edge, X1-14).
  6. `LogPane { entries, scroll }` + `push_log` / `scroll_*` / `log_view_start`.
  Keep pub fields widgets/tests read heavily (`theme`, `advanced_ui`, `symbol`, `command_palette`, `logs`, `anim`) as fields or accessors; do not churn widget code in the same commit.
  Phase B (Extract Module): `git mv src/tui/model.rs src/tui/model/mod.rs`; move each type with its tests to `model/{focus, snapshot_view, resource_index, meters, metrics, palette, text_field, logs, theme_picker, key_sequence, scene_profile_editor}.rs`; `mod.rs` keeps `TuiModel`, `Default`, `with_appearance`, `symbol`, `rich_ui`, and re-exports so `obsctl_rs::tui::model::{FocusPanel, TuiModel, TuiLogEntry, ...}` stay valid.
  Stop when `model/mod.rs` < 400 prod lines.
- Technique: Extract Class, then Extract Module.
- Target paths: `src/tui/model/*.rs` as listed.
- Risk: renaming public fields breaks `tests/tui_widget_rendering.rs`.
- depends_on: X1-14.
- Verification: `cargo test --lib tui::`; `cargo test --test tui_widget_rendering --test tui_session`; clippy.
- Skills: refactoring-guru, code-review-and-quality.
- Verifier: CONFIRMED (fixed type-name typo `ScenePorfileEditor` -> `SceneProfileEditor`). Coordinate with lane L01-tui-state, which owns TUI-state detail.

---

### X1-03 — Config loader depends on `ipc::socket_path`; socket_path mixes path policy with socket-file lifecycle

- Severity: medium. Category: boundary-violation. Effort: M.
- Smell: Divergent Change + wrong-way dependency `config -> ipc`.
- Locations: `src/ipc/socket_path.rs` (prod 1-314, tests 315-853); `src/config/loader.rs:5` (+ use at ~59).
- Evidence: two concerns in one file. (a) resolution/validation policy: `SocketPathValidationError` (11), `default_socket_path` (34), `require_absolute` (48), `validate_socket_path` (63), `parse_server_socket_path` (104), `parse_optional_server_socket_path` (122), `resolve_server_socket_path` (128), `is_valid_runtime_dir` (307). (b) socket-file lifecycle: `ensure_private_socket_parent` (58), `ensure_socket_file` (100), `prepare` (~144), `cleanup` (176), `socket_parent_is_private` (201), `try_remove_stale_socket` (~214), `remove_socket_file_if_stale` (252), `validate_socket_file_for_cleanup` (301). `config/loader.rs` needs only (a).
- Impact: config depends on IPC transport; part of the X1-01 cycle.
- Recommendation:
  1. Create `src/platform/mod.rs` and `src/platform/socket_path.rs`; move group (a) and its unit tests (deps: `support` only).
  2. Keep `src/ipc/socket_path.rs` with group (b) plus `pub use crate::platform::socket_path::{default_socket_path, parse_server_socket_path, parse_optional_server_socket_path, resolve_server_socket_path, validate_socket_path, SocketPathValidationError};` so callers in `cli/args`, `unix_server`, `unix_client`, `daemon` keep compiling. If a lifecycle fn calls `require_absolute`/`is_valid_runtime_dir`, make them `pub(crate)` in platform.
  3. `config/loader.rs:5` -> `crate::platform::socket_path::resolve_server_socket_path`.
  4. Add `pub mod platform;` to `src/lib.rs`.
  5. Guard: `src/config` must not import `crate::ipc` (R8).
- Technique: Split Module / Move Function.
- Target paths: `src/platform/{mod,socket_path}.rs`, `src/ipc/socket_path.rs`, `src/config/loader.rs`, `src/lib.rs`.
- Risk: env-sensitive tests (XDG_RUNTIME_DIR save/restore with `support::validation` test env lock) must move with their functions and keep using the shared lock.
- depends_on: none.
- Verification: `cargo test --lib socket_path`; `cargo test --lib config::`; `cargo test --test cli_integration --test ipc_integration --test server_integration`; `cargo test --test dependency_boundaries`.
- Skills: refactoring-guru, rust-systems-contracts.
- Verifier: CONFIRMED.

---

### X1-04 — `config <-> localization` cycle through `config::paths`

- Severity: medium. Category: boundary-violation. Effort: S.
- Smell: Cyclic Dependency; leaf utility filed under a higher-level module.
- Locations: `src/config/paths.rs` (prod 1-33, tests 34-147); `src/localization.rs:41,189`; `src/config/schema.rs:80,84`; other users `src/server/daemon.rs:30,239`, `src/cli/router.rs:42`.
- Evidence: `config/paths.rs` depends only on `support` and the `directories` crate. Localization calls `crate::config::paths::locales_dir`; config schema reads `crate::localization::SUPPORTED_LOCALES` via inline paths (invisible to use-only guards).
- Impact: i18n backend (built by `rust_i18n::i18n!` in `lib.rs`) transitively depends on config schema.
- Recommendation:
  1. `git mv src/config/paths.rs src/platform/paths.rs` (create `platform/mod.rs` here if X1-03 has not landed).
  2. In `src/config/mod.rs` replace `pub mod paths;` with `pub mod paths { pub use crate::platform::paths::*; }`.
  3. Point `localization.rs:41,189`, `server/daemon.rs:30,239`, `cli/router.rs` at `crate::platform::paths`.
  4. Keep `config/schema.rs -> localization::SUPPORTED_LOCALES` (correct direction).
  5. Guard R5: `localization` may import only `support`, `platform`.
- Technique: Move Module with shim.
- Target paths: `src/platform/paths.rs`, `src/config/mod.rs`, `src/localization.rs`.
- Risk: very low.
- depends_on: none.
- Verification: `cargo test --lib localization`; `cargo test --lib config::`; `cargo test --test cli_integration --test config_compatibility`.
- Skills: refactoring-guru, architecture-patterns.
- Verifier: ADJUSTED — daemon call sites are lines 30 and 239 (reviewer cited 29/240).

---

### X1-05 — OBS adapter depends on the config schema (`ObsConnectionParams::from_config`)

- Severity: medium. Category: ddd-misplacement. Effort: S.
- Smell: Feature Envy / wrong-way dependency.
- Locations: `src/obs/connection.rs:3-7` (imports), `:29-44` (`from_config`), `:121-310` (~15 unit tests named `from_config_*`); `src/server/obs_supervisor.rs:~107`; `tests/server_integration.rs:468,1908,2373,2563`; `tests/obs_client_integration.rs:557-571`.
- Evidence: `from_config` calls `config::schema::validate_connection_config` and `support::validation::resolve_connection_password`. Only `obs -> config` edge.
- Impact: ACL knows the obsctl config schema; part of the cycle.
- Recommendation:
  1. Create `src/server/obs_link/connection_params.rs` (or `src/server/connection_params.rs` before `obs_link/` exists) with `pub fn connection_params(config: &ConnectionConfig) -> Result<ObsConnectionParams>` containing the exact body.
  2. Move the `from_config_*` unit tests with it (keep the `with_env_var` helper / env lock).
  3. `obs/connection.rs` keeps the struct (fields already pub), its redacting `Debug`, `connect()`.
  4. Update `obs_supervisor.rs` and the 5 integration-test call sites in the same commit (path-only edits).
  5. Guard R7: `src/obs` must not import `crate::config | crate::ipc | crate::server`.
- Technique: Move Function.
- Target paths: `src/server/obs_link/connection_params.rs`, `src/obs/connection.rs`.
- Risk: test edits path-only.
- depends_on: none.
- Verification: `cargo test --test obs_client_integration connection_params_from_config_resolves_password_env`; `cargo test --test server_integration`; `cargo test --test dependency_boundaries`.
- Skills: strategic-ddd, refactoring-guru.
- Verifier: ADJUSTED — added the ~15 unit tests in `obs/connection.rs` that must move with the function.

---

### X1-08 — `ipc/protocol.rs` is a Large Module with eight concerns

- Severity: medium. Category: god-file. Effort: M.
- Smell: Large Class / Divergent Change.
- Locations: `src/ipc/protocol.rs` (prod 1-905, tests 906-2079): limits ~10-16 (`MAX_SUBSCRIBE_TOPICS` at 16); `CommandPayload` ~18-90; `ServerCommand` + `COMMANDS` ~92-329; `ServerMessage` ~331-373; subscribe topics ~375-461; id/name validation ~463-482; `ObsEventPayload` 492-529; `LogLevel`/`LogEvent` ~531-565; result DTOs ~567-632; `ErrorPayload` + `ERROR_CODES` + `PublicErrorCode` ~634-865; `Topic` ~867-904.
- Evidence: every contract change (error code, command, topic, result) edits this file; `b011b90` added +239 lines.
- Impact: contract changes cannot be isolated in review; 1174-line test module.
- Recommendation:
  1. Convert to `src/ipc/protocol/mod.rs` that declares submodules and re-exports every current public item (`pub use envelope::*;` etc.) so `crate::ipc::protocol::X` and `obsctl_rs::ipc::protocol::X` stay valid.
  2. Files: `limits.rs` (MAX_IPC_LINE_BYTES, MAX_IPC_REQUEST_ID_BYTES, MAX_COMMAND_NAME_BYTES, MAX_SUBSCRIBE_TOPICS, + MAX_HIDDEN_SCENES_PER_PROFILE from X1-19); `envelope.rs` (ClientMessage, ServerMessage + `obs_event`/`log_event`, `serialize_payload`, `validate_bounded_token`, `validate_ipc_request_id`, `validate_command_name`); `commands.rs` (CommandPayload, RENAME_FROM, ServerCommand, CommandSpec, TARGET/NONE/RENAME, COMMANDS); `topics.rs` (TOPIC_*, Topic, SubscribeTopicsError, normalize_subscribe_topics); `events.rs` (InputMeterLevel, ObsEventPayload); `logs.rs` (LogLevel, LogEvent); `results.rs` (DumpConfigResult, SetSceneProfileResult, SaveSceneProfileResult, DeleteSceneProfileResult, SceneProfileEntry, SceneProfileListing); `errors.rs` (ErrorPayload, ErrorCodeSpec, ERROR_CODES, PublicErrorCode, public_error_code, exit_code_for_public_error_code, `OBSCTL_ERROR_VARIANT_COUNT` test); `state.rs` (X1-07).
  3. Split the test module along the same lines; keep the variant-count assertion next to the `ObsctlError -> PublicErrorCode` mapping.
  4. One commit per 2-3 submodules; no item renamed. Shared private helpers become `pub(super)`, never wider than `pub(crate)`.
- Technique: Extract Module (path-preserving re-exports).
- Target paths: `src/ipc/protocol/{mod,limits,envelope,commands,topics,events,logs,results,errors,state}.rs`.
- Risk: visibility widening only.
- depends_on: none.
- Verification: `cargo test --lib ipc::protocol`; `cargo test --test ipc_integration --test cli_integration --test server_integration`; README IPC tables unchanged.
- Skills: refactoring-guru, rust-systems-contracts, code-review-and-quality.
- Verifier: CONFIRMED.

---

### X1-12 — `state_store.rs` mixes store, reducer, config projection, refresh DTOs and snapshot builder

- Severity: medium. Category: god-file. Effort: M.
- Smell: Divergent Change / Large Module; test hook in production API.
- Locations: `src/server/state_store.rs` (prod 1-696, tests 697-1478): ConfigProjection ~27-78; StateStore ~82-338; `seed_for_tests` 180; PolledMetrics ~341-382; `apply_scene_config`/`apply_audio_config` ~396-413; reducer ~427-551 (`mutate_snapshot` 452); ObsVersions/Listing/RawInputState/OutputFlags/RefreshedObsState ~557-618; `build_snapshot` ~621-681; `alias_entries` ~684-696.
- Evidence: five reasons to change in one file. `seed_for_tests` is `pub` with callers only in its own test module (grep over `src` and `tests`).
- Impact: event-semantics and concurrency changes collide; pure reducer tested through the async store.
- Recommendation:
  1. `git mv` to `src/server/state/mod.rs`; shim `pub mod state_store { pub use crate::server::state::*; }` (tests use `server::state_store::StateStore`).
  2. `state/store.rs`: StateStore and its methods + `alias_entries`.
  3. `state/reducer.rs`: `apply_to_snapshot`, `set_if_changed`, `mutate_snapshot`, per-event fns (pure, sync tests).
  4. `state/projection.rs`: ConfigProjection, `apply_scene_config`, `apply_audio_config`.
  5. `state/refresh_model.rs`: ObsVersions, Listing, RawInputState, OutputFlags, RefreshedObsState, `build_snapshot`.
  6. `state/metrics.rs`: PolledMetrics.
  7. `seed_for_tests` -> `#[cfg(test)] pub(crate)`.
  8. Move each unit test with its item. Keep `commit()`/generation comments with their code.
- Technique: Extract Module.
- Target paths: `src/server/state/{mod,store,reducer,projection,refresh_model,metrics}.rs`.
- Risk: low.
- depends_on: none.
- Verification: `cargo test --lib server::state`; `cargo test --test server_integration`.
- Skills: refactoring-guru, architecture-patterns.
- Verifier: CONFIRMED.

---

### X1-14 — TUI has internal dependency cycles; state depends on view and controller modules

- Severity: medium. Category: boundary-violation. Effort: M.
- Smell: Cyclic Dependency / Inappropriate Intimacy.
- Locations: `src/tui/model.rs:5-19` (imports `tui::input::MAX_COUNT`, `tui::keymap::Pending`, `tui::widgets::logs::ResourceIndex`; re-exports `domain::parser::DEFAULT_PALETTE_PREFIX`), `:708` (`crate::tui::completion::compute(&input, self)`); `src/tui/widgets/logs.rs:219` (`pub(crate) struct ResourceIndex`); `src/tui/input.rs:3,10,13,114`; `src/tui/keymap.rs:9`; `src/tui/completion.rs:1`; `src/tui/actions.rs:17`; `src/tui/app.rs:436`.
- Evidence: file-level SCCs `{completion, input, keymap, model, widgets/chrome, widgets/logs}` and `{actions, app}`. `actions.rs:17` imports `app::spawn_session_forwarder` while `app` imports `actions`.
- Impact: state cannot be tested without view code; cycles complicate X1-13.
- Recommendation:
  1. Move `ResourceIndex` (logs.rs ~215-262 incl. `from_snapshot`/`entries`) to `src/tui/model/resource_index.rs` (or into `model.rs` before X1-13 phase B); `widgets/logs` imports it from model.
  2. Move `MAX_COUNT` into model (`KeySequence`, X1-13 step 5); `input` imports it from model.
  3. Create `src/tui/action.rs` (leaf) with `TuiAction` and `SceneProfileAction` (input.rs:13-~143); `pub use crate::tui::action::{TuiAction, SceneProfileAction};` in `input.rs` keeps `tui::input::TuiAction` (tests import it). `keymap` imports `action`.
  4. `completion::compute` takes `CompletionSource<'a> { scenes, audio, profiles, collections, scene_profiles }` slices built by the model (Introduce Parameter Object); completion stops importing `TuiModel`.
  5. Move `spawn_session_forwarder` (`app.rs:436-455`) into `tui/session.rs`.
  6. Add rules R14/R15 to `tests/architecture_boundaries.rs`.
- Technique: Move Function / Move Class / Introduce Parameter Object.
- Target paths: `src/tui/action.rs`, `src/tui/model/resource_index.rs`, `src/tui/session.rs`, `src/tui/completion.rs`, `tests/architecture_boundaries.rs`.
- Risk: low.
- depends_on: X1-22.
- Verification: `cargo test --lib tui::`; `cargo test --test tui_widget_rendering --test tui_session`; new guard test.
- Skills: refactoring-guru, architecture-patterns.
- Verifier: ADJUSTED — depends_on was "X1-24" (misnumbered); the guard infrastructure is X1-22.

---

### X1-15 — Palette grammar and UI command vocabulary are filed under `domain`

- Severity: medium. Category: ddd-misplacement. Effort: M.
- Smell: Misplaced Module (presentation language in domain).
- Locations: `src/domain/command.rs:1-53`; `src/domain/parser.rs:8-43` (prefix constants/fns), rest = palette grammar; `src/config/schema.rs:62-75`; `src/config/model.rs:~270`; `src/tui/{app,daemon,completion,model}.rs`.
- Evidence: `Command` includes `Help`, `Quit`, `Themes`, `Connect` (TUI-only intents). Users of `domain::parser` (grep): `config/schema.rs`, `config/model.rs`, `tui/app.rs`, `tui/daemon.rs`, `tui/completion.rs`, `tui/model.rs`. CLI and server never use it; no integration test imports it.
- Impact: domain advertises a presentation vocabulary as core language; config depends on a parser to know a UI default.
- Recommendation:
  1. Create `src/config/ui.rs`; move `PALETTE_PREFIXES`, `DEFAULT_PALETTE_PREFIX`, `is_supported_palette_prefix`, `palette_prefix_or_default` with tests; config imports from `config::ui`.
  2. `git mv src/domain/parser.rs src/tui/palette/grammar.rs`, `src/domain/command.rs src/tui/palette/command.rs`, `src/tui/completion.rs src/tui/palette/completion.rs`.
  3. `grammar.rs` re-exports the prefix items from `config::ui` during migration; `tui/model.rs:19` re-export repointed.
  4. No `domain::parser`/`domain::command` shim needed (no external user).
  5. Guard R4: `domain` must not import `crate::tui` or `crate::config`.
- Technique: Move Module; Move Function.
- Target paths: `src/config/ui.rs`, `src/tui/palette/{mod,grammar,command,completion}.rs`.
- Risk: MEMORY.md palette round-trip tests move with the grammar; Crystal-shared default `/` unchanged.
- depends_on: none.
- Verification: `cargo test --lib tui::palette`; `cargo test --lib config::`; `cargo test --test tui_widget_rendering --test config_compatibility`.
- Skills: strategic-ddd, refactoring-guru.
- Verifier: CONFIRMED.

---

### X1-16 — `cli/router.rs` mixes composition root, startup, init wizard, validate-config, service routing and proxy payload table

- Severity: medium. Category: god-file. Effort: M.
- Smell: Divergent Change / Large Module.
- Locations: `src/cli/router.rs` (prod 1-654, tests 655-1155): Startup ~41-109; `run`/`init_logging`/`effective_log_level` ~111-170; init + validate ~172-233; `run_server` 236 + `first_time_setup`/`prompt_port`/`prompt_line` ~262-337; `run_tui`/`tokio_runtime` ~339-396; service ~398-504; `ProxyRequest`/`proxy_payload` (525)/`run_proxy` ~506-654.
- Evidence: imports reach `config::{loader,model,paths,schema,writer}`, `server::{daemon,options}`, `service::{installer,systemd_user_service}`, `support::validation::resolve_connection_password`. `proxy_payload` is a ~23-arm table parallel to `tui/daemon.rs:94` `command_to_payload` (different vocabulary).
- Impact: subcommand, setup prompt, service install changes all edit one file.
- Recommendation:
  1. `cli/startup.rs`: `resolve_config_path`, `Startup` (+ `resolve`, `config_locale`, `runtime`), `init_logging`, `effective_log_level`, `tokio_runtime`.
  2. `cli/init_wizard.rs`: `run_init`, `first_time_setup`, `prompt_port`, `prompt_line`.
  3. `cli/validate.rs`: `run_validate_config`.
  4. `cli/service_cmd.rs`: `UnitVerb`, `service_action`, `run_service`, `resolve_service_exec_path`, `fail`, `GENERIC_LOCAL_FAILURE_EXIT_CODE`.
  5. `cli/proxy.rs`: `ProxyRequest`, `proxy_payload`, `run_proxy`.
  6. `router.rs` keeps `pub fn run(cli: Cli) -> i32` + `run_server`/`run_tui`.
  7. Move each test with its function.
  8. Guard R13.
- Technique: Extract Module per CLI mode.
- Target paths: `src/cli/{startup,init_wizard,validate,service_cmd,proxy,router}.rs`.
- Risk: low; private fns become `pub(super)`.
- depends_on: none.
- Verification: `cargo test --lib cli::`; `cargo test --test cli_integration`.
- Skills: refactoring-guru, code-review-and-quality.
- Verifier: CONFIRMED.

---

### X1-17 — Daemon shared state passed as a data clump of `Arc<Mutex<..>>`/`AtomicBool`

- Severity: medium. Category: code-smell. Effort: M.
- Smell: Data Clumps / Long Parameter List / Primitive Obsession (`Arc<Mutex<Option<ObsClient>>>`).
- Locations: `src/server/command_executor.rs:58-97, 867-873`; `src/server/obs_supervisor.rs:22-56, 84, 119`; `src/server/snapshot_refresh.rs:~32-53`; `src/server/daemon.rs:~60-109`.
- Evidence: the same group {config mutex, obs client mutex, reconnecting flag, StateStore, BroadcastHub} is declared in `CommandExecutorConfig`, `ObsSupervisorConfig` (40-48, `pub reconnecting: Arc<AtomicBool>` at 44), `SnapshotRefresher`, and wired by hand in `daemon.rs`. Raw primitive use: `require_obs` (867-873), `self.reconnecting.store(false/true, Ordering::Relaxed)` (obs_supervisor 84, 119).
- Impact: invariants (reconnecting flag vs installed client ordering, fixed in `96a1236`) spread over call sites; adding a shared resource touches 4 constructors (Shotgun Surgery).
- Recommendation:
  1. Create `src/server/context.rs`: `ObsLink` (wraps the client mutex + reconnecting flag) with `require() -> Result<ObsClient>` (exact `ObsUnavailable` mapping), `install(client)`, `clear()`, `set_reconnecting(bool)`, `is_reconnecting()`; `SharedConfig` (wraps `Arc<Mutex<Config>>`; later absorbs path + file lock from X1-10 step 6).
  2. Replace fields in `CommandExecutor`, `ObsSupervisor`, `SnapshotRefresher`. `tests/server_integration.rs` builds `CommandExecutorConfig`/`ObsSupervisorConfig` directly: either keep old field types and convert inside `new()`, or update the test helper in the same commit.
  3. Preserve `Ordering::Relaxed` and the existing store/install order exactly.
- Technique: Introduce Parameter Object + Encapsulate Field.
- Target paths: `src/server/context.rs`, `src/server/daemon.rs`.
- Risk: test-constructed configs.
- depends_on: none.
- Verification: `cargo test --test server_integration` (reconnect, shutdown, server-status); `cargo test --lib server::`.
- Skills: refactoring-guru, rust-systems-contracts.
- Verifier: CONFIRMED.

---

### X1-18 — Config file has two uncoordinated writers across processes

- Severity: medium. Category: concurrency / boundary. Effort: M.
- Smell: Inappropriate Intimacy (presentation writes infrastructure state); lost-update race.
- Locations: `src/tui/actions.rs:14` (imports `config::{loader, writer}`), `:677-690` (`persist_theme_choice`); `src/server/command_executor.rs:83-96` (lock field + ordering comment), `:369-537` (dump, `edit_config_file` 469), `:903-934` (`config_write_base`); `src/config/writer.rs` (`write_atomic`).
- Evidence: TUI does `loader::load_or_default(path)` (681) then `writer::write_atomic(&config, path)` (686). Daemon takes an **in-process** `Mutex<()>`, reads the file, writes. The TUI is a separate process, so read-A / read-B / write-A / write-B can drop one edit (theme choice or scene-profile save/dump).
- Impact: possible silent loss of a scene-profile edit or theme choice; presentation depends on config writer.
- Recommendation:
  1. Short term (no contract change): add `src/config/store.rs` with `pub fn edit_config_file(path: &Path, f: impl FnOnce(&mut Config)) -> Result<Config>` that takes an advisory `flock` (`libc` is already a dependency, `Cargo.toml:31`) on `<path>.lock` around read-modify-write. Create the lock file with private permissions via `support::fs` helpers. Use it from the TUI and from the daemon's `ConfigFile` (X1-10 step 6), inside the existing in-process mutex (in-process lock first, then flock).
  2. Move `persist_theme_choice` and its two tests (actions.rs:1310-1326) into `src/tui/settings_store.rs`; `actions` no longer imports `config::{loader, writer}`. Keep `t!` keys unchanged.
  3. Long term (public contract change, one unit per CLAUDE.md): an IPC command for UI settings so the daemon owns all config writes. Separate change, maintainer decision.
- Technique: Extract Class (repository with cross-process lock); Move Function.
- Target paths: `src/config/store.rs`, `src/tui/settings_store.rs`, `src/tui/actions.rs`.
- Risk: flock semantics on network filesystems; lock file permissions.
- depends_on: none (step 1's daemon side lands with X1-10 step 6).
- Verification: new unit test — two threads calling `edit_config_file` with different edits both survive; `cargo test --lib tui::`; `cargo test --test server_integration`.
- Skills: architecture, rust-systems-contracts, code-review-and-quality.
- Verifier: CONFIRMED (race is real by construction; not reproduced at runtime — read-only lane).

---

### X1-21 — Code is organised by technical layer only; bounded contexts are not visible

- Severity: medium. Category: ddd-misplacement. Effort: L (umbrella).
- Smell: Shotgun Surgery (per feature) / missing context map.
- Locations: `src/tui/model.rs:201-376, 1174-1703`; `src/tui/actions.rs:476-640`; `src/server/command_executor.rs:541-759`; `src/ipc/protocol.rs:567-632`; `src/config/schema.rs:254-314`.
- Evidence: case-insensitive grep for `scene_profile|SceneProfile` hits ~25 files (tui/model 353, tui/actions 186, tui/input 77, server/command_executor 66, ipc/protocol 57, tui/daemon 56, ...). No context has its own module.
- Impact: one feature change edits 6-10 files across 5 top-level modules.
- Recommendation (no big-bang vertical slicing):
  1. Record the context map (section 4.1) in an ADR (`docs/adr/`) or README architecture section.
  2. Server: per-context application services (X1-10).
  3. TUI: `tui/model/scene_profile_editor.rs` (X1-13); split `actions.rs` into `tui/actions/{mod.rs, scene_profile.rs, theme.rs}` (move `scene_profile_action` + helpers ~476-640 into `actions/scene_profile.rs`).
  4. Domain per context: `names`, `aliases`, `volume`, `scene_profiles` (X1-11).
  5. `ipc/protocol/results.rs` groups scene-profile DTOs (X1-08).
  Result: a scene-profile change touches one file per layer.
- Technique: Move Module (context grouping inside technical layers).
- Target paths: `src/server/commands/`, `src/tui/model/`, `src/tui/actions/`, `src/domain/scene_profiles/`.
- Risk: scope creep; follow per-finding steps.
- depends_on: X1-08, X1-10, X1-11, X1-13.
- Verification: re-run the footprint grep; all suites green after each step.
- Skills: strategic-ddd, architecture, architecture-patterns.
- Verifier: CONFIRMED (counts not re-derived file by file; footprint direction verified). Coordinate actions split with lane L02-tui-control.

---

### X1-22 — Architecture guards cover 3 rules, duplicate ~200 lines of scanner, miss inline paths and cycles

- Severity: medium. Category: build-tooling. Effort: M.
- Smell: Duplicate Code (test support); insufficient fitness functions.
- Locations: `tests/architecture_boundaries.rs:1-285`; `tests/dependency_boundaries.rs:1-361`.
- Evidence: both files define `rust_files`, `collect_rust_files`, `production_source`, `strip_comments`, `skip_line_comment`, `skip_block_comment`, `strip_cfg_test_modules`, `matching_brace_end`, `skip_string_literal`, `skip_char_literal`, `extract_imports`, `normalize_import`, `imports_crate_nested_module`, `imports_package_nested_module`, `imports_bare_nested_module`, `relative_path` (architecture_boundaries.rs:53-280 vs dependency_boundaries.rs:97-339). Rules enforced: cli/tui !-> obs::client; ipc !-> obs impl; domain !-> ipc::protocol | obs::client. Not enforced: ipc -> server, config -> ipc, obs -> config, tui -> service, runtime -> config, model -> widgets. Inline paths escape (e.g. `config/schema.rs:66,80`).
- Impact: boundary regressions caught only by review; target architecture cannot be ratcheted.
- Recommendation:
  1. Create `tests/support/source_graph.rs`, pulled in per file via the existing inline `mod support { ... }` pattern (see `tests/server_integration.rs`), containing the scanner plus grouped-`use` expansion, inline `crate::a::b` extraction outside `use`, and a `module_of(path)` resolver.
  2. Express rules as a table `const RULES: &[(&str, &[&str])]` (from prefix, allowed prefixes) per section 4.5.
  3. Add `top_level_graph_is_acyclic` (Tarjan) and `tui_model_does_not_depend_on_view_or_control`.
  4. Ratchet: `KNOWN_VIOLATIONS` array that must only shrink (test fails if a listed violation disappears without removing the entry, and if a new one appears).
  5. Keep existing matcher self-tests; add inline-path cases.
- Technique: Extract Module (test support); Replace ad-hoc matchers with a declarative rule table.
- Target paths: `tests/support/source_graph.rs`, `tests/architecture_boundaries.rs`, `tests/dependency_boundaries.rs`.
- Risk: false positives on `crate::` inside string literals — reuse the existing literal skipping.
- depends_on: none.
- Verification: `cargo test --test architecture_boundaries --test dependency_boundaries`; temporarily add a forbidden import locally to see it fail.
- Skills: architecture-patterns, code-review-and-quality.
- Verifier: CONFIRMED.

---

### X1-06 — `runtime::reconnect_policy` depends on config and has a single server consumer

- Severity: low. Category: ddd-misplacement. Effort: S.
- Smell: Misplaced Module; grab-bag "runtime" bucket.
- Locations: `src/runtime/reconnect_policy.rs:1-85` (`use crate::config::model::ReconnectConfig;` at 5); `src/runtime/mod.rs:2`; `src/server/obs_supervisor.rs:16`.
- Evidence: only user is `obs_supervisor.rs:16` (grep over `src` and `tests`). Other `runtime` modules depend only on `support`.
- Impact: closes the `runtime -> config` part of the cycle.
- Recommendation:
  1. `git mv src/runtime/reconnect_policy.rs src/server/obs_link/reconnect_policy.rs` (or `src/server/reconnect_policy.rs` if `obs_link/` does not exist yet).
  2. Remove from `runtime/mod.rs`; no shim needed (no external user).
  3. Update `obs_supervisor.rs:16`.
  4. Guard R9.
- Technique: Move Module.
- Target paths: `src/server/obs_link/reconnect_policy.rs`, `src/runtime/mod.rs`.
- Risk: very low.
- depends_on: none.
- Verification: `cargo test --lib reconnect_policy`; `cargo test --test server_integration`.
- Skills: refactoring-guru.
- Verifier: CONFIRMED.

---

### X1-19 — Wire limit `MAX_HIDDEN_SCENES_PER_PROFILE` duplicated in server and TUI

- Severity: low. Category: duplication. Effort: S.
- Smell: Duplicate Code (contract constant).
- Locations: `src/server/command_args.rs:66` (`pub(super) const ... = 128`), used 81-83 and tests 167-251; `src/tui/daemon.rs:268` (`const ... = 128`), used 291-294.
- Evidence: TUI doc says it mirrors the daemon cap. Part of the `save_scene_profile` payload contract like `MAX_SUBSCRIBE_TOPICS` (`protocol.rs:16`).
- Impact: changing one side silently breaks round-trips.
- Recommendation:
  1. Add `pub const MAX_HIDDEN_SCENES_PER_PROFILE: usize = 128;` to `ipc::protocol` (`limits.rs` after X1-08).
  2. Replace both local consts with imports (keep the `command_args` test that uses it).
  3. If README "IPC Protocol" documents limits, add it there in the same change.
- Technique: Move Constant.
- Target paths: `src/ipc/protocol/limits.rs` (or `src/ipc/protocol.rs`).
- Risk: none.
- depends_on: none.
- Verification: `cargo test --lib server::command_args`; `cargo test --lib tui::daemon`.
- Skills: refactoring-guru.
- Verifier: ADJUSTED — exact lines are 66 and 268.

---

### X1-20 — Name-validation rule re-spelled instead of `domain::names::checked_name`; multiplier rule duplicated

- Severity: low. Category: duplication. Effort: S.
- Smell: Duplicate Code / rule bypass.
- Locations: `src/domain/names.rs:78-80` (`checked_name`); re-spelled at `src/obs/requests.rs:36`, `src/obs/validation.rs:72`, `src/obs/event_decoder.rs:68`, `src/server/snapshot_refresh.rs:229`, `src/server/command_args.rs:42,93`; multiplier at `src/server/snapshot_refresh.rs:395` vs `src/domain/volume.rs:59` (`is_valid_multiplier`).
- Evidence: `names.rs` doc: "the single definition of what an acceptable target name is". Each site calls `trim_and_validate_token_with_max_len(x, MAX_TARGET_TOKEN_LENGTH)` — identical. `snapshot_refresh.rs:395` is `volume_mul.is_finite() && *volume_mul >= 0.0`, identical to `volume.rs:59`. Leave `event_decoder.rs:39` (event type) and `runtime/logger.rs` (log level) alone.
- Impact: a rule change drifts across six sites.
- Recommendation: replace the six name sites with `crate::domain::names::checked_name(x)` (same `Result<String, ValidationError>`, error mapping unchanged); drop now-unused imports; replace line 395 with `is_valid_multiplier(*volume_mul)`. If X1-09 lands first, apply inside `obs/queries.rs`.
- Technique: Substitute Algorithm / inline to canonical helper.
- Target paths: `src/obs/requests.rs`, `src/obs/validation.rs`, `src/obs/event_decoder.rs`, `src/server/command_args.rs`, `src/server/snapshot_refresh.rs`.
- Risk: none.
- depends_on: none.
- Verification: `cargo test --lib obs::`; `cargo test --lib server::`; `cargo test --lib domain::names`; `cargo test --test obs_client_integration --test server_integration`.
- Skills: refactoring-guru.
- Verifier: ADJUSTED — multiplier duplicate is at `snapshot_refresh.rs:395` (reviewer cited 330-338).

---

### X1-23 — `ObsctlError` (crate-wide shared kernel) is filed under `domain`

- Severity: low. Category: ddd-misplacement. Effort: S.
- Smell: Divergent Change in a shared kernel; misleading placement.
- Locations: `src/domain/errors.rs:3-109`; `src/domain/result.rs:1`; deliberate reuse sites `src/server/command_executor.rs:202-207, 223-227, 955-963` (`ObsRequestFailed` for local serialization), `:1014-1023` (`ConfigInvalid` for profile not found / name taken), `:~844-853` (`ObsUnavailable` for dead channel).
- Evidence: variants span domain, config, IPC transport, OBS transport, infra (`ServiceInstallFailed`, `Io`). Used by every top-level module. Reuse is documented inline (e.g. doc at 955-958) to avoid public-contract changes.
- Impact: `domain` appears to own transport concerns.
- Recommendation:
  1. `git mv src/domain/errors.rs src/error.rs`; fold `pub type Result<T>` in; `pub mod error;` in `lib.rs`.
  2. `src/domain/errors.rs` -> `pub use crate::error::ObsctlError;`; `src/domain/result.rs` -> `pub use crate::error::Result;` (tests import both).
  3. Move the `OBSCTL_ERROR_VARIANT_COUNT` test with the enum.
  4. ADR listing the three reuse decisions.
  5. Do not split or rename variants (public contract).
- Technique: Move Module with shims.
- Target paths: `src/error.rs`, `src/domain/errors.rs`, `src/domain/result.rs`.
- Risk: none with shims.
- depends_on: none.
- Verification: `cargo test --all-targets --all-features`.
- Skills: strategic-ddd, rust-systems-contracts.
- Verifier: CONFIRMED.

---

### X1-24 — obs internal cycle `client <-> event_decoder`; `client.rs` mixes event enum, handshake and request task

- Severity: low. Category: code-smell. Effort: S.
- Smell: Cyclic Dependency (intra-module) / Divergent Change.
- Locations: `src/obs/client.rs` (`ObsEvent` ~30-79; handshake / `read_hello` / `build_identify` / `await_identified` ~133-251; request task ~253-412; import at 11; inline `crate::obs::requests::get_version()` at 177, `crate::obs::auth::compute_authentication` at 215); `src/obs/event_decoder.rs:11` (`use crate::obs::client::ObsEvent;`).
- Evidence: file-level SCC `{obs/client, obs/event_decoder}`.
- Impact: blurs decode -> event -> client layering; `ObsEvent` is the adapter's outbound language (server imports it in 4 files).
- Recommendation:
  1. `src/obs/events.rs` with `ObsEvent`; `pub use crate::obs::events::ObsEvent;` in `client.rs` (tests import `obs::client::ObsEvent`).
  2. `event_decoder` imports `obs::events`.
  3. `src/obs/handshake.rs` with `handshake`, `read_hello`, `build_identify`, `await_identified`, `EVENT_SUBSCRIPTIONS`/`ES_*`; `client.rs` re-exports `handshake` and `ObsSession`.
  4. Later: migrate server imports to `obs::events`.
- Technique: Move Class; Extract Module.
- Target paths: `src/obs/events.rs`, `src/obs/handshake.rs`, `src/obs/client.rs`.
- Risk: none.
- depends_on: none.
- Verification: `cargo test --lib obs::`; `cargo test --test obs_client_integration --test server_integration`.
- Skills: refactoring-guru.
- Verifier: ADJUSTED — import is at `event_decoder.rs:11` (not 10); inline calls at 177/215 (not 174/222). Coordinate with lane L06-obs-domain.

---

### X1-25 — Library exposes every internal module as `pub`; tests bind to deep paths

- Severity: low. Category: api-contract. Effort: S.
- Smell: Indecent Exposure (Hyrum's law on internal paths).
- Locations: `src/lib.rs:1-11`; `src/server/mod.rs:1-12`; integration tests (e.g. `tests/server_integration.rs` imports `server::{client_registry, command_executor, command_lanes, obs_supervisor, state_store}`, `obs::connection`; `tests/tui_widget_rendering.rs` imports `tui::{model, theme, layout, mouse, input, spinner}`).
- Evidence: all 11 top-level modules and all `server` submodules are `pub mod`. `server::{snapshot_refresh, stats_poller, log_relay, obs_event_adapter, command_args}` have no integration-test user (grep over `tests/`).
- Impact: every restructuring breaks test compilation unless shims are kept.
- Recommendation:
  1. Policy: shims at old paths in the move commit; test migration in follow-up; delete shims after.
  2. After the moves, mark modules with no external user `pub(crate)` (verify each with grep over `tests/`): `server::{snapshot_refresh, stats_poller, log_relay, obs_event_adapter, command_args}`, `obs::validation`, `tui::{completion, anim, series, render, daemon, actions}`.
  3. Resolve any `dead_code` warnings surfaced under `-D warnings` per item.
- Technique: Hide Delegate / reduce visibility.
- Target paths: `src/lib.rs`, `src/server/mod.rs`, `src/obs/mod.rs`, `src/tui/mod.rs`.
- Risk: `dead_code` warnings.
- depends_on: none (do last).
- Verification: `cargo test --all-targets --all-features`; clippy `-D warnings`.
- Skills: rust-systems-contracts, code-review-and-quality.
- Verifier: CONFIRMED.

---

### X1-26 — Dead field `ServerOptions.headless`; TUI widget imports the systemd adapter for a hint string

- Severity: low. Category: dead-code. Effort: S.
- Smell: Dead Code; Inappropriate Intimacy (`tui -> service`).
- Locations: `src/server/options.rs:3-7`; `src/cli/router.rs:236-256`; `src/server/daemon.rs:25`; `src/tui/widgets/connection.rs:11,43`; `src/cli/client_commands.rs:17`; `src/service/systemd_user_service.rs:14`.
- Evidence: the CLI flag `headless` is used by the router (`router.rs:241`, gates `first_time_setup`), then copied into `ServerOptions { headless, config_path }` (253-256). `daemon::run` never reads `options.headless` (grep `headless` in `src/server`: only the field). `tui/widgets/connection.rs:11` imports `service::systemd_user_service::SYSTEMCTL_ENABLE_HINT` — the TUI's only edge into `service`.
- Impact: misleading API; a view widget depends on the systemd adapter.
- Recommendation:
  1. Remove `headless` from `ServerOptions`; router builds `ServerOptions { config_path }`. Keep the CLI flag and its router use (the systemd unit runs `server --headless`). No test constructs `ServerOptions`.
  2. `src/service/hints.rs` with `SYSTEMCTL_ENABLE_HINT`; `systemd_user_service.rs` re-exports it; `tui/widgets/connection.rs` and `cli/client_commands.rs` import `service::hints`.
  3. Guard R12: TUI may import only `service::hints`.
- Technique: Remove Field; Move Constant.
- Target paths: `src/server/options.rs`, `src/service/hints.rs`, `src/tui/widgets/connection.rs`.
- Risk: none.
- depends_on: none.
- Verification: `cargo test --lib cli::`; `cargo test --lib server::`; `cargo test --test tui_widget_rendering --test cli_integration`.
- Skills: refactoring-guru, code-review-and-quality.
- Verifier: ADJUSTED — clarified that only the `ServerOptions` field is dead; the CLI flag is live (router.rs:241) and must stay.

---

### X1-27 — Four exhaustive matches over `ObsEvent` in two files; twin `ObsEvent`/`ObsEventPayload` enums

- Severity: low. Category: code-smell. Effort: S.
- Smell: Switch Statements (repeated on one type) — intentional ACL duplication.
- Locations: `src/server/obs_event_adapter.rs:5` (`normalize_obs_event`), `:80` (`needs_full_refresh`), `:112` (`describe_obs_event`), `:162` (`log_obs_event`); `src/server/state_store.rs:452` (`mutate_snapshot`); `src/obs/client.rs:~30-79` (`ObsEvent`); `src/ipc/protocol.rs:492` (`ObsEventPayload`).
- Evidence: field-for-field twin enums; `96a1236` made `needs_full_refresh` exhaustive on purpose.
- Impact: a new OBS event touches 5 places in 3 files; acceptable since compiler-checked.
- Recommendation: keep the enums separate (ACL). Co-locate server-side matches: move `obs_event_adapter.rs` to `src/server/obs_link/event_adapter.rs` (shim `server::obs_event_adapter` if needed) and the reducer to `src/server/state/reducer.rs` (X1-12); add a module doc listing the 5 edit sites for a new event. No trait polymorphism.
- Technique: Move Function (co-location), not Replace Conditional with Polymorphism.
- Target paths: `src/server/obs_link/event_adapter.rs`.
- Risk: none.
- depends_on: X1-12.
- Verification: `cargo test --lib server::`; `cargo test --test server_integration`.
- Skills: refactoring-guru, architecture-patterns.
- Verifier: CONFIRMED.

---

### X1-28 — Connection password resolution (config-specific) lives in generic `support::validation`

- Severity: low. Category: ddd-misplacement. Effort: S.
- Smell: Feature Envy / Misplaced Function.
- Locations: `src/support/validation.rs:84` (`PasswordConfigError`), `:114` (`config_field_message`), `:253` (`resolve_connection_password`); `src/config/schema.rs:7`; `src/obs/connection.rs:7`; `src/cli/router.rs:21`.
- Evidence: `config_field_message` returns strings naming `connection.password` / `connection.password_env`; `resolve_connection_password` reads the env var named by `connection.password_env`.
- Impact: `support` knows config vocabulary.
- Recommendation:
  1. `src/config/secrets.rs`: move `PasswordConfigError` (+ `config_field_message`) and `resolve_connection_password` with tests; keep `pub use crate::config::secrets::{PasswordConfigError, resolve_connection_password};` in `support::validation` for one commit if needed. Note: a lasting re-export from `support` to `config` would break R1 — remove it in the same PR.
  2. Update `config/schema.rs:7`, `cli/router.rs:21`, and `server/obs_link/connection_params.rs` (after X1-05).
  3. Guard R1.
- Technique: Move Function / Move Class.
- Target paths: `src/config/secrets.rs`, `src/support/validation.rs`.
- Risk: env-var tests use `support::validation::test_env_lock`; keep using it (`pub(crate)`).
- depends_on: X1-05.
- Verification: `cargo test --lib support::validation`; `cargo test --lib config::`; `cargo test --test obs_client_integration connection_params_from_config_resolves_password_env`.
- Skills: refactoring-guru, strategic-ddd.
- Verifier: CONFIRMED (added note that the temporary re-export must not survive, or it violates R1).

## 6. Strengths to preserve

- "Only the daemon talks to OBS" holds in production code: no `cli`/`tui` file imports `obs::client`/`connection`/`requests`.
- Contract tables as data: `COMMANDS` and `ERROR_CODES` tie wire name, arg shape and exit code per row; `PublicErrorCode::ALL` built at compile time; variant-count assertions. Keep this pattern when splitting `protocol.rs`.
- Exhaustive matches without catch-alls at extension points (`CommandExecutor::handle`, `needs_full_refresh`, TUI `actions::dispatch`).
- `StateStore::commit()` single write path (generation bump under write guard, then broadcast) and `PolledMetrics` carry-over. Preserve verbatim when splitting.
- `obs/event_decoder.rs` is a genuine ACL for events; replicate for responses (X1-09).
- Pure, documented domain helpers: `SceneVisibility`, `aliases::resolve` ordering, `names::checked_name`, volume curve.
- Redaction at the boundary (`LogEvent::new`, `ErrorPayload::from_code`) and hardened path handling in `support::fs` / `socket_path`.
- Explicit composition in `daemon.rs` with named startup steps and bounded shutdown; per-connection command lanes decouple `ipc` from the executor via a trait object.
- Source-scanning architecture tests already strip comments and `#[cfg(test)]`; a good base for the rule table.

## 7. Refuted findings appendix

None. All 28 reviewer findings were re-checked against HEAD `89a1e92`; 10 needed line, depends_on or wording fixes (X1-01, X1-04, X1-05, X1-09, X1-10, X1-14, X1-19, X1-20, X1-24, X1-26 — see each Verifier line), none was unsupported.
