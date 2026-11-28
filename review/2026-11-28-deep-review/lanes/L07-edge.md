# Lane L07-edge — CLI, config, runtime, service, support

- **Lane:** L07-edge
- **Scope:** `src/cli/*.rs`, `src/config/*.rs`, `src/runtime/*.rs`, `src/service/*.rs`, `src/support/*.rs`
- **Date:** 2026-11-28
- **Verifier:** adversarial re-read of every cited line range against `main` @ 89a1e92. No cargo runs (lane rule). Line numbers below are verified against the current tree.

## 1. Skills applied

| Skill | Applied to |
|---|---|
| clean-code-guard | SOLID/DRY/YAGNI, swallowed errors, fake success: L07-04, -06, -08, -09, -14, -15, -17, -20, -21, -25, -28 |
| code-complete | routine size, parameter discipline, hidden I/O: L07-06, L07-12 |
| code-perfection | smell catalog (Large Class, Temporary Field, Primitive Obsession, Data Clumps, Middle Man): L07-01, -07, -18, -19 |
| refactoring-guru | smell -> smallest technique, step order, stop condition: every recommendation, migration order |
| code-review-and-quality | five axes; "relocates vs reduces complexity" test for the prior-refactor assessment |
| code-review | evidence-backed behavior defects: L07-09, -10, -13, -29 |
| rust-systems-contracts | edition-2024 `unsafe` env mutation, `cfg(unix)` contract, serde flatten risk: L07-05, -08, -18 |
| rust-linux-apps | systemd user unit, journald, Linux-only release target: L07-08, -10, -11, -23 |
| security-and-hardening | trust boundaries (env, config file, systemctl exec, unit escaping, password entry, log sinks): L07-08, -11, -12, -24, -29 |
| building-clis | exit codes, `--json` stdout contract, TTY-aware color, global flag scope: L07-10, -13, -23, -27 |
| architecture | dependency direction and bounded contexts for the split proposal |

Did not apply:
- security-best-practices: per-framework references are Python/JS/Go only; transferable boundary rules covered by security-and-hardening.
- frontend-ui-engineering / frontend-design / frontend-dev-guidelines: no UI in scope (TUI is another lane); only the duplicated daemon hint text (L07-15) touches a widget.
- performance-engineering: no load/SLO path in scope; the only perf note is per-line redaction cost in L07-24.
- architecture-review: needs the Ontoly CLI/MCP, not present; dependency edges were found with grep and verified by reading the import lines.
- workflow-authoring / planning-and-task-breakdown: orchestration skills; the migration order in section 4 follows planning-and-task-breakdown's dependency-ordered small-slice rule.

## 2. Summary

Severity counts after verification: **high 2, medium 12, low 16; refuted 0** (30 findings, 10 adjusted).

1. **`src/cli/router.rs` is a god file** (1155 lines; 654 production, 500 test). It holds 8 responsibilities: config precedence, logging, init, validate, server + setup wizard, TUI, tokio runtime, systemd verbs, and the CLI -> IPC mapping (L07-01, high).
2. **`config` depends outward on `ipc`** (`config/loader.rs:5`). There is also a `schema` <-> `loader` module cycle, so `validate()` touches the filesystem and env (L07-03, high).
3. **Config knowledge leaked into `support`.** `PasswordConfigError` messages name config fields. The password-to-`ConfigInvalid` mapping is written twice (L07-04).
4. **Real behavior bugs:**
   - A failed Ctrl-C handler install shuts the daemon down at startup (L07-09).
   - `service status` errors for an inactive unit and drops systemctl's output (L07-10).
   - Lost config updates when the TUI and the daemon both write the config (L07-29).
   - `--json` is ignored when the config fails to load (L07-13).
5. **More god-file / boundary smells:** `support/fs.rs` mixes 6 concerns and duplicates the no-follow open with `runtime/logger.rs` (L07-07). `config/dump.rs` mixes merge policy with backup I/O; the backup function returns a path it never wrote (L07-17). There is a `config` <-> `localization` cycle (L07-16).
6. **Test smells:** tests sit in the wrong module (router has installer tests; schema has loader and model tests) (L07-02). Test-only env helpers sit inside production `validation.rs` (L07-05).
7. **Prior rounds did not add one new module boundary in this scope**, and no dependency guard covers `src/config`, `src/support` or `src/runtime`.

## 3. Prior refactor assessment

Commits checked with `git show --stat`: 26c7d26, c516762, b011b90, 2e30b98. `git log -- src/cli/router.rs` shows router.rs was touched by 26c7d26 (+770/-…), c516762 and b011b90, and was never split.

How router.rs grew:
- 818 lines before 26c7d26.
- 1126 after 26c7d26.
- 1224 after c516762.
- 1155 after b011b90 ("split oversized modules").

Elsewhere:
- `config/schema.rs` grew 851 -> 1051 (scene-profile rules and tests).
- `support/validation.rs` shrank 671 -> 618 (test_env dedupe).
- `support/fs.rs` stayed about 800.

**Real gains (keep them):**
- One config read per launch (`Startup`).
- Logger init runs before localization, which fixed the invisible unsupported-locale warning.
- 16 `ProxyCtx` one-liners replaced by the `ProxyRequest` mapping.
- Three `emit_*` branches folded into `Outcome`/`report`.
- One JSON fallback constant.
- dump.rs scene/audio duplication folded into the `MergeableEntry` trait plus a macro.
- `test_env` deduplicated from eight copies.
- `InsecureExecutable` centralizes the exec-permission rule.
- `TempFile` RAII replaced manual cleanups.
- 2e30b98 cleared Sonar smells in dump/systemd/fs.

**Not achieved:**
- The splits were intra-file (helpers, enums), not module extraction. router.rs still owns 8 concerns, and its test module holds another module's tests.
- Config knowledge moved *into* `support` (`PasswordConfigError` with config field names), the wrong direction.
- These edges predate the rounds and survive them: `config -> ipc` (loader.rs:5), the `schema <-> loader` cycle, and the `config <-> localization` cycle.
- No architecture guard was added for these contexts.
- 22 "used to / previously / earlier version" history comments now narrate the refactors inside the code (L07-21).
- The `--json`/config-failure exit-code divergence was frozen in a doc comment (router.rs:66-72) instead of being decided as a contract unit.

**Verdict:** the rounds reduced duplication well but relocated complexity within files. The next round must extract modules and add guards.

## 4. Proposed module split for this scope

Dependency rule for the target state (inner -> outer is forbidden):
- `support` is a leaf. It imports no other `crate::` module.
- `config` may import `support` and `domain`. It must not import `ipc`, `server`, `tui`, `cli` or `obs`.
- `runtime` may import `support`. It must not import `config` (after L07-22).
- `localization` may import `support`. It must not import `config` (after L07-16).
- `cli` is the composition root and may import everything except `obs::client` (existing guard).

### Before

```
src/cli/      args.rs(233) client_commands.rs(348) mod.rs router.rs(1155)
src/config/   dump.rs(573) loader.rs(255) model.rs(469) paths.rs(147) schema.rs(1051) writer.rs(28) mod.rs
src/runtime/  logger.rs(236) reconnect_policy.rs(231) shutdown.rs(46) mod.rs
src/service/  installer.rs(476) systemd_user_service.rs(538) mod.rs
src/support/  fs.rs(807) redaction.rs(364) validation.rs(618) mod.rs
```

### After

