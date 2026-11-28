# Completeness critic: 00-PLAN.md

- Date: 2026-11-28. Baseline: `89a1e92`. Read-only on `src/` and `tests/`. No cargo build or test was run; command syntax was checked against `cargo test --help` (cargo 1.100).
- Inputs read: `00-PLAN.md` (all sections), `README.md`, the finding headers of all 12 lane files, and the lane text of the findings that were spot-checked.
- Every edit to `00-PLAN.md` is marked inline with "critic addition" or "critic fix". A copy of the pre-edit plan is in the session scratchpad. It is not part of the deliverable.

## 1. What was checked and the result

| # | Check | Method | Result |
|---|---|---|---|
| 1 | Every src file over ~400 prod lines has a split task, or a stated reason why it needs none | Counted production lines (above the first `#[cfg(test)] mod`) for every `src/**/*.rs` | 21 files are over 400. 20 map to split tasks. `widgets/splash.rs` (508) is the accepted exception. Seven files sit in the 300-400 band (`widgets/scene_profile.rs` 393, `config/model.rs` 380, `widgets/stats.rs` 369, `ipc/unix_client.rs` 346, `config/schema.rs` 314, `ipc/socket_path.rs` 314, `widgets/live_bar.rs` 311). They had no explicit reason, so one was added to section 6 with a re-measure at Checkpoint W3. |
| 2 | Finding index is complete | Script: `###` ids in lanes vs section 8 rows vs each task's `Findings:` line vs the reverse index | 319/319 lane ids are indexed. 0 ids are orphaned, and 0 ids in the index are missing from the lanes. 152 tasks are defined and no task id is referenced without being defined. Eight cross-reference mismatches were fixed (section 2). L01-01 and X1-13 are umbrella findings over a task range (T-320..T-326, closed by T-325); that is intended. |
| 3 | Conflicting lane recommendations are resolved | Compared the target paths in the lanes with the plan tree and section 2.6 | C1-C36 cover the main splits. Three divergences had no row; C37-C39 were added (`tui/settings_store.rs`, `scene_profile_editor.rs`, `tui/frame_scheduler.rs`). Other leftovers (`ipc/socket_path/location.rs`, `obs/handshake.rs`, `server/obs_link/*`, `src/client/requests.rs`, `ipc/protocol_tests.rs`) are already decided by C3, C32, C10, T-413 and section 7. |
| 4 | Ordering respects dependencies and keeps the build green | Script: parsed every `Depends:`, checked for later-wave dependencies and cycles; then a manual pass for hidden coupling | No dependency cycle, no dependency on a later wave. Five build-green gaps were found and fixed (section 2, items B1-B5). |
| 5 | No task breaks a CLAUDE.md rule | Manual pass over all 152 tasks | No task makes the CLI or TUI connect to OBS or auto-start the daemon. Every contract-changing task is marked `Contract: yes` with its change set. Gaps fixed: T-604 could have invented a new public error code; T-607 and T-613 did not say their new messages go through `t!`; T-017's fake IPC daemon could keep hand-written reply JSON. Sleep-based readiness is forbidden in T-003 and T-006. |
| 6 | Each task has a verification that can run | Grepped every `Verify:` line | All 152 tasks have a `Verify:` line, and all but T-414 (docs only) include gate G. 15 commands passed two or more positional filters to `cargo test --lib`, which cargo rejects ("unexpected argument"). They were rewritten as `cargo test --lib -- a b`. `cargo bench broadcast_fanout` / `tui_render` would treat the name as a criterion filter, so they became `--bench <name>`. Manual-only checks remain (T-515 panic restore, T-602 TTY echo, T-608 `systemd-analyze verify`). |
| 7 | Spot-check high/critical findings against code | Read the cited code at `89a1e92` | 10 of 10 accurate (section 3). |

## 2. Changes made to 00-PLAN.md

Index and cross-references:
1. T-002 `Findings` += X1-22. T-303 += X2-18. T-353 += X2-22. T-305 += L05-23. T-314 += L05-23.
2. Index row X1-07 += T-009. Reverse index: T-009 += X1-07; T-325 += X1-13.