```
src/cli/
  mod.rs              mod declarations only
  args.rs             clap types (unchanged)
  router.rs           run(cli): logging -> Startup -> localization -> match -> commands::*/proxy::run (~40 lines)
  startup.rs          resolve_config_path, Startup
  logging.rs          effective_log_level, init_logging
  exit.rs             GENERIC_LOCAL_FAILURE_EXIT_CODE, fail()
  async_runtime.rs    multi_thread(context), current_thread()
  setup_wizard.rs     run(path, input, output), prompt_line, prompt_port
  commands/
    mod.rs
    init.rs           run_init
    validate.rs       run_validate_config
    server.rs         run_server
    tui.rs            run_tui
    service.rs        run_service, UnitVerb, service_action, resolve_service_exec_path
  proxy/
    mod.rs            run (was run_proxy)
    request.rs        ProxyRequest, proxy_payload (+ nested helpers)
    transport.rs      ProxyCtx { socket_path, json_output }, send, run_proxy_with, server_unavailable_hint
    report.rs         Outcome, TextStyle, ReportedCode, EnvelopeError, print_envelope, emit_*, print_result_*
src/config/
  mod.rs
  model.rs            Config + sections, CONFIG_VERSION
  schema.rs           validate() orchestration + rules (tests stay; loader/model tests leave)
  socket.rs           resolve_configured_socket_path            (breaks schema<->loader cycle)
  credentials.rs      PasswordConfigError, resolve_connection_password, resolve_password, validate_plaintext_password
  loader.rs           load*, LoadedRuntime, load_runtime
  writer.rs           write_atomic, write_default
  backup.rs           write_backup
  dump.rs             ObsResources + merge policy only (pure)
  store.rs            (new, L07-29) locked read-modify-write
  paths.rs            config_path (env override), locales_dir(Some)
src/runtime/
  logger.rs           LogFilterLevel, init_server/init_cli (single build, TTY ANSI, redacting writer)
  shutdown.rs         channel, install_signal_handler, wait_for_shutdown_signal
src/server/
  reconnect_policy.rs (moved from runtime)
src/service/
  installer.rs        + exec-path tests from router.rs
  systemd_user_service.rs  + CommandOutput/run_output
  hints.rs            START_DAEMON_COMMAND, INSTALL_SERVICE_COMMAND, ENABLE_SERVICE_COMMAND
src/support/
  mod.rs
  fs/mod.rs           path checks + private-dir policy + pub use of submodules (call sites unchanged)
  fs/atomic.rs        TempFile, create_secure_temp_file_in, write_atomic_with, write_private_file_atomic,
                      remove_with_type_guard, read_file_no_follow, open_append_private_no_follow
  fs/exec_perms.rs    InsecureExecutable, check_executable_permissions
  process.rs          current_uid
  app_dirs.rs         default_config_path, default_locales_dir   (breaks config<->localization cycle)
  redaction.rs        unchanged
  validation.rs       generic token/env helpers only
  test_env.rs         #[cfg(test)] env lock + helpers
```

`ensure_socket_file` leaves `support` for `src/ipc/socket_path.rs`. That is a cross-lane change; coordinate with the ipc lane.

### Move table

| Item | From | To | Finding |
|---|---|---|---|
| `resolve_config_path`, `Startup` (+impl) + tests `startup_*`, `config_path_precedence_*` | cli/router.rs:24-109, 1030-1154 | cli/startup.rs | L07-01 |
| `effective_log_level`, `init_logging` + tests `effective_log_level_*`, `init_logging_*`, `unsupported_locale_warning_*`, `SharedBuffer`, env wrappers | router.rs:136-168, 657-755, 876-933 | cli/logging.rs | L07-01 |
| `GENERIC_LOCAL_FAILURE_EXIT_CODE`, `fail` | router.rs:421-437 | cli/exit.rs | L07-01/14 |
| `tokio_runtime` | router.rs:362-387 | cli/async_runtime.rs `multi_thread` | L07-14 |
| `ProxyCtx::rt` | client_commands.rs:37-42 | cli/async_runtime.rs `current_thread` | L07-14 |
| `run_init` | router.rs:170-192 | cli/commands/init.rs | L07-01 |
| `run_validate_config` | router.rs:194-234 | cli/commands/validate.rs | L07-01 |
| `run_server` | router.rs:236-259 | cli/commands/server.rs | L07-01 |
| `first_time_setup`, `prompt_port`, `prompt_line` | router.rs:261-337 | cli/setup_wizard.rs | L07-01/12 |
| `run_tui` | router.rs:339-360 | cli/commands/tui.rs | L07-01 |
| `UnitVerb`, `service_action`, `run_service`, `resolve_service_exec_path` | router.rs:389-496 (minus 421-437) | cli/commands/service.rs | L07-01 |
| `ProxyRequest`, `proxy_payload` + tests 757-874 | router.rs:498-630 | cli/proxy/request.rs | L07-01 |
| `run_proxy` | router.rs:632-653 | cli/proxy/mod.rs | L07-01 |
| `server_unavailable_hint`, `ProxyCtx`, `send`, `run_proxy_with` | client_commands.rs:21-101 | cli/proxy/transport.rs | L07-01 |
| `report`, `emit_*`, `Outcome`, `TextStyle`, `print_envelope`, `print_result_*` + tests | client_commands.rs:103-348 | cli/proxy/report.rs | L07-01/19 |
| `service_exec_validator_*` tests | router.rs:935-1028 | service/installer.rs tests | L07-02 |
| `mod loader_tests` | config/schema.rs:1006-1051 | config/loader.rs tests | L07-02 |
| `connection_config_debug_*` tests | schema.rs:596-617 | config/model.rs tests | L07-02 |
| `write_atomic_round_trips` test | config/dump.rs:510-518 | config/writer.rs tests (new) | L07-02 |
| `test_env_lock`, `mod test_env` | support/validation.rs:18-81 | support/test_env.rs | L07-05 |
| `resolve_configured_socket_path` + its test | config/loader.rs:51-61, 167-175 | config/socket.rs | L07-03 |
| `PasswordConfigError`, `config_field_message`, `resolve_connection_password`, `MAX_PASSWORD_LENGTH` + password tests | support/validation.rs:16, 83-140, 253-275 | config/credentials.rs | L07-04 |
| `write_backup` + `backup_*` tests | config/dump.rs:174-216 | config/backup.rs | L07-17 |
| `current_uid` | support/fs.rs:327-356 | support/process.rs | L07-07 |
| `InsecureExecutable`, `check_executable_permissions` | support/fs.rs:272-312 | support/fs/exec_perms.rs | L07-07 |
| TempFile, temp create, atomic write, guarded removal, `read_file_no_follow` | support/fs.rs:143-270, 358-453 | support/fs/atomic.rs | L07-07 |
| `open_safe_log_file` body, `prepare_log_parent` | runtime/logger.rs:112-152 | support/fs/atomic.rs `open_append_private_no_follow` + `fs::ensure_private_dir_created` | L07-07 |
| `ensure_socket_file` + test | support/fs.rs:132-141, ~700-720 | ipc/socket_path.rs (replace wrapper at 100-102) | L07-07 (cross-lane) |
| `default_config_path`, default-locales branch | config/paths.rs:4-6, 28 | support/app_dirs.rs | L07-16 |
| `SYSTEMCTL_ENABLE_HINT` + literal hint lines | service/systemd_user_service.rs:14, cli/client_commands.rs:21-29, tui/widgets/connection.rs:36-45 | service/hints.rs | L07-15 |
| `reconnect_policy.rs` | runtime/ | server/ | L07-22 |

### Migration order (each step = one commit, full gate green)

1. Quick, no behavior change: L07-02, L07-05, L07-25, L07-08, L07-30.
2. Leaf hygiene: L07-06, then L07-07.
3. Context boundaries: L07-04, L07-03 steps 1+3, L07-16, L07-17 step 1, L07-15, L07-22.
4. CLI decomposition: L07-01, then L07-14, L07-19, L07-12A, L07-20. L07-21 rides along with each move.
5. Model hygiene: L07-18 step 1, then step 2 after characterization tests. L07-28 is cross-lane.
6. Behavior and contract changes, each alone with README and tests: L07-09, L07-10, L07-13, L07-12B, L07-17 steps 2-3, L07-23 step 2, L07-24, L07-11, L07-29, L07-27.

New guards go in `tests/dependency_boundaries.rs`, reusing its `disallowed_imports` / `imports_crate_module` helpers:
- `config_does_not_import_outer_layers`: `src/config` must not import `ipc`, `server`, `tui`, `cli`, `obs`.
- `support_is_a_leaf`: `src/support` must not import any `crate::` module outside `support`.
- `runtime_does_not_import_config`: after L07-22.
- `localization_does_not_import_config`: after L07-16. This one is a single file; scan `src/localization.rs` directly.

Note: the guards match `use` statements only. Fully qualified inline paths slip past them (e.g. schema.rs:80 `crate::localization::SUPPORTED_LOCALES`, schema.rs:106 `super::loader::…`), so implementers must grep for inline `crate::<module>::` paths too.

---

## 5. Findings

### L07-01 — `cli/router.rs` is a god file
- **Severity:** high | **Category:** god-file | **Smell:** Large Class / Divergent Change | **Technique:** Extract Module, Move Function
- **Locations:** `src/cli/router.rs:24-109` (config precedence + Startup), `:111-134` (run), `:136-168` (logging), `:170-234` (init, validate-config), `:236-337` (server + wizard), `:339-360` (TUI), `:362-387` (tokio runtime), `:389-496` (systemd verbs + exec path), `:498-653` (proxy mapping), `:655-1155` (tests).
- **Evidence:** 1155 lines total; production 1-654, tests 655-1155. The imports at lines 7-22 span:
  - `cli::{args, client_commands}`
  - `config::{loader, model, paths, schema, writer}`
  - `domain::errors`
  - `ipc::protocol::CommandPayload`
  - `runtime::logger`
  - `server::{daemon, options}`
  - `service::{installer, systemd_user_service}`
  - `support::validation`
- **Impact:** any change to logging, config precedence, service UX, the wizard or the proxy table edits one file. The wizard is untested. The two exit-code mappings are hard to see per path.
- **Recommendation** (one commit per step; `run()` stays the only entry point, called from `lib::run()`):
  1. Create `src/cli/startup.rs`. Move `resolve_config_path` and `struct Startup` (+impl) as `pub(crate)`, plus tests `startup_for`, `startup_*`, `config_path_precedence_*` (1030-1154) and the env wrappers they use.
  2. Create `src/cli/logging.rs`. Move `effective_log_level` and `init_logging` with tests `effective_log_level_*`, `init_logging_installs_*`, `unsupported_locale_warning_*`, `SharedBuffer`, `with_rust_log_env*`.
  3. Create `src/cli/exit.rs` (`GENERIC_LOCAL_FAILURE_EXIT_CODE`, `fail`) and `src/cli/async_runtime.rs` (`tokio_runtime` renamed `multi_thread`; see L07-14).
  4. Create `src/cli/commands/{mod,init,validate,server,tui,service}.rs`. Move `run_init`, `run_validate_config`, `run_server`, `run_tui`, and `run_service` + `UnitVerb` + `service_action` + `resolve_service_exec_path`.
  5. Create `src/cli/setup_wizard.rs` with `first_time_setup`, `prompt_port`, `prompt_line`. `commands/server.rs` calls `setup_wizard::run(path)`.
  6. Create `src/cli/proxy/`:
     - `mod.rs`: `run_proxy` renamed `run`.
     - `request.rs`: `ProxyRequest`, `proxy_payload` + tests 757-874.
     - `transport.rs` and `report.rs`: split from `client_commands.rs` per the move table.
     - Delete `client_commands.rs`. Integration tests do not import it.
     - Update CLAUDE.md's `cli` row (it names `client_commands`).
  7. `router.rs` keeps `run()` only. `src/cli/mod.rs` declares the new modules.

  No signature, message or exit-code changes. Raise visibility only to `pub(crate)` where needed.
- **Target paths:** listed in section 4.
- **Effort:** M | **Risk:** low (pure moves). Watch `use super::*` in moved tests and `ProxyCtx` field visibility.
- **depends_on:** L07-02 first (shrinks the test block).
- **Verification:**
  - `cargo test --lib cli::`
  - `cargo test --test cli_integration`
  - `cargo test --test architecture_boundaries` (cli still must not import `obs::client`)
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test --lib -- --list | wc -l` equal before and after
  - no file under `src/cli` over about 300 production lines
- **Skills:** refactoring-guru, code-perfection, clean-code-guard, architecture.
- **Verdict:** CONFIRMED. Line ranges re-checked. Only change: section 4 merges the proposed `proxy/render.rs` into `report.rs`, because 348 lines incl. tests do not justify 4 files (YAGNI).

### L07-03 — `config` imports `ipc`; `schema` <-> `loader` cycle; `validate()` is impure
- **Severity:** high | **Category:** boundary-violation | **Smell:** Inappropriate Intimacy (cyclic modules), outward dependency | **Technique:** Move Function, Extract Module, add architecture guard
- **Locations:**
  - `src/config/loader.rs:5`: `use crate::ipc::socket_path::resolve_server_socket_path;`
  - `src/config/loader.rs:8`: `use super::{model::Config, schema};`
  - `src/config/loader.rs:56-61`: `resolve_configured_socket_path`
  - `src/config/schema.rs:105-107`: `super::loader::resolve_configured_socket_path(...)`
  - `src/config/schema.rs:114-117`: env read through `resolve_connection_password`
- **Evidence:** loader calls `schema::validate`, and `schema::validate_socket_path` calls back into `loader`. So validation stats the filesystem via ipc socket-path checks and reads env vars via `password_env`. `tests/dependency_boundaries.rs` has guards only for `ipc` and `domain` (fns at lines 7 and 22).
- **Impact:** the config context depends on IPC transport, and a change in `ipc/socket_path.rs` ripples into config validation. Validation rules cannot be unit-tested as pure functions.
- **Recommendation:**
  1. Create `src/config/socket.rs`. Move `resolve_configured_socket_path` (`pub(crate)`, keep the exact `server.socket_path {error}` prefix) and test `resolve_configured_socket_path_prefixes_the_config_field_name`. `loader.rs` and `schema.rs` both call `super::socket::resolve_configured_socket_path`. The cycle is gone.
  2. Cross-lane, coordinate with the ipc lane: extract the pure resolution (`resolve_server_socket_path` and the default `/tmp/obsctl-{uid}/obsctl.sock` builder) into a leaf, e.g. `src/support/socket_location.rs`. `ipc::socket_path` re-exports it; `config::socket` imports the leaf.
  3. Add `config_does_not_import_outer_layers` to `tests/dependency_boundaries.rs`. Enable it after step 2, or allow-list the one `ipc` import until then.
  4. Optional later: split `validate` into `validate_rules` (pure) and `check_environment` (socket FS + password env). Call them in the current order so first-error ordering (pinned by `scene_profile_checks_do_not_pre_empt_earlier_errors`) is unchanged.
- **Effort:** M | **Risk:** steps 1 and 3 low; step 2 medium (cross-lane).
- **depends_on:** none (step 2 needs the ipc-lane split).
- **Verification:**
  - `cargo test --lib config::`
  - `cargo test --test config_compatibility`
  - `cargo test --test dependency_boundaries`
  - `cargo test --lib cli::` (`startup_rejects_invalid_socket_path` still asserts `server.socket_path`)
- **Skills:** refactoring-guru, rust-systems-contracts, architecture.
- **Verdict:** CONFIRMED.

### L07-13 — `--json` ignored when config load fails (proxy) and literal exit 1
- **Severity:** medium (adjusted from high) | **Category:** api-contract | **Smell:** Divergent exit-code paths | **Technique:** consolidate the error-reporting path
- **Locations:**
  - `src/cli/router.rs:632-653`: `Err(error) => return fail(t!("cli.config.load_failed", error = error))` at 636-639
  - `src/cli/router.rs:54-72`: Startup doc freezing the divergence
  - `src/cli/router.rs:357-358`: run_tui literal `1`
  - `README.md:658` ("2 | Config error"), `:666` ("config loading" under the local classification), `:681` ("With `--json`, stdout is the machine-readable contract and stderr is not used…")
- **Evidence:** `fail` writes stderr and returns 1 whatever `json_output` is. `ObsctlError::ConfigInvalid` maps to 2 in both tables. No `--json` + broken-config test in `tests/cli_integration.rs`.
- **Impact:** scripts parsing `--json` get empty stdout and exit 1 for a bad config.
- **Recommendation** (public contract, one unit, after L07-01):
  1. The owner decides: emit the envelope (exit 2 via the local classification), or document exit 1.
  2. If the envelope: in `proxy::run`, on `startup.runtime()` Err, build `ProxyCtx { socket_path: PathBuf::new(), json_output }` and `return ctx.emit_local_error(error)`. Check that `emit_local_error` takes `&ObsctlError` and yields `CONFIG_INVALID`/2 for `ConfigInvalid`.
  3. In `commands/tui.rs`, replace literal `1` with `exit::GENERIC_LOCAL_FAILURE_EXIT_CODE`. Same value.
  4. Update README "Observable CLI Contract" / Exit Codes. Add cli_integration tests `json_flag_wraps_config_load_failure_in_envelope` and the non-json variant.
  5. Remove the "deliberately left alone" paragraph from the Startup docs.
- **Effort:** S | **Risk:** medium (observable exit code).
- **depends_on:** L07-01.
- **Verification:** `cargo test --test cli_integration`; `obsctl --json --config /tmp/bad.yml status; echo $?`.
- **Skills:** building-clis, code-review-and-quality.
- **Verdict:** ADJUSTED. Severity high -> medium: the divergence is documented in code as frozen, so this needs an owner decision, not a silent fix. The recommendation now says the decision comes first.

### L07-09 — Shutdown fires when Ctrl-C handler registration fails
- **Severity:** medium | **Category:** error-handling | **Smell:** swallowed error turned into wrong control flow | **Technique:** Extract Function + fix
- **Location:** `src/runtime/shutdown.rs:26-44`.
- **Evidence:**
  ```rust
  tokio::select! {
      _ = async { if let Err(error) = tokio::signal::ctrl_c().await { tracing::warn!(...) } } => {}
      _ = sigterm.recv() => {}
  }
  ...
  let _ = tx.send(true);
  ```
  If `ctrl_c()` errors, the async block completes, `select!` returns, and `tx.send(true)` shuts the daemon down. The `None` arm (37-41) does the same. The module has no tests.
- **Impact:** a non-fatal warning becomes an immediate daemon stop.
- **Recommendation** (bug fix, own commit):
  1. Extract `async fn wait_for_shutdown_signal(ctrl_c: impl Future<Output = io::Result<()>>, sigterm: Option<impl Future<Output = Option<()>>>)`. On ctrl_c Err, log and then `std::future::pending::<()>().await` for that branch.
  2. If both sources fail, log once and stay pending forever. The daemon still stops via IPC/kill -9; document this.
  3. `install_signal_handler` awaits the helper, then `tx.send(true)`.
  4. `#[tokio::test(start_paused = true)]`: an erroring ctrl_c with pending sigterm does not resolve within `tokio::time::timeout`. A ready sigterm resolves.