Build-green fixes:
- **B1. Ratchet re-keying.** Every W3 pure move renames files that carry `KNOWN_VIOLATIONS` rows, or makes a scoped rule live on a new path (R15 at T-320, R17 at T-340/T-341, R19 at T-305, R20 at T-309/T-311). The plan's policy "a PR that adds a violation is rejected" would have failed the first `git mv`. Section 3.2 now defines re-keying (same commit, original fixing task id, listed in the PR), and the Wave 3 rules point to it.
- **B2. Live rule scopes.** R15 and R17 named only target directories, so they were inert on `tui/model.rs` and `widgets/chrome.rs`. Yet section 3.2 expected R15 rows from `src/tui/model.rs`. The scopes now include current and target paths. "Add Rxx" in a task now means "confirm the row is live".
- **B3. Missing expected rows.** Rows verified in code were added to section 3.2: R11 `service/{installer,systemd_user_service}.rs -> domain::{errors,result}`, which blocked Checkpoint W2 as written, with a preferred scanner alias until T-401/T-415; R20 `server/{state_store,obs_event_adapter}.rs -> obs::client::ObsEvent` (T-312); R20 top-level supervisor files -> `obs::client` (T-309). Also clarified that `model -> completion` is allowed and only the `completion -> model` edge is a cycle. The Checkpoint W2 and W3 wording and T-401 were adjusted to match.
- **B4. Shared test support and `-D warnings`.** T-003 includes `tests/support/mod.rs` in every target. Unused helpers would fail `clippy -D warnings`. Added `#[allow(dead_code)]` on the include, as the current inline blocks have. T-001 must delete `tests/architecture_boundaries.rs` in the same commit that adds `tests/architecture_boundaries/main.rs` (duplicate target name).
- **B5. Wrong ratchet row in T-321.** Step 6 deleted all R18 rows, but the `actions -> render::half_page` row belongs to T-330. Fixed. Verified that no `render <-> actions` or `input <-> mouse` cycle remains once T-321 lands.

Ordering and scope:
- Section 0 items 6-7: Checkpoint W3 is an implicit dependency of all W4-W8 tasks, because their `Files:` lines use post-W3 paths (for example T-408 names `cli/proxy/transport.rs` but depends only on T-301/302/305). Also the rule for multiple test filters.
- T-017 now depends on T-008, so the fake IPC daemon loads the golden fixtures. W0 track line updated.
- T-315 and T-316 got scheduling notes (land early in W3; never alongside 3B/3D, because they edit `command_executor.rs` and `tui/model.rs`). T-316 has a fallback if `ipc/protocol/limits.rs` does not exist yet.
- T-316 / T-012 / T-509: keep and pin the empty-scene-list fallback (`hidden.len()`), which both the daemon (`command_executor.rs:966-968`) and the TUI (`model.rs:1405-1407`) have. The plan's `count_scenes_hidden(scenes, hidden)` signature would have silently returned 0.
- Logic steps inside W3 move tasks now get their own commit, test first: T-312 `ObsEvent::Other` removal (4 match arms and 3 tests listed by line), T-314 steps 2 and 4, T-325 step 3, T-303 L04-10, T-332 L02-17 (rule 5.1).
- T-604 reuses existing `PublicErrorCode`s. A new code turns the task into a W8 one-unit change. T-607 and T-613 messages go through `t!` and reuse existing classifications.
- T-017 size check for `tests/cli_integration.rs` (877 lines) and `tests/obs_client_integration.rs` (613), which had no split task.
- Section 2.6: C37-C39 added. `README.md` mentions them and links this file.

Not changed: task count (152), wave structure, every target path in section 2.3, all C1-C36 decisions.

## 3. Spot-check of high-severity findings (all at `89a1e92`)

| Finding | Code checked | Verdict |
|---|---|---|
| L05-01 / X3-01 / X4-01 reconnect leak | `obs_supervisor.rs:276-307` spawns the poller, refresh worker and pump with no handle; `serve` (186-225) only clears `obs_handle`; `run` continues on `ReconnectRequested` (77); `stats_poller.rs:49-89` breaks only on a request error | Accurate. The plan's fix (`ConnectionScope` JoinSet + `AbortHandle`) matches. |
| L04-06 / X2-01 accept error exits 0 | `unix_server.rs:89-112`: `Err(e) => { error!; break; }`, `run` returns `()`; `daemon.rs:121-134` returns 0; unit has `Restart=on-failure` (`systemd_user_service.rs:33`) | Accurate. Note `daemon.rs:128-132` deliberately keeps exit 0 for an incomplete tidy-up. T-102 must change only the accept-error path. |
| L05-02 lanes never reaped | `command_lanes.rs:93-99` spawns into a JoinSet and never joins | Accurate. tokio 1.52.3 in Cargo.lock has `JoinSet::try_join_next`. |
| L06-01 row numbers | `aliases.rs:154-156` `entries.get(index - 1)`; `state_store.rs:145-153` builds entries from all scenes; `widgets/scenes.rs:27-30` numbers `model.scenes()`, which is the visible cache (`model.rs:871`) | Accurate. |
| L03-01 `parse_hex` panic | `theme.rs:232-241` checks the byte length, then slices `&s[0..2]` | Accurate for `"aébcd"`. `"#ééé"` lands on char boundaries and returns `None` without a panic; keep it as a test, but it is not a panic case. |
| X4-04 shutdown not propagated | `unix_server.rs:98` `tokio::spawn(run_session(..))` with no shutdown receiver; `daemon.rs:127,188` drains lanes, which wait for sessions to drop their senders | Accurate. |
| X1-11 / L01-05 hidden-count divergence | `command_executor.rs:965-976` counts scenes; `model.rs:1404-1416` counts entries | Accurate (empty-list fallback noted above). |
| L05-08 dump does not re-project | `command_executor.rs:431-450` swaps the config with no `merge_config`; the other edit paths call it (532, 814) | Accurate. |
| L02-02 inline daemon awaits | `tui/app.rs:367,415` awaits `handle_action` inside the loop; `IPC_RESPONSE_TIMEOUT` is 30 s (`unix_client.rs:127`) | Accurate. |
| X1-01 top-level cycle | `unix_server.rs:20` -> server; `config/loader.rs:5` -> ipc; `localization.rs:41,189` -> config; `obs/connection.rs:3-4` -> config; `runtime/reconnect_policy.rs:5` -> config | Accurate. These are exactly the 5 back-edges. |