- **Effort:** S | **Risk:** low.
- **Verification:** `cargo test --lib runtime::shutdown`; `cargo test --test server_integration`.
- **Skills:** clean-code-guard, code-review.
- **Verdict:** CONFIRMED.

### L07-10 — `obsctl service status` fails and drops output for an inactive unit
- **Severity:** medium | **Category:** error-handling | **Smell:** lossy error handling, misleading message | **Technique:** Introduce Parameter Object (`CommandOutput`)
- **Locations:**
  - `src/service/systemd_user_service.rs:61-82`: `SystemctlRunner::run`
  - `src/service/installer.rs:76-78`: `status()` -> `unit_command("status")`
  - `src/cli/router.rs:479-485`
- **Evidence:** on non-zero exit, `run` returns `ServiceInstallFailed(format!("{} {:?} failed: {stderr}", program.display(), args))` and discards stdout. `systemctl --user status` exits 3 for an inactive unit (systemctl(1) LSB codes), so status prints an error with a Rust debug array and exits 1.
- **Impact:** the main diagnostic command is useless when the service is stopped.
- **Recommendation** (behavior change, own commit):
  1. Add `pub struct CommandOutput { pub status: Option<i32>, pub stdout: String, pub stderr: String }` and `CommandRunner::run_output`. Keep `run` as the success-required wrapper.
  2. `ServiceInstaller::status()` uses `run_output` and returns stdout for exit codes 0 and 3. Other codes stay errors.
  3. Render args with `args.join(" ")`.
  4. Do not rename `ServiceInstallFailed` (public error tables, README). If wording changes, update README + tests in the same change.
  5. Extend `FakeRunner` in installer tests with an exit code. Add `status_reports_inactive_unit_output`.
- **Effort:** S | **Risk:** low-medium (status output only).
- **Verification:** `cargo test --lib service::`; manual: stop the unit, then `obsctl service status` prints the status text and exits 0.
- **Skills:** building-clis, rust-linux-apps, code-review.
- **Verdict:** CONFIRMED.

### L07-29 — Config file written by several processes without coordination
- **Severity:** medium | **Category:** concurrency | **Smell:** shared mutable resource without an owner | **Technique:** Extract Class (config store), single writer
- **Locations:**
  - `src/tui/actions.rs:677-690` (`persist_theme_choice`: `loader::load_or_default` then `writer::write_atomic`)
  - `src/server/command_executor.rs:380-395` (in-process `config_file` tokio mutex around merge/backup/write)
  - `src/config/writer.rs:10-24`
- **Evidence:** the daemon's mutex serializes writers inside the daemon only. The TUI process does its own read-modify-write. A theme save racing a dump-config or scene-profile save loses one update; atomic rename prevents torn files, not lost updates.
- **Impact:** saved settings silently disappear.
- **Recommendation:**
  1. Short term, no contract change: create `src/config/store.rs` with `pub fn update(path, f: impl FnOnce(&mut Config) -> Result<()>) -> Result<()>`.
     - It takes `libc::flock(LOCK_EX)` on `<config>.lock`, created 0o600 in the private parent via `support::fs`.
     - Then it loads, applies, and calls `writer::write_atomic`.
     - Use it in `persist_theme_choice` and inside the daemon's existing mutex.
  2. Long term (contract unit): add an IPC command so only the daemon writes the config. Touch `ipc::protocol::COMMANDS`, the README IPC table and tests together.
- **Effort:** M | **Risk:** medium (daemon write path).
- **Verification:**
  - New unit test: two threads call `store::update` on different fields; both fields are present after.
  - `cargo test --test server_integration`
  - `cargo test --test tui_session`
- **Skills:** code-review, security-and-hardening.
- **Verdict:** ADJUSTED. Dropped the claim that this breaks the "thin IPC client" rule: CLAUDE.md's hard rule is about OBS connections, not config writes. The lost-update defect stands.

### L07-12 — Setup wizard: echoed plaintext password, trimmed input, host validated last, untestable I/O
- **Severity:** medium | **Category:** security | **Smell:** Long Method with hidden I/O; insecure default | **Technique:** Extract Module, Parameterize I/O (seam)
- **Locations:**
  - `src/cli/router.rs:261-297`: `first_time_setup`
  - `src/cli/router.rs:314-337`: `prompt_line`
  - `src/config/schema.rs:121-126`: plaintext warning
- **Evidence:**
  - The password is read with `read_line` (echo on) and stored as `config.connection.password` (288-290). Validation then warns "plaintext password; use password_env instead".
  - `prompt_line` returns `buf.trim()` (331), so leading/trailing spaces in a password are lost.
  - `schema::validate_connection_host` runs at 282, after the port and password prompts, and an invalid host aborts the setup.
  - The wizard uses `std::io::stdin()`/`eprint!` directly and has no tests.
- **Recommendation:**
  - **A. Refactor** (behavior-preserving, after L07-01):
    1. Move to `src/cli/setup_wizard.rs` as `run(path, input: &mut impl BufRead, out: &mut impl Write)`. Production passes `stdin().lock()` and `stderr()`.
    2. Add unit tests with `Cursor`: defaults accepted; port re-prompts on `0` and garbage; password re-prompts on a control character.
  - **B. Behavior** (own commit):
    1. Prompt the host in a loop with `validate_connection_host`, like the port.
    2. Strip only the line terminator from the password, not whitespace.
    3. When stdin is a TTY, disable echo via `libc::tcgetattr/tcsetattr` (libc is already a dependency) with a restore guard, or offer `password_env`.
    4. New keys in `locales/en.yml` and `contrib/locales/uk.yml`.
- **Effort:** M | **Risk:** A low; B changes interactive UX.
- **depends_on:** L07-01.
- **Verification:** `cargo test --lib cli::setup_wizard`; `cargo test --test cli_integration`; manual `obsctl server` with no config in a TTY.
- **Skills:** security-and-hardening, building-clis, code-complete.
- **Verdict:** CONFIRMED.

### L07-04 — `support::validation` owns config-context password rules; mapping duplicated
- **Severity:** medium | **Category:** ddd-misplacement | **Smell:** Feature Envy, Shotgun Surgery, Duplicate Code | **Technique:** Move Function, Extract Function
- **Locations:**
  - `src/support/validation.rs:83-88` (`PasswordConfigError`), `:111-140` (`config_field_message` with `"connection.password …"` / `"connection.password_env …"` strings), `:253-275` (`resolve_connection_password`)
  - `src/config/schema.rs:114-117`
  - `src/obs/connection.rs:30-35`
  - `src/cli/router.rs:274-281`
- **Evidence:**
  - `.map_err(... config_field_message() ...)` into `ConfigInvalid` is written in schema.rs and again in obs/connection.rs.
  - The router calls `resolve_connection_password(Some(&value), "")` only to validate a typed plaintext password.
- **Recommendation:**
  1. Create `src/config/credentials.rs`. Move `PasswordConfigError`, `config_field_message`, `resolve_connection_password`, `MAX_PASSWORD_LENGTH`, and the password tests from validation.rs `mod tests`.
  2. Leave `pub use crate::config::credentials::…` re-exports in validation.rs only if needed for one commit. Note that a `support -> config` re-export violates the leaf rule; update imports directly instead (schema.rs, obs/connection.rs, router.rs, schema tests).
  3. Add `pub fn resolve_password(c: &ConnectionConfig) -> Result<Option<String>>`. It maps to `ObsctlError::ConfigInvalid(config_field_message().to_string())`. Replace schema.rs:115-117 and obs/connection.rs:32-35. Schema's `config_invalid` helper must produce the same `ConfigInvalid` text; check before replacing.
  4. Add `pub fn validate_plaintext_password(&str) -> Result<(), PasswordConfigError>` for the wizard.
  5. `support::validation` keeps only generic helpers (`ValidationError`, `trim_and_validate_*`, `read_env_token`, `read_env_path_token`, `read_password_env_value`, `validate_env_var_name`, `validate_no_control_*`).

  Messages stay byte-identical. obs → config import is allowed (obs already imports `config::model`).
- **Effort:** S | **Risk:** low.
- **Verification:**
  - `cargo test --lib config:: support:: obs::connection`
  - `cargo test --test config_compatibility`
  - `grep -rn 'connection\.password' src/support` -> empty
- **Skills:** refactoring-guru, clean-code-guard.
- **Verdict:** ADJUSTED. Line ranges refined (83-88 / 111-140). Dropped the "re-export from support" option because it would break the support-leaf rule.

### L07-06 — `write_atomic_with_temp_file`: 5 params + flag argument; installer duplicates flush/sync
- **Severity:** medium | **Category:** code-smell | **Smell:** Long Parameter List, Flag Argument, Duplicate Code | **Technique:** Introduce Parameter Object / Replace Flag with enum
- **Locations:**
  - `src/support/fs.rs:406-453`
  - `src/config/writer.rs:19`
  - `src/config/dump.rs:210-214`
  - `src/service/installer.rs:36-42`
- **Evidence:** the signature is `(path, tmp_prefix, mode, allow_overwrite: bool, write: F)`. All three production callers pass `0o600, true` and a closure that only does `write_all`. `false` appears only in the fs.rs test at line 496. installer.rs:37-39 calls `flush()` + `sync_all()` inside the closure; fs.rs:428-429 already does both.
- **Recommendation:**
  1. Add `pub fn write_private_file_atomic(path: &Path, tmp_prefix: &str, contents: &[u8]) -> io::Result<()>`. It delegates with `0o600`, overwrite allowed.
  2. Switch writer.rs, dump.rs and installer.rs to it. Drop installer's duplicate flush/sync.
  3. Replace `allow_overwrite: bool` with `pub enum Overwrite { Allow, Refuse }`. Update the 6 test call sites (fs.rs 496, 516, 535, 626, 640, 735). Keep `Refuse` for L07-17 step 3.

  Same mode, overwrite behavior and temp naming.
- **Effort:** S | **Risk:** low.
- **Verification:** `cargo test --lib support::fs config:: service::`.
- **Skills:** code-perfection, refactoring-guru, code-complete.
- **Verdict:** CONFIRMED.

### L07-02 — Tests in the wrong module
- **Severity:** medium | **Category:** test-smell | **Smell:** Feature Envy (tests) | **Technique:** Move Function
- **Locations:**
  - `src/cli/router.rs:935-1028` (`service_exec_validator_*`, which exercise `installer::validate_service_exec_path`)
  - `src/config/schema.rs:1006-1051` (`mod loader_tests`, which uses only `crate::config::loader`)
  - `src/config/schema.rs:596-617` (`connection_config_debug_*`, which tests `model::ConnectionConfig` Debug)
  - `src/config/dump.rs:510-518` (`write_atomic_round_trips`, which tests `writer::write_atomic`)
- **Evidence:** installer.rs already has overlapping `install_rejects_control_characters_in_exec_path` (274), `install_rejects_symlinked_exec_path` (296), `install_rejects_relative_exec_path` (316) and helper `make_exec_file` (202).
- **Recommendation:**
  1. Move router.rs 935-1028 (+ the `symlink`/`Write` imports they need) into `src/service/installer.rs` `mod tests`. Keep both versions unless the assertions are identical.
  2. Move the body of `mod loader_tests` into `src/config/loader.rs` `mod tests`.
  3. Move schema.rs 596-617 into `src/config/model.rs` `mod tests` (create it if absent).
  4. Move dump.rs 510-518 into a new `#[cfg(test)] mod tests` in `src/config/writer.rs`.
- **Effort:** S | **Risk:** none.
- **Verification:** `cargo test --lib -- --list | wc -l` equal before/after; `cargo test --lib service:: config::`.
- **Skills:** refactoring-guru.
- **Verdict:** CONFIRMED.

### L07-14 — Two tokio runtime builders; "generic failure = 1" spelled three ways
- **Severity:** medium | **Category:** duplication | **Smell:** Duplicate Code, Magic Number | **Technique:** Extract Function, Replace Magic Number with Named Constant
- **Locations:**
  - `src/cli/router.rs:369-387` (multi-thread + localized message)
  - `src/cli/client_commands.rs:37-42` (current-thread, no message)
  - `src/cli/router.rs:357` (literal `1`), `:428` (const)
  - `src/ipc/protocol.rs:861-865` (`.unwrap_or(1)`)
- **Recommendation:**
  1. `src/cli/async_runtime.rs`: `pub(crate) fn multi_thread(context: &str) -> Result<Runtime, ObsctlError>` (current body) and `pub(crate) fn current_thread() -> Result<Runtime, ObsctlError>` (ProxyCtx::rt body). Keep both flavors.
  2. `src/cli/exit.rs` owns the const and `fail`. Replace router.rs:357.
  3. Ask the ipc lane to name the protocol.rs:864 fallback, e.g. `PublicErrorCode::UNKNOWN_CODE_EXIT_CODE`, documented against README "unknown error.code exits 1".
- **Effort:** S | **Risk:** low.
- **depends_on:** L07-01.
- **Verification:** `cargo test --lib cli::`; `cargo test --test cli_integration` (`default_mode_redacts_unknown_daemon_error_message` expects 1).
- **Skills:** clean-code-guard.
- **Verdict:** CONFIRMED.

### L07-15 — Daemon-start hint duplicated in CLI and TUI
- **Severity:** medium | **Category:** duplication | **Smell:** Duplicate Code (knowledge) | **Technique:** Extract Module (constants)
- **Locations:**
  - `src/cli/client_commands.rs:17, 21-29`
  - `src/tui/widgets/connection.rs:11, 36-45`
  - `src/service/systemd_user_service.rs:14`
  - `src/cli/router.rs:464`
- **Evidence:** both hard-code `"  obsctl server --headless"` and `"  obsctl service install"`. `SYSTEMCTL_ENABLE_HINT` lives in the process-runner module.
- **Recommendation:**
  1. Create `src/service/hints.rs` with `START_DAEMON_COMMAND`, `INSTALL_SERVICE_COMMAND` and `ENABLE_SERVICE_COMMAND` (the current hint value).
  2. In `systemd_user_service.rs`: `pub use super::hints::ENABLE_SERVICE_COMMAND as SYSTEMCTL_ENABLE_HINT;` for one commit, then update the 3 importers and drop the alias.
  3. Format both outputs from the constants. Bytes stay identical (keep the two-space indent at the call sites).
- **Effort:** S | **Risk:** low.
- **Verification:** `cargo test --test cli_integration json_flag_wraps_local_server_unavailable_in_envelope`; `cargo test --test tui_widget_rendering`.
- **Skills:** clean-code-guard.
- **Verdict:** ADJUSTED. Dropped "Inappropriate Intimacy, presentation imports infrastructure": no project rule forbids cli/tui -> service. The finding is the duplicated text.

### L07-16 — `config` <-> `localization` cycle; locale-membership rule written twice
- **Severity:** medium | **Category:** boundary-violation | **Smell:** cyclic dependency, Duplicate Code | **Technique:** Move Function, Extract Function, pass dependency as parameter
- **Locations:**
  - `src/config/schema.rs:79-86`
  - `src/localization.rs:41, 173, 188-193`
  - `src/config/paths.rs:4-6, 22-32`
- **Evidence:**
  - schema.rs:80 `crate::localization::SUPPORTED_LOCALES.contains(&locale.to_ascii_lowercase().as_str())`
  - localization.rs:41 and :189 call `crate::config::paths::locales_dir`
  - localization.rs:173 repeats the membership check
- **Recommendation:**
  1. Add `pub fn is_supported_locale(value: &str) -> bool` in localization.rs (lowercases internally). Use it at schema.rs:80 and localization.rs:173.
  2. Create `src/support/app_dirs.rs` with `default_config_path()` (moved body) and `default_locales_dir()` (the `None` branch of `locales_dir`). `config::paths` re-exports `default_config_path` (config -> support is allowed).
  3. Change `localization::init(config_path, config_locale)` to `init(locales_dir: Option<PathBuf>, config_locale)`. `cli` passes `config::paths::locales_dir(startup.config_path.as_deref())`. Line 41 uses `support::app_dirs::default_locales_dir()`.
  4. Add the `localization_does_not_import_config` guard.