Plan line references also checked and found accurate: `schema.rs:1006` `loader_tests`, `router.rs:939+` `service_exec_validator_*`, `app.rs:436` `spawn_session_forwarder`, `command_executor.rs:867` `require_obs`, `:93-95` lock-order comment, `:984` and `model.rs:369` duplicate `same_scene_profile_name`, `render.rs:128` `half_page`, `command_args.rs:66` and `tui/daemon.rs:268` duplicate `MAX_HIDDEN_SCENES_PER_PROFILE`, and the only production raw-fs mutation outside the R22 allow-list (`runtime/logger.rs:128-131`, fixed by T-353).

## 4. Residual gaps

1. **Nothing was executed.** Gate G, the scanner and every `Verify:` command still have to be run by the implementers. The `KNOWN_VIOLATIONS` seed must come from a real scanner run (T-002 already says so). Section 3.2's table is a guide, not the list.
2. **Only 10 findings were spot-checked line by line.** The remaining 309 rely on the lane verifier. Lane line numbers drift after the first merged task; find items by name.
3. **Gated or PLAUSIBLE items stay gated:** L05-10 (T-710), L07-11 (T-608, `systemd-analyze`), L04-15 (T-703), L06-07 (T-709), X3-12, X3-16 and X3-21 (measure first).
4. **The R22 allow-list is open-ended** ("plus a listed allow-list"). T-002 must write it out explicitly. Today only `runtime/logger.rs` violates it in production code.
5. **Hot-file concurrency is a process rule, not a guard.** Rule 16 and the lane notes are the only protection for `tui/model*` and `server/command_executor*`/`commands*`.
6. **W8 needs owner decisions** (T-801..T-808, plus T-807's envelope-vs-exit-1 choice). Nothing in the plan can settle them.
7. **The scanner needs line numbers.** Accurate `line` values from `syn` outside a proc macro need `proc-macro2`'s `span-locations` feature in dev-dependencies. Otherwise use the item-name fallback the plan already allows.
8. **`unsafe` budget.** T-407 (flock), T-607 (flock) and T-602 (termios) add `libc` calls. T-520 enables `unsafe_code = "deny"` last; each of these needs `#[allow(unsafe_code)]` plus a SAFETY comment, or a safe wrapper in `support::process` / `support::fs`.

## 5. What an implementer must double-check

- Before T-002: choose the error-kernel alias, or seed the R11 rows, and write the decision in the PR.
- At every W3 `git mv`: re-key the ratchet rows in the same commit, and run `cargo test --test architecture_boundaries` before pushing.
- T-012 / T-316 / T-509: the empty-scene-list fallback is pinned and survives.
- T-102: change only the accept-error exit path. The "incomplete shutdown still exits 0" policy (`daemon.rs:128-132`) stays.
- T-106: include a real char-boundary panic input (`"aébcd"`); `"#ééé"` does not panic.
- T-207 (`git mv` reconnect_policy without a shim) and T-404 (no `domain::parser` shim): `tests/` imports neither path today (verified), but grep again at the time of the move.
- T-403 has no `obs::state` shim: `tests/tui_widget_rendering.rs` imports `obsctl_rs::obs::state` at 5 sites, and they must change in the same commit.
- T-415 visibility narrowing: `tests/` imports `obsctl_rs::{config, domain, ipc, obs, server, tui}`. Only modules absent from that list (`cli`, `localization`, `runtime`, `service`, `support`) can become `pub(crate)` without migrating tests.
- Any task that adds a user-visible string: key in `locales/en.yml` **and** `contrib/locales/uk.yml`; log text on the `logs` topic is user-visible.