- **Effort:** S | **Risk:** low.
- **Verification:** `cargo test --lib localization config::paths config::schema`; `grep -n 'crate::config' src/localization.rs` -> empty.
- **Skills:** refactoring-guru, architecture.
- **Verdict:** CONFIRMED.

### L07-17 — `config/dump.rs` mixes merge policy with backup I/O; fake-success path; same-second overwrite
- **Severity:** medium | **Category:** ddd-misplacement | **Smell:** Divergent Change, fake success return | **Technique:** Move Function, Replace sentinel with Option
- **Locations:**
  - `src/config/dump.rs:14-172` (pure merge)
  - `src/config/dump.rs:174-216` (`write_backup`)
  - `src/server/command_executor.rs:389-395`
- **Evidence:**
  - `if !config_path.exists() { return Ok(config_path.with_extension("yml.bak")); }`: nothing is written, yet the executor logs `backup: <path>`.
  - The backup name `{stem}.{secs}.bak.yml` is written with overwrite allowed, so two dumps in one second replace the first backup.
- **Recommendation:**
  1. Refactor: create `src/config/backup.rs`. Move `write_backup` + `backup_*` tests. The executor imports `config::backup::write_backup`.
  2. Behavior, own commit: return `Result<Option<PathBuf>>` and adjust the `info!` line.
  3. Behavior, own commit: write with `Overwrite::Refuse` (L07-06) and retry with a `-N` suffix on `AlreadyExists`.
- **Effort:** S | **Risk:** step 1 low; steps 2-3 change log text and file naming.
- **depends_on:** L07-06 (step 3).
- **Verification:** `cargo test --lib config::`; `cargo test --test server_integration`.
- **Skills:** refactoring-guru, clean-code-guard.
- **Verdict:** CONFIRMED.

### L07-05 — Test-only env helpers inside production `validation.rs`; socket_path re-implements them
- **Severity:** low (adjusted from medium) | **Category:** test-smell | **Smell:** misplaced test infrastructure, Duplicate Code | **Technique:** Extract Module
- **Locations:**
  - `src/support/validation.rs:18-81`
  - `src/ipc/socket_path.rs:330-345` (and the copy at 571)
  - `src/support/validation.rs:421-439`
- **Evidence:** `with_xdg_runtime_dir_os` in socket_path takes `test_env_lock()` and does its own `unsafe set_var/remove_var` + restore. That is the copy the helpers were meant to remove.
- **Recommendation:**
  1. Create `src/support/test_env.rs` with `test_env_lock`, `with_env_var`, `with_env_var_os`, `set_or_remove`. Declare it as `#[cfg(test)] pub(crate) mod test_env;` in `support/mod.rs`.
  2. Update the importers: `grep -rn 'validation::test_env' src`.
  3. Cross-lane: make socket_path's wrappers delegate to `with_env_var_os`, then make `test_env_lock` private.
  4. Optional: `#[cfg(unix)]` on `read_password_env_value_rejects_non_unicode_value` (cosmetic, since the crate is unix-only; see L07-08).
- **Effort:** S | **Risk:** low.
- **Verification:** `cargo test --all-targets --all-features`; `grep -rn 'test_env_lock' src` -> only `support/test_env.rs`.
- **Skills:** refactoring-guru, rust-systems-contracts.
- **Verdict:** ADJUSTED. Severity lowered (test-only). Removed the claim that the SAFETY comment is contradicted: socket_path holds the same lock, so it is sound, just duplicated.

### L07-07 — `support/fs.rs` bundles six concerns; socket guard is ipc's; logger duplicates the no-follow open
- **Severity:** low (adjusted from medium) | **Category:** god-file (cohesion) | **Smell:** Divergent Change, Middle Man, Duplicate Code | **Technique:** Extract Module, Move Function, Inline wrapper
- **Locations:**
  - `src/support/fs.rs:24-163` (path predicates + private dir + file guards incl. `ensure_socket_file` at 132-141)
  - `:165-270` (guarded removal, TempFile)
  - `:272-312` (exec perms)
  - `:327-356` (`current_uid`)
  - `:358-453` (temp create, atomic write)
  - `src/ipc/socket_path.rs:100-102` (pass-through wrapper)
  - `src/runtime/logger.rs:112-152`
- **Evidence:**
  - Production is about 324 lines. That is not huge, but it has 5 unrelated reasons to change.
  - `open_safe_log_file` repeats `ensure_path_not_symlink` + `O_NOFOLLOW` + `is_file`, like `read_file_no_follow` (143-163).
  - `prepare_log_parent` builds a fake `parent.join("obsctl.log")` just to call `ensure_private_parent`.
- **Recommendation** (public paths kept by `pub use`):
  1. `src/support/fs.rs` -> `src/support/fs/mod.rs`. It keeps path checks + private-dir policy and adds `pub fn ensure_private_dir_created(dir: &Path)`, replacing the logger probe.
  2. `src/support/fs/atomic.rs`: TempFile, `create_secure_temp_file_in`, atomic write (after L07-06), `remove_with_type_guard`, `read_file_no_follow`, and new `open_append_private_no_follow(path)` (body from logger.rs:121-152). The logger calls it.
  3. `src/support/fs/exec_perms.rs`: `InsecureExecutable`, `check_executable_permissions`.
  4. `src/support/process.rs`: `current_uid`. `fs` re-exports it for one commit, then importers are updated.
  5. Cross-lane: move the `ensure_socket_file` body into `ipc/socket_path.rs:100-102` (replacing the wrapper), with its test. Delete the fs copy.
  6. Add the `support_is_a_leaf` guard.

  Do not split further. Five files for 324 production lines is the limit (YAGNI).
- **Effort:** M | **Risk:** low.
- **depends_on:** L07-06.
- **Verification:**
  - `cargo test --lib support:: ipc::socket_path runtime::logger`
  - `cargo test --test ipc_integration --test server_integration`
  - `cargo test --test dependency_boundaries`
- **Skills:** refactoring-guru, security-and-hardening.
- **Verdict:** ADJUSTED. Severity lowered, because 324 production lines is a cohesion problem, not a god file. The original separate `path_checks.rs`/`private_dir.rs` files were merged back into `fs/mod.rs`.

### L07-08 — Non-unix cfg branches are dead and fail open
- **Severity:** low | **Category:** dead-code | **Smell:** Speculative Generality | **Technique:** Remove Dead Code + `compile_error!`
- **Locations:**
  - `src/support/fs.rs:56-59` (returns `true`), `:352-355` (uid `0`), `:314-320` (`secure_permissions` no-op off unix), `:386-393`
  - `src/service/systemd_user_service.rs:179-183`
  - `src/support/fs.rs:3-4` + `:134` (`is_socket` used with a unix-only import)
  - `src/runtime/shutdown.rs:12` (`tokio::signal::unix` unconditional)
- **Evidence:** the crate cannot compile on non-unix, and release.yml builds Linux only. If someone ported it, the private-dir check would pass everything.
- **Recommendation:**
  1. Add `#[cfg(not(unix))] compile_error!("obsctl supports Unix platforms only");` to `src/lib.rs`.
  2. Delete the listed `#[cfg(not(unix))]` branches and the now-redundant `#[cfg(unix)]` wrappers (keep the bodies).
- **Effort:** S | **Risk:** none on Linux.
- **Verification:** `cargo build --release`; `cargo clippy --all-targets --all-features -- -D warnings`; `cargo test --lib support::fs service::`.
- **Skills:** clean-code-guard, security-and-hardening, rust-systems-contracts.
- **Verdict:** CONFIRMED.

### L07-11 — Unit-file escaping writes `\$`; systemd documents `$$`
- **Severity:** low | **Category:** security/correctness | **Smell:** incorrect escaping | **Technique:** Substitute Algorithm
- **Locations:** `src/service/systemd_user_service.rs:42-53` (`.replace('$', "\\$")`); test at `:225-229` pins `\$`.
- **Evidence:** systemd.service(5): a literal `$` in a command line is written `$$`. `\$` is not in systemd's escape list. Not reproduced against a live systemd.
- **Recommendation:**
  1. Verify: `unit_file_content(Path::new("/tmp/we$ird/obsctl"))` -> file -> `systemd-analyze --user verify`.
  2. If confirmed, use `.replace('$', "$$")` and update `unit_file_escapes_exec_path_with_dollar` in the same commit.
- **Effort:** S | **Risk:** low.
- **Verification:** `systemd-analyze --user verify <unit>`; `cargo test --lib service::systemd_user_service`.
- **Skills:** security-and-hardening, rust-linux-apps.
- **Verdict:** CONFIRMED as PLAUSIBLE (code verified; systemd behavior must be checked first, step 1).

### L07-18 — Legacy field in runtime `ConnectionConfig`; 4 edits per top-level key; version magic number
- **Severity:** low | **Category:** code-smell | **Smell:** Temporary Field, Shotgun Surgery, Magic Number | **Technique:** Extract Class (document type), named constant
- **Locations:**
  - `src/config/model.rs:6-34` (Config), `:36-61` (ConfigDocument, `deny_unknown_fields`), `:63-79` (From, `.take()` at 65), `:81-100` (version `1` at 82/88), `:160-193` (`reconnect` legacy field; manual Debug omits it)
  - `src/config/schema.rs:46-53` (`version != 1`)
- **Recommendation:**
  1. Add `pub const CONFIG_VERSION: u32 = 1;` and use it in `default_version`, `Default`, `validate_version`.
  2. Only after characterization tests: add a private `ConnectionDocument { #[serde(flatten)] connection: ConnectionConfig, #[serde(default)] reconnect: Option<ReconnectConfig> }` and drop the field from `ConnectionConfig`.
     - First add tests to `tests/config_compatibility.rs` for legacy `connection.reconnect`, explicit `password_env: null`, an unknown key inside `connection`, and a quoted/unquoted `port`. Pin current behavior.
     - `serde(flatten)` buffers through `Content`, which can change integer handling and unknown-field handling.
     - `ConnectionConfig` is not `deny_unknown_fields` today, so unknown keys inside `connection` are ignored. Keep that.
  3. Split `model.rs` into a directory only if it grows; 469 lines today, about 380 production.
- **Effort:** M | **Risk:** step 2 medium (serde semantics). ObsSnapshot is not affected.
- **Verification:** `cargo test --test config_compatibility`; `cargo test --lib config::` (`legacy_connection_reconnect_is_migrated`).
- **Skills:** rust-systems-contracts, refactoring-guru.
- **Verdict:** ADJUSTED. Line ranges fixed, and the flatten risk is made concrete (Content buffering, unknown keys currently ignored inside `connection`).

### L07-19 — Proxy error reporting is string-typed
- **Severity:** low | **Category:** code-smell | **Smell:** Primitive Obsession, Data Clumps, Duplicate Code | **Technique:** Replace Type Code with Enum, Introduce Parameter Object
- **Locations:**
  - `src/cli/client_commands.rs:111-137` (`report`; 3 `redact_message` calls at 121, 127, 132)
  - `:139-149` (`emit_response_error`, `code.to_string()`)
  - `:188-198` (`Outcome.code: String`)
  - `:246-264` (`print_envelope(..., error: Option<(&str, &str)>, ...)`, redacts again at 255)
- **Recommendation** (in `cli/proxy/report.rs` after L07-01):
  1. Add `enum ReportedCode { Known(PublicErrorCode), Unknown(String) }` with `as_str()` and `exit_code()`. `Unknown` gives the named constant from L07-14, equal to 1.
  2. `emit_response_error` uses `PublicErrorCode::parse(code).map_or_else(|| ReportedCode::Unknown(code.into()), ReportedCode::Known)`.
  3. Add `struct EnvelopeError<'a> { code: &'a str, message: &'a str }` to replace the tuple.
  4. Redact once in `report` (`let message = redact_message(&outcome.message);`) and drop the redact in `print_envelope`. Before dropping it, check that no other caller passes unredacted text to `print_envelope`. Redaction is idempotent, so output is identical.
- **Effort:** S | **Risk:** low.
- **depends_on:** L07-01, L07-14.
- **Verification:** `cargo test --test cli_integration` (`json_flag_redacts_unknown_daemon_error_message`, `default_mode_redacts_unknown_daemon_error_message`); unit test `exit_code_for_public_error_code` vs `PublicErrorCode::ALL`.
- **Skills:** code-perfection.
- **Verdict:** ADJUSTED. Added the precondition to audit other `print_envelope` callers before removing its redaction.

### L07-20 — User-facing literals bypass `rust_i18n`
- **Severity:** low | **Category:** convention | **Smell:** convention violation, Magic Number | **Technique:** replace literal with message key / constant
- **Locations:**
  - `src/cli/router.rs:612-614` (`"percent must be 0-100"`; clap already restricts `percent`, args.rs:91-92)
  - `src/cli/client_commands.rs:71-73` (`"invalid command name: {error}"`), `:142` (`"unknown error"`)
  - `src/cli/args.rs` value-parser messages
- **Recommendation:**
  1. Add `cli.proxy.*` keys to `locales/en.yml` + `contrib/locales/uk.yml`. Use `t!` at the three sites. The `the_shipped_ukrainian_file_translates_every_english_key` test enforces uk coverage.
  2. Add a one-line comment in args.rs naming the exception: clap parses before the locale is set.
  3. Keep the defensive percent check. Introduce `MAX_VOLUME_PERCENT` shared with the args.rs range.
- **Effort:** S | **Risk:** low. Note: the `--json` `error.message` for these cases changes only in non-en locales; `error.code` is unchanged.
- **Verification:** `cargo test --lib localization cli::`; `cargo test --test cli_integration`.
- **Skills:** clean-code-guard.
- **Verdict:** CONFIRMED.

### L07-21 — History-narration comments
- **Severity:** low | **Category:** code-smell | **Smell:** Comments (Clean Code ch. 4) | **Technique:** rewrite as a present-tense invariant
- **Locations (examples):**
  - `src/cli/router.rs:35-40, 48-53, 112-119, 209-216, 391-397, 515-521`
  - `src/cli/client_commands.rs:103-110, 163-168, 230-238`
  - `src/support/fs.rs:224-236, 331-342`
  - `src/support/validation.rs:24-36, 120-125`
- **Evidence:** `grep -rnE 'used to|[Pp]reviously|old code|earlier version|Please do not|An earlier' src/cli src/config src/support src/runtime src/service` -> 22 hits. Examples: router.rs:393 "`service_action` used to take…", fs.rs:333 "An earlier version inferred the id…".
- **Recommendation:** during each L07-01/-04/-07 move, rewrite every hit as an invariant ("X is resolved once; callees must not re-apply the fallback"). Keep the *why*, drop the history. No code change.
- **Effort:** S | **Risk:** none.
- **Verification:** the grep above returns 0 in production code (test regression rationale may stay).
- **Skills:** clean-code-guard.
- **Verdict:** ADJUSTED. The grep finds 22 hits, not 23.

### L07-22 — `runtime/reconnect_policy.rs` belongs to the server context
- **Severity:** low | **Category:** ddd-misplacement | **Smell:** misplaced module, hidden dependency | **Technique:** Move Module, Parameterize Method
- **Locations:**
  - `src/runtime/reconnect_policy.rs:1-84` (imports `config::model::ReconnectConfig` at 5; `rand::thread_rng()` at 73)
  - `src/server/obs_supervisor.rs:16` (sole consumer)
  - `src/runtime/mod.rs:2`
- **Recommendation:**
  1. `git mv src/runtime/reconnect_policy.rs src/server/reconnect_policy.rs`. Add `pub mod reconnect_policy;` in `server/mod.rs`, remove it from `runtime/mod.rs`, and fix the obs_supervisor import.
  2. Add `pub fn next_delay_with(&mut self, rng: &mut impl rand::Rng) -> Option<Duration>`. `next_delay` delegates with `thread_rng()`. Tests may use a seeded `StdRng`.
  3. Add the `runtime_does_not_import_config` guard.
- **Effort:** S | **Risk:** low.
- **Verification:** `cargo test --lib server::reconnect_policy server::obs_supervisor`; `cargo test --test server_integration`.
- **Skills:** refactoring-guru, architecture.
- **Verdict:** CONFIRMED. Update the CLAUDE.md module table (`runtime` row) in the same commit.

### L07-23 — Logger forces ANSI on stderr; subscriber assembly duplicated
- **Severity:** low | **Category:** ux | **Smell:** Duplicate Code | **Technique:** Consolidate Duplicate Conditional Fragments
- **Locations:** `src/runtime/logger.rs:64-67` and `:108` (`.with_ansi(true)`), `:80-95` (two registry builds).
- **Evidence:** the systemd unit runs `server --headless`, so stderr goes to journald with escape codes.
- **Recommendation:**
  1. Refactor: `let file_layer = file.map(|f| fmt::layer().with_writer(Mutex::new(f)).with_ansi(false).with_target(true));` then build the registry once with `.with(file_layer)` (`Option<L>` implements `Layer`).
  2. Behavior, own commit: `.with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))` in both init functions.
- **Effort:** S | **Risk:** low.
- **Verification:** `cargo test --lib runtime::logger`; manual `journalctl --user -u obsctl` shows no `\x1b[`.
- **Skills:** building-clis, rust-linux-apps.
- **Verdict:** CONFIRMED.

### L07-24 — No redaction at the log sinks
- **Severity:** low (adjusted from medium) | **Category:** security (defense in depth) | **Smell:** missing boundary control | **Technique:** Decorator (redacting writer)
- **Locations:** `src/runtime/logger.rs:61-110`; `src/support/redaction.rs`.
- **Evidence:** `redact_message`/`redact_json_value` are used only in `src/cli/client_commands.rs` and `src/ipc/protocol.rs`. The file layer (`~/.local/share/obsctl/obsctl.log`) and stderr write events verbatim. No current leak was found.
- **Recommendation:**
  1. In logger.rs add `RedactingWriter<W: io::Write>`. It buffers to `\n` and writes `redact_message(line)`; on flush/drop it writes any remainder redacted. Also add `RedactingMakeWriter<M: MakeWriter>`.
  2. Wrap the stderr and file writers.
  3. Test: subscriber over a shared buffer; `warn!("password=hunter2")`; the buffer has `[REDACTED]`, not `hunter2`. Idempotence makes double redaction with logs-topic replay safe.
- **Effort:** S | **Risk:** low-medium (per-line CPU; partial-line buffering).
- **Verification:** `cargo test --lib runtime::logger`; `cargo test --test server_integration` (logs topic).
- **Skills:** security-and-hardening.
- **Verdict:** ADJUSTED. Severity lowered: no leak exists today, this is defense in depth.

### L07-25 — Unused dependencies `anyhow`, `tracing-appender`
- **Severity:** low | **Category:** build | **Smell:** Dead Code (dependency) | **Technique:** remove dependency
- **Locations:** `Cargo.toml:24` (`tracing-appender = "0.2"`), `:30` (`anyhow = "1"`).
- **Evidence:** `grep -rln 'anyhow\|tracing_appender' src tests` -> no files.
- **Recommendation:** delete both lines and run the full gate.
- **Effort:** S | **Risk:** none if the build passes.
- **Verification:** `cargo build --release`; `cargo test --all-targets --all-features`; `cargo clippy --all-targets --all-features -- -D warnings`.
- **Skills:** clean-code-guard.
- **Verdict:** CONFIRMED.

### L07-26 — Repeated test fixtures
- **Severity:** low | **Category:** test-smell | **Smell:** Duplicate Code (tests) | **Technique:** Extract Function (test helper)
- **Locations:** `src/service/systemd_user_service.rs:369-521` (shim script created 5x); `src/cli/router.rs:876-1028` (exec file created 6x; `Cli { .. }` literal 4x at 878-929).
- **Recommendation:**
  1. Add `fn write_shim(dir: &Path, body: &[u8]) -> PathBuf` in the systemd tests.
  2. After L07-02, reuse installer's `make_exec_file` (add a `mode` parameter).
  3. Add `fn cli(command, verbose, log_level) -> Cli` in the `cli/logging.rs` tests.
- **Effort:** S | **Risk:** none.
- **depends_on:** L07-02, L07-01.
- **Verification:** test count unchanged; `cargo test --lib service:: cli::`.
- **Skills:** refactoring-guru.
- **Verdict:** CONFIRMED.

### L07-27 — Global flags ignored outside their command; clap usage errors exit 2 = "Config error"
- **Severity:** low | **Category:** api-contract (docs) | **Smell:** Speculative Generality (global flag) | **Technique:** rename / document
- **Locations:**
  - `src/cli/args.rs:30-42` (`--force` global, help "Force overwrite or override safety checks"; `--json` global)
  - `src/cli/router.rs:126-133` (only `run_init` reads `force`)
  - `README.md:658` (`2 | Config error`)
  - `tests/cli_integration.rs` (pins `.code(2)` for conflicting scene-profile flags)
- **Recommendation:**
  1. Doc-only now: add a README Exit Codes note that argument-parser usage errors exit 2 (clap convention).
  2. Change `--force` help to "Overwrite an existing config (init only)" (clap help text, not an i18n string).
  3. Optional later contract unit: move `force` into `Commands::Init`, keeping a hidden global alias.
- **Effort:** S | **Risk:** none.
- **Verification:** `cargo test --test cli_integration`; review `obsctl --help`.
- **Skills:** building-clis.
- **Verdict:** CONFIRMED.

### L07-28 — Resource-name rule re-spelled outside `domain::names` (cross-lane)
- **Severity:** low | **Category:** duplication | **Smell:** Duplicate Code (knowledge), Shotgun Surgery | **Technique:** use the existing canonical helper
- **Locations:**
  - `src/domain/names.rs:78-80` (`checked_name`)
  - Direct pairs: `src/obs/requests.rs:36`, `src/obs/validation.rs:72`, `src/server/snapshot_refresh.rs:229`, `src/server/command_args.rs:42, 93`
  - `MAX_TARGET_TOKEN_LENGTH` in `src/support/validation.rs`
- **Recommendation:**
  1. Add `pub const MAX_NAME_LENGTH: usize = MAX_TARGET_TOKEN_LENGTH;` in `domain::names`.
  2. The obs and server lanes replace the five name sites with `checked_name`. Error types match (`ValidationError`).
  3. `obs/event_decoder.rs:39, 68` (event types) and `runtime/logger.rs:40` (log level) stay on the generic helper, each with its own named limit.
- **Effort:** S | **Risk:** low.
- **Verification:** `cargo test --all-targets --all-features`.
- **Skills:** clean-code-guard.
- **Verdict:** CONFIRMED.

### L07-30 — CLAUDE.md lists a non-existent `support::json`
- **Severity:** low | **Category:** docs | **Smell:** documentation drift | **Technique:** update docs
- **Locations:** `CLAUDE.md:55` (`support` row names `json`); `src/support/mod.rs:1-3` (only `fs`, `redaction`, `validation`).
- **Recommendation:** update the row now. Update it again as L07-05/-07/-16 land: `fs/`, `process`, `app_dirs`, `redaction`, `validation`, `test_env` (cfg(test)). Also update the `cli` row after L07-01 and the `runtime` row after L07-22.
- **Effort:** S | **Risk:** none.
- **Verification:** compare the CLAUDE.md row with `ls src/support`.
- **Skills:** clean-code-guard.
- **Verdict:** CONFIRMED.

---

## 6. Strengths to preserve

- **`support` is a real leaf today.** `fs.rs`, `redaction.rs` and `validation.rs` import no other crate module. Guard it (L07-07 step 6).
- **Atomic writes:** `create_new` + mode 0o600 temp file, RAII `TempFile` removal on every early exit, `flush` + `sync_all` before rename, and the destination re-checked right before rename (`fs.rs:237-270, 406-453`).
- **`remove_with_type_guard`** renames into a private temp name before the type check, which closes the check-then-delete race and restores on mismatch (`fs.rs:165-222`).
- **`current_uid`** uses `geteuid()` with a precise SAFETY comment.
- **Redaction** is UTF-8 safe and idempotent, shares one range walker, and is tested on Cyrillic, URL userinfo and double redaction.
- **`SystemctlRunner` hardening:** `env_clear` + fixed PATH, vetted `XDG_RUNTIME_DIR`, allowlisted binary checked for owner-only writability and no setuid.
- **Exit-code tables** are consistent, with a test tying `exit_code_for_public_error_code` to `PublicErrorCode::ALL`.
- **`proxy_payload`** is an exhaustive match: a new subcommand fails to compile until it is routed (`router.rs:620-629`).
- **One envelope builder** and one fallback constant; `report()` is the single json-vs-stderr decision point.
- **Config validation** separates errors from warnings and pins first-error ordering in tests.
- **`LogFilterLevel`** is parsed once into an enum. Logging is installed before localization, with a test proving it.
- **`MergeableEntry` trait + macro** removed the scene/audio merge duplication.
- **`ReconnectPolicy`** documents and tests the bounded-retry stop rule, including a flat multiplier.

## 7. Refuted findings appendix

None. All 30 reviewer findings matched the code.

Adjusted (not refuted): L07-04, -05, -07, -13, -15, -18, -19, -21, -24, -29.
- **Severity lowered:** L07-05, L07-07, L07-13, L07-24.
- **Claim narrowed:** L07-15 (no rule forbids cli/tui -> service), L07-29 (the CLAUDE.md hard rule covers OBS connections only).
- **Recommendation changed:** L07-04 (no support -> config re-export), L07-07 (fewer files), L07-18 (concrete serde risk), L07-19 (audit `print_envelope` callers first).
- **Count corrected:** L07-21 (22 hits, not 23).
