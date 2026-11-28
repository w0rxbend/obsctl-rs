# Lane X3 — Performance (hot paths)

- **Lane:** X3-performance
- **Date:** 2026-11-28
- **Repo:** `/home/worxbend/Projects/obsctl-rs` at `89a1e92` (v0.9.1), branch `main`, clean tree
- **Scope:** state broadcast fan-out, snapshot cloning and serialization, IPC codec and session writer, TUI redraw loop and per-frame allocation, stats poller, log relay, OBS reconnect loop, per-connection task lifecycle.
- **Role of this document:** verified lane report. A reviewer produced 24 raw findings. A verifier re-opened every cited line range in `src/` and confirmed, adjusted or refuted each one. Nothing here was edited in code, and no cargo command was run (lane rule).

## Skills applied

| Skill | Applied as | Not applicable |
|---|---|---|
| `performance-engineering` | Measure first. Load, soak and stress test types. SLOs set at the measured baseline. Basis for X3-23 and the verification steps of every finding. | k6, Locust, py-spy, clinic.js (HTTP/Python/Node tools). Replaced by in-process soak tests against `tests/support/fake_obs_server.rs`, criterion, tokio runtime metrics, `/proc/self/statm`. |
| `performance-optimization` | MEASURE → IDENTIFY → FIX → VERIFY → GUARD loop. Anti-patterns used: sequential independent awaits (X3-19), over-fetching (X3-14), per-frame recomputation (X3-09), unbounded collections (X3-03, X3-20). | Core Web Vitals, bundle size, SQL/N+1. |
| `rust-systems-contracts` | Ownership first: fix who owns tasks and clones before adding locks or clones (X3-01, X3-04, X3-13, X3-14). Public contracts (exit codes, wire limit, config validation) change as one unit (X3-02, X3-11, X3-17). | No `unsafe` and no allocator work in scope. |
| `rust-linux-apps` (Ratatui part) | No blocking work on the UI loop, bounded async work, terminal lifecycle (X3-07, X3-08, X3-15, X3-16). Confirms `TerminalGuard` and the socket liveness logic as strengths. | GTK/Relm4, D-Bus, keyring. |
| `refactoring-guru` | Smell naming and the move-only split of `server/state_store.rs` (X3-22). | — |
| `code-simplification` | Change detection reuse (`set_if_changed`) in X3-05 and X3-18. | — |

Other skills named in the user request (frontend-*, security-*, architecture-review, workflow-authoring) belong to other lanes. `architecture-review` needs the Ontoly CLI, which is absent.

---

## 1. Summary

Severity counts after verification: **high 2, medium 11, low 11** (24 findings: 17 confirmed, 7 adjusted, 0 refuted; X3-21 kept as a deferred low).

1. **High — X3-01.** `obsctl reconnect` leaks the whole previous OBS connection. The stats poller and refresh worker keep `ObsClient` clones alive, so the old WebSocket and event pump never stop. After K reconnects every OBS event is applied, broadcast and logged K+1 times.
2. **High — X3-02.** Any `accept()` error (EMFILE under fd pressure) breaks the IPC accept loop. The daemon then shuts down with exit 0, and `Restart=on-failure` does not restart it.
3. **Medium — X3-04.** Each state change serializes the full `ObsSnapshot` into a `serde_json::Value` under the write lock. Each subscriber then deep-clones that tree (broadcast `recv`) and re-encodes it. Cost is O(subscribers x snapshot size) per event.
4. **Medium — X3-05, X3-06, X3-07.** One OBS `InputVolumeChanged` becomes 3 frames per client (state + events + logs), is always reported as changed, pushes a sparkline sample (corrupting CPU/FPS history), and forces 3 TUI redraws.
5. **Medium — X3-08.** The TUI loop awaits daemon round-trips (up to 30 s) and a synchronous fsync inline. Input and redraw freeze, and daemon-side broadcast receivers lag and drop frames.
6. **Medium — X3-10, X3-11.** The initial state push is sent from a spawned task and can land after a newer live broadcast (stale dashboard). A snapshot over 64 KiB is silently dropped, both live and as initial state.
7. **Medium — X3-03, X3-09.** `ExecutorLanes` never reaps finished lane tasks (grows per command). The log pane highlighter is O(chars x resources) per visible line per frame with a String per char.
8. **Medium — X3-22, X3-23.** `server/state_store.rs` holds five concerns (697 production lines). There is no bench, soak or load harness, so none of the perf claims can be measured or guarded.
9. **Low (11).** Needless clones (X3-13, X3-14), blocking config fsync on workers (X3-15), unused `tracing-appender` and a blocking file log writer (X3-16), reconnect busy-spin on zero delays or a closed channel (X3-17), unconditional connect/disconnect broadcasts (X3-18), sequential independent OBS requests (X3-19), O(n) TUI queues and an unpruned meter map (X3-20), double decode on clients (X3-21), connection-per-command in the TUI (X3-24), shared events ring for meters and discrete events (X3-12).

---

## 2. Prior refactor assessment

Checked with `git show --stat` on c516762, 5ba49a8, b011b90, 96a1236, d10cb6f, 2e30b98, and `git log --diff-filter=A` on the hot-path files.

1. **b011b90** created `src/server/stats_poller.rs` (173 lines), `src/server/snapshot_refresh.rs` (409) and `src/server/command_args.rs` (352). The poller and refresher are cohesive. But `spawn_stats_poller` returns `()` and `spawn_refresh_worker` returns only a `Sender`. No type owns the per-connection tasks. The split moved code but did not model lifecycle, which is why X3-01 survives.
2. **96a1236** gave `StateStore` one write path: `commit()`, the generation fence, `PolledMetrics`. Real improvement. The file still mixes five concerns (X3-22), and publishing (serialize to `Value` under the lock) has no seam apart from event folding, so X3-04 has nothing to hide behind.
3. **c516762 / 5ba49a8** extracted `server/log_relay.rs` (`ServerLog`) and `obs/event_decoder.rs`. Duplicate log calls are gone. Every OBS event still fans out to three topics with no coalescing (X3-05).
4. **2980e62** (not in the baseline list) added per-connection command lanes (`server/command_lanes.rs`). Good isolation, but finished lanes are never reaped (X3-03).
5. **d10cb6f** split the TUI loop into deciding (`actions.rs`), sending (`daemon.rs`) and drawing (`render.rs`). Deciding is now sync and testable. Sending is still awaited inline inside `select!` (`DaemonWork::run`), so the split is logical, not temporal (X3-08). The single `Flow` redraw rule is a good base for frame coalescing (X3-07).
6. **2e30b98, 64156bb, 1d71ff0** did not touch hot-path costs. The log highlighter stays allocation-heavy (X3-09).

Already done, so not re-proposed: per-connection lanes, `join_all` over per-input fetches, capacity-1 coalescing refresh channel with a `Weak` self-sender, no redraw for meter events, cached visible scenes and resource index in the TUI model, oversized-response fallback, cancellation-safe `FrameReader`.

---

## 3. Proposed module split for this scope

Dependency direction stays: `tui → ipc ← server`, `server → obs`, `ipc` never imports `obs::*` (guard), `domain` stays pure. The model god-file (`tui/model.rs`) and protocol god-file (`ipc/protocol.rs`) are other lanes' work; this lane only touches the parts that sit on hot paths.

### Before

```text
src/ipc/
  session.rs            BroadcastHub + BROADCAST_CAPACITY + CommandDispatch + CommandLanes + SessionSubscriptions
  unix_server.rs        accept loop + run_session + SessionWriter(String) + handlers + spawned state-init
  codec.rs              encode/decode/FrameReader
src/server/
  obs_supervisor.rs     connect/serve/backoff; spawns poller/refresher/pump with no handles
  stats_poller.rs       spawn_stats_poller -> ()
  snapshot_refresh.rs   SnapshotRefresher + spawn_refresh_worker -> Sender + spawn_event_pump -> ()
  command_lanes.rs      ExecutorLanes (JoinSet never reaped)
  state_store.rs        1478 lines: projection + StateStore + PolledMetrics + event fold + refresh DTOs + tests
src/tui/
  app.rs                run_loop (redraw per message, inline daemon awaits)
  actions.rs            DaemonWork::run mutates model while awaiting IPC
  widgets/logs.rs       render + ResourceIndex + highlighter
  model.rs              imports widgets::logs::ResourceIndex (model -> widget inversion)
```

### After

```text
src/ipc/
  broadcast.rs          NEW  BroadcastHub, BROADCAST_CAPACITY, BroadcastFrame (encode once), optional meters channel
  session.rs            KEEP CommandDispatch, CommandLanes, SessionSubscriptions, SessionReceivers (lazy per topic);
                             `pub use crate::ipc::broadcast::{BroadcastHub, BROADCAST_CAPACITY};`
  unix_server.rs        SHRINK accept loop with transient-error classification; SessionWriter(Arc<str>);
                             inline state-init await. Later: unix_server/{accept.rs, session.rs} once prod code > ~400 lines
  codec.rs              KEEP
src/server/
  connection_tasks.rs   NEW  ConnectionTasks(Vec<JoinHandle<()>>), abort on Drop
  obs_supervisor.rs     KEEP ConnectedSession gains `tasks`; backoff select matches Some(())
  stats_poller.rs       KEEP returns JoinHandle; join! of the 3 requests
  snapshot_refresh.rs   KEEP spawn_* return JoinHandles; pump moves the event; join! in refresh_once
                             (later candidate: server/event_pump.rs for spawn_event_pump)
  command_lanes.rs      KEEP reap finished lanes in open_lane
  state_store/          NEW dir (move-only, X3-22)
    mod.rs              StateStore: RwLock, generation, commit, broadcast, read(|s|) projection; pub use of moved items
    projection.rs       ConfigProjection, apply_scene_config, apply_audio_config, alias_entries
    metrics.rs          PolledMetrics
    event_fold.rs       apply_to_snapshot, mutate_snapshot, set_if_changed, 5 per-event handlers
    refresh_model.rs    ObsVersions, Listing, RawInputState, OutputFlags, RefreshedObsState, build_snapshot
src/config/writer.rs    ADD write_atomic_async (spawn_blocking)
src/runtime/logger.rs   non_blocking file writer + returned guard, OR drop tracing-appender
src/tui/
  frame_scheduler.rs    NEW  dirty flag + min frame interval
  daemon_worker.rs      NEW  sequential background executor for DaemonWork; reuses one IpcClient
  log_highlight.rs      NEW  ResourceIndex, highlight_message, keyword table, first-byte buckets, span merging
  widgets/logs.rs       SHRINK layout + line composition only
  model.rs              perf edits only (metric sample guard, meter pruning); import ResourceIndex from tui::log_highlight
benches/broadcast_fanout.rs, benches/tui_render.rs   NEW (criterion)
tests/soak_daemon.rs                                 NEW, every test #[ignore]
tests/support/fake_obs_server.rs                     ADD active_connections(), with_scenes(n), with_inputs(n)
```

### Responsibility per new or changed file

| File | Responsibility |
|---|---|
| `src/ipc/broadcast.rs` | Topic fan-out. Owns channel capacity and the encoded frame. Knows only `ipc::protocol` types. |
| `src/server/connection_tasks.rs` | Lifetime of the tasks bound to one OBS connection. Drop = abort all. |
| `src/server/state_store/mod.rs` | The only owner of the snapshot lock, the generation fence and publishing. |
| `src/server/state_store/event_fold.rs` | Pure `&mut ObsSnapshot` folding of `ObsEvent`. No locks, no hub. |
| `src/server/state_store/projection.rs` | Config → snapshot metadata (aliases, shortcuts, groups). |
| `src/server/state_store/refresh_model.rs` | DTOs of one full OBS refresh and `build_snapshot`. |
| `src/server/state_store/metrics.rs` | Poller-owned fields carried across refreshes. |
| `src/tui/frame_scheduler.rs` | Decide when to draw. No model knowledge. |
| `src/tui/daemon_worker.rs` | Run daemon IO off the UI loop, in submission order. Returns outcomes; never touches `TuiModel`. |
| `src/tui/log_highlight.rs` | Text → styled spans for log lines; the resource index. No widget/layout code. |

### Move table

| Item | From | To |
|---|---|---|
| `BroadcastHub`, `impl Default`, `BROADCAST_CAPACITY` | `src/ipc/session.rs:8-77` | `src/ipc/broadcast.rs` (re-export from `session.rs`) |
| `ConfigProjection` + impl | `src/server/state_store.rs:28-80` | `src/server/state_store/projection.rs` |
| `apply_scene_config`, `apply_audio_config` | `src/server/state_store.rs:396-425` | `src/server/state_store/projection.rs` |
| `alias_entries` | `src/server/state_store.rs:684-695` | `src/server/state_store/projection.rs` |
| `PolledMetrics` + impl | `src/server/state_store.rs:341-394` | `src/server/state_store/metrics.rs` |
| `apply_to_snapshot`, `set_if_changed`, `mutate_snapshot`, `program_scene_changed`, `input_created`, `input_removed`, `input_mute_changed`, `input_volume_changed` | `src/server/state_store.rs:427-553` | `src/server/state_store/event_fold.rs` |
| `ObsVersions`, `Listing`, `RawInputState`, `OutputFlags`, `RefreshedObsState`, `build_snapshot` | `src/server/state_store.rs:555-682` | `src/server/state_store/refresh_model.rs` |
| `StateStore` + impl | `src/server/state_store.rs:82-339` | `src/server/state_store/mod.rs` |
| `ResourceIndex`, `ResourceKind`, `highlight_message`, `resource_matches`, `exact_resource_kind`, `KEYWORDS`, token helpers | `src/tui/widgets/logs.rs:~110-283` | `src/tui/log_highlight.rs` |
| `spawn_*` return types | `stats_poller.rs:49`, `snapshot_refresh.rs:145,180` | same files, return `JoinHandle<()>` |
| `DaemonWork::run` IO part | `src/tui/actions.rs:126-190` | `src/tui/daemon_worker.rs` (`perform`) + `actions.rs` (`apply`) |

### Migration order

1. X3-23 (harness, spans, fake OBS counters) — measure first.
2. X3-01, X3-02, X3-03 — leaks and availability, deterministic tests.
3. X3-22 — move-only split of `state_store`.
4. X3-04 (broadcast frame) → X3-10 (lazy receivers, inline state-init) → X3-12 (meters channel, only if measured).
5. X3-05, X3-06, X3-07 — event amplification and redraw.
6. X3-08 → X3-24 — TUI daemon worker, then connection reuse.
7. X3-09 — log highlighter.
8. Remaining lows in any order: X3-13, X3-14, X3-15, X3-16, X3-17, X3-18, X3-19, X3-20, X3-21.
9. After step 4, extend `tests/architecture_boundaries.rs`: `src/ipc/broadcast.rs` must not `use crate::server` or `crate::obs`. After step 7, add: `src/tui/model.rs` must not `use crate::tui::widgets`.

---

## 4. Findings

Ordered by severity. Every location was re-read by the verifier.

### X3-01 — Per-connection OBS tasks are never cancelled on `reconnect`

- **Severity:** high · **Category:** concurrency / resource leak
- **Smell:** hidden lifecycle; Inappropriate Intimacy (spawned tasks own `ObsClient` clones with no owner)
- **Locations:** `src/server/obs_supervisor.rs:191-224` (`serve`), `src/server/obs_supervisor.rs:276-307` (`attempt_connect`), `src/server/obs_supervisor.rs:330-348` (`wait_for_disconnect`), `src/server/obs_supervisor.rs:77` (`ReconnectRequested => continue`), `src/server/stats_poller.rs:49-89`, `src/server/snapshot_refresh.rs:145-205`, `src/obs/client.rs:302-360` (`run_client_task`)
- **Evidence:**
  - `attempt_connect` runs `spawn_stats_poller(client.clone(), ..)`, `spawn_refresh_worker(self.snapshot_refresher(&client, ..), ..)` and `spawn_event_pump(..)`. All bare `tokio::spawn`, no `JoinHandle` kept.
  - `serve` on `ReconnectRequested` only does `*self.obs_handle.lock().await = None;` (line 216).
  - `run_client_task` exits only when `req_rx.recv()` returns `None` (every `ObsClient` sender dropped) or the WebSocket stream ends.
  - The poller loop breaks only when `client.request(get_stats())` fails (stats_poller.rs:58-62). The `SnapshotRefresher` holds another clone. So the old socket stays up, the old pump keeps calling `state.apply_event` / `hub.publish_obs_event` / `log_obs_event`, and the old poller keeps calling `update_stats` every 2 s.
  - `tests/obs_client_integration.rs:380` covers client-level reconnect races, not supervisor reconnect. No test sends `reconnect_obs` with a live fake OBS.
- **Impact:** after K reconnects: K+1 OBS sockets, every OBS event applied, published and logged K+1 times, K+1 stats broadcasts per 2 s. If the host changed between reconnects, the stale OBS keeps writing into the snapshot.
- **Recommendation:**
  1. Add `src/server/connection_tasks.rs`: `pub(crate) struct ConnectionTasks(Vec<tokio::task::JoinHandle<()>>)` with `push(&mut self, h)` and `impl Drop` that calls `abort()` on each.
  2. `spawn_stats_poller` → returns `JoinHandle<()>`. `spawn_refresh_worker` → returns `(mpsc::Sender<()>, JoinHandle<()>)`. `spawn_event_pump` → returns `JoinHandle<()>`. Bodies unchanged.
  3. Add `tasks: ConnectionTasks` to `ConnectedSession` (obs_supervisor.rs:467-476); fill it in `attempt_connect`.
  4. In `serve`, destructure `tasks` and drop it right after `*self.obs_handle.lock().await = None;`. That releases every `ObsClient` clone; `run_client_task` sees `req_rx` closed and exits; the socket closes.
  5. `ObsDisconnected` path: unchanged (abort of finished tasks is a no-op).
  6. Fake OBS: add `Arc<AtomicUsize>` live-connection counter in `handle_connection` (inc on entry, dec on exit), exposed as `FakeObsHandle::active_connections()`.
  7. Regression test in `tests/server_integration.rs`: connect, send `reconnect_obs` 5 times, wait for a state frame with `connected: true` (use readiness handles, no sleeps), assert `active_connections() == 1`, then `emit_event("CurrentProgramSceneChanged")` and assert exactly one events frame and one log frame arrive.
- **Technique:** Introduce Parameter Object (`ConnectionTasks`), Change return type to expose ownership.
- **Target paths:** `src/server/connection_tasks.rs`, `src/server/obs_supervisor.rs`, `src/server/stats_poller.rs`, `src/server/snapshot_refresh.rs`, `tests/support/fake_obs_server.rs`, `tests/server_integration.rs`
- **Effort:** M · **Risk:** an in-flight `apply_full_refresh` is aborted; acceptable, the next connection publishes a fresh snapshot. Clear `obs_handle` before dropping tasks so commands do not race onto the dying client.
- **Depends on:** none (X3-23 fake-OBS counter can be done inside this change).
- **Verification:** `cargo test --test server_integration`; `cargo test --lib server::`; `cargo test --test obs_client_integration`. Manual: `ss -xnp | grep obsctl` / `ss -tnp` shows one OBS connection after repeated `obsctl reconnect`.
- **Flagged by:** rust-systems-contracts, performance-engineering
- **Verifier:** CONFIRMED. Every cited path re-read; no explicit close of the old client exists anywhere (`grep "fn close\|impl Drop" src/obs src/server` finds only `ClientGuard`).

### X3-02 — Any `accept()` error ends the IPC accept loop and the daemon exits 0

- **Severity:** high · **Category:** error handling / availability
- **Smell:** transient error turned into a terminal state
- **Locations:** `src/ipc/unix_server.rs:89-113` (`IpcServer::run`, `break` at 101-102), `src/server/daemon.rs:119-134`, `src/service/systemd_user_service.rs:33`
- **Evidence:** `Err(e) => { error!("IPC accept error: {e}"); break; }`. `run_daemon` then logs "IPC accept loop stopped", drains, `shut_down(..)`, returns `0`. The comment at daemon.rs:127-130 says exit stays 0 because "the daemon was asked to stop" — not true on this path. Unit file: `Restart=on-failure`.
- **Impact:** an fd spike (many clients, or the X3-01 leak) or ECONNABORTED permanently stops the daemon, and systemd treats it as a clean stop.
- **Recommendation:**
  1. In `unix_server.rs` add `fn accept_error_is_transient(e: &std::io::Error) -> bool` matching `raw_os_error()` in `{EMFILE, ENFILE, ENOBUFS, ENOMEM, ECONNABORTED, EINTR}` via `libc`.
  2. Transient: `warn!`, then `tokio::select!` on `sleep(100ms)` and `shutdown.changed()`; `continue` (or return on shutdown).
  3. Other errors: keep `break`, but make `run` return `enum AcceptLoopEnd { Shutdown, Failed(std::io::Error) }`.
  4. In `run_daemon`, on `Failed`, still run `shut_down(..)` but return `ObsctlError::IpcConnectionFailed(..).exit_code()` (local classification; the variant exists at `src/domain/errors.rs:18`). Update the comment at daemon.rs:127-130. Check README "Exit Codes" (README.md:652) — the code already exists, so no new public code; document that a daemon accept failure exits with it.
  5. Optional: `tokio::sync::Semaphore` (e.g. 256) acquired before `tokio::spawn(run_session ..)`, permit moved into the session.
- **Technique:** Extract Function (`accept_error_is_transient`), Replace Error Code with explicit result enum.
- **Target paths:** `src/ipc/unix_server.rs`, `src/server/daemon.rs`, `README.md` (doc line only)
- **Effort:** S · **Risk:** backoff sleep must race shutdown. Exit-code doc must change in the same commit.
- **Depends on:** none
- **Verification:** unit test with `io::Error::from_raw_os_error(libc::EMFILE)`; `cargo test --lib ipc::unix_server`; optional ignored stress test in X3-23 (scenario e).
- **Flagged by:** rust-linux-apps, performance-engineering
- **Verifier:** CONFIRMED. Note added: the existing daemon comment contradicts this path and must be updated.

### X3-03 — `ExecutorLanes` keeps every finished lane task in its `JoinSet`

- **Severity:** medium · **Category:** performance / memory
- **Smell:** unbounded collection, missing reap
- **Locations:** `src/server/command_lanes.rs:40-100` (`open_lane` at 93-99, `drain` at 69-76)
- **Evidence:** `self.lock_tasks().spawn(async move { executor.serve(rx).await });` per accepted connection. The only `join_next` is in `drain()` at shutdown. Every CLI call and every TUI command opens a new connection (`src/tui/session.rs:31-34`).
- **Impact:** memory grows linearly with commands served over daemon uptime (hotkeys, stream deck).
- **Recommendation:**
  1. In `open_lane`, with the guard held, before `spawn`: `while let Some(res) = tasks.try_join_next() { if let Err(e) = res { warn!("A command lane ended abnormally: {e}"); } }`. Tokio is 1.52.3 in Cargo.lock; `JoinSet::try_join_next` is stable there (confirm on docs.rs before writing).
  2. Keep `drain()` unchanged.
  3. Add `#[cfg(test)] fn len(&self) -> usize`; test: open 100 lanes, drop senders, yield until tasks finish, open one more, assert `len()` is small.
- **Technique:** Inline reap.
- **Target paths:** `src/server/command_lanes.rs`
- **Effort:** S · **Risk:** low.
- **Depends on:** none
- **Verification:** `cargo test --lib server::command_lanes`; soak scenario (b) in X3-23.
- **Flagged by:** rust-systems-contracts
- **Verifier:** CONFIRMED.

### X3-04 — Snapshot serialized to `Value` under the write lock, then deep-cloned and re-encoded per subscriber

- **Severity:** medium · **Category:** performance
- **Smell:** Duplicate work per subscriber; Primitive Obsession (`ServerMessage::Event { data: Value }` as the broadcast unit)
- **Locations:** `src/server/state_store.rs:130-133` (`commit`), `:273-287` (`broadcast`), `:296-301` (`update_stats`), `src/ipc/session.rs:8-77` (`BroadcastHub` carries `ServerMessage`), `src/ipc/unix_server.rs:205-223` (`SessionWriter::send` → `encode_framed`), `:283-299` (`forward_broadcast`)
- **Evidence:** `broadcast` runs `serde_json::to_value(snapshot)` while the caller holds the `RwLockWriteGuard`. `broadcast::Receiver::recv` clones `T` per receiver (deep `Value` clone). Each session then calls `encode_framed(msg)` (`serde_json::to_string`) again plus the size check. Per change: 1 `to_value` + N clones + N encodes. Readers (`snapshot()`, `scene_aliases()`) wait during serialization. Same shape for events/logs.
- **Impact:** daemon CPU and allocation scale O(N x snapshot) per event; lock hold time grows with snapshot size.
- **Recommendation:** measure first (X3-23 `benches/broadcast_fanout.rs`, S ∈ {10,100,300} scenes, I ∈ {5,30}, N ∈ {1,10,50}). Then:
  1. Create `src/ipc/broadcast.rs`; move `BroadcastHub`, `impl Default`, `BROADCAST_CAPACITY` there; `pub use` them from `ipc::session` so existing imports compile.
  2. Add `pub struct BroadcastFrame { pub message: ServerMessage, encoded: Result<Arc<str>, usize> }` with `BroadcastFrame::new(msg)` calling `encode_framed` once (`Err(len)` = oversized).
  3. Channels carry `Arc<BroadcastFrame>`. `publish(topic, msg)` keeps its signature and wraps. `subscribe*` returns `broadcast::Receiver<Arc<BroadcastFrame>>`.
  4. `SessionWriter` channel becomes `mpsc::Sender<Arc<str>>`; responses use `Arc::from(String)`. `forward_broadcast` writes `frame.encoded` directly; oversized → `warn!` and drop (same as today's `send_oversized_fallback` for non-Response).
  5. Tests that `recv()` typed messages read `.message`.
  6. Optional, only if the bench shows > 50 µs at S=300: clone the snapshot under the lock, encode after release, and keep commit order with a separate `std::sync::Mutex<()>` publish sequencer.
- **Technique:** Introduce Parameter Object (`BroadcastFrame`), Extract Module (`ipc/broadcast.rs`), encode-once.
- **Target paths:** `src/ipc/broadcast.rs`, `src/ipc/session.rs`, `src/ipc/unix_server.rs`, `src/server/state_store.rs`, `benches/broadcast_fanout.rs`
- **Effort:** M · **Risk:** wire bytes must stay identical — add a test that `BroadcastFrame::new(msg).encoded == encode_framed(&msg)` for state/events/logs messages produced by the real `StateStore` + hub path (no hand-written fixtures, per CLAUDE.md). `ipc` must not import `obs::*`: `BroadcastFrame` only knows `ServerMessage`, so the guard holds.
- **Depends on:** X3-23 (bench); X3-22 recommended first.
- **Verification:** `cargo bench --bench broadcast_fanout` before/after; `cargo test --lib ipc:: server::state_store`; `cargo test --test server_integration --test ipc_integration --test tui_session`; `cargo test --test architecture_boundaries --test dependency_boundaries`.
- **Flagged by:** performance-optimization, performance-engineering, rust-systems-contracts
- **Verifier:** CONFIRMED. Line range for unix_server trimmed to the exact `send` and `forward_broadcast` bodies.

### X3-05 — One `InputVolumeChanged` = 3 frames per client, and the store always reports "changed"

- **Severity:** medium · **Category:** performance
- **Smell:** missing change detection (inconsistent with `set_if_changed` used by every other arm); fan-out amplification
- **Locations:** `src/server/state_store.rs:538-553`, `src/server/snapshot_refresh.rs:185-193`, `src/server/obs_event_adapter.rs:124-135`, `src/tui/model.rs:772-783`
- **Evidence:** `input.set_level_with_db(volume_mul, volume_db); true` — always `true` when the input exists. `set_level_with_db` (`src/obs/state.rs:184-188`) writes `volume_mul`, `volume_db`, `volume_percent`. The pump then logs, applies (full state broadcast) and publishes an events frame. TUI log ring is 200 entries, so a long fader drag evicts all history.
- **Impact:** ~3x frames per client per volume event, CPU spikes in daemon and TUI, log history lost.
- **Recommendation:**
  1. Behavior-preserving: `let changed = input.volume_mul != Some(volume_mul) || input.volume_db != Some(volume_db); if changed { input.set_level_with_db(volume_mul, volume_db); } changed`. Unit test next to existing `mutate_snapshot` tests: the same volume event twice bumps `generation()` once.
  2. Measure drag (X3-23 scenario a): 50 `InputVolumeChanged`/s for 10 s, count frames per topic.
  3. Product decision (ask the owner, not behavior-preserving): demote `InputVolumeChanged` log lines to debug or coalesce per input (trailing 250 ms) in the pump. If adopted, update README logs section.
- **Technique:** Consolidate Conditional (reuse change detection).
- **Target paths:** `src/server/state_store.rs` (or `state_store/event_fold.rs` after X3-22), `src/server/obs_event_adapter.rs`
- **Effort:** S · **Risk:** step 1 only suppresses byte-identical rebroadcasts. Step 3 changes the user-visible log stream.
- **Depends on:** X3-23 for step 2 only.
- **Verification:** `cargo test --lib server::state_store`; `cargo test --test server_integration` (assert snapshot content changed, not only that a broadcast arrived).
- **Flagged by:** performance-optimization, code-simplification
- **Verifier:** CONFIRMED.

### X3-06 — TUI sparklines sample on every state broadcast, not on every stats poll

- **Severity:** medium · **Category:** correctness + performance
- **Smell:** Temporal Coupling (model assumes broadcast cadence == poll cadence)
- **Locations:** `src/tui/model.rs:823-845` (`apply_snapshot` → `record_metric_sample`), `src/tui/model.rs:728-750` (`record_metric_sample`), `src/tui/series.rs:14-25`, `src/tui/event_applier.rs:19-31`
- **Evidence:** `apply_snapshot` ends with `self.record_metric_sample();` unconditionally. Every committed event broadcasts a full snapshot (`state_store.rs:130-133`). `RollingSeries::CAPACITY = 32` is documented as "at the two-second stats poll interval ... a little over a minute". A mute/scene/volume burst fills the series with duplicates.
- **Impact:** wrong sparkline history (visible bug), wasted per-event work.
- **Recommendation:**
  1. Before `self.set_snapshot(snapshot)` compute `let metrics_changed = self.snapshot.as_ref().map(|s| (s.stats, s.stream_bitrate_kbps)) != Some((snapshot.stats, snapshot.stream_bitrate_kbps));` and `let streaming_changed = self.streaming() != snapshot.streaming;` (`ObsStats` is `Copy + PartialEq`, `src/obs/state.rs:87`).
  2. Call `record_metric_sample()` only if `metrics_changed || streaming_changed` (keeps the `stream_frame_baseline` latch at model.rs:743-750 correct).
  3. Model tests: three snapshots differing only in `audio_inputs[0].muted` leave `cpu_history.samples().len()` unchanged; new stats add exactly one sample.
- **Technique:** Extract Function (`metrics_changed`), guard clause.
- **Target paths:** `src/tui/model.rs`
- **Effort:** S · **Risk:** an idle OBS whose stats repeat exactly adds no flat sample. Acceptable; a server-side poll marker would be a wire change, so do not add one.
- **Depends on:** none
- **Verification:** `cargo test --lib tui::model`; `cargo test --test tui_widget_rendering`.
- **Flagged by:** rust-linux-apps
- **Verifier:** ADJUSTED — line range for `apply_snapshot` starts at 823 (doc comment), and step 2 now names the exact streaming condition.

### X3-07 — TUI redraws once per IPC message, including ignored event variants

- **Severity:** medium · **Category:** TUI performance
- **Smell:** missing dirty tracking; wrong boolean for a no-op
- **Locations:** `src/tui/app.rs:310-385` (`run_loop`, IPC arm at 330-347, draw at 374-383), `src/tui/event_applier.rs:53-56`
- **Evidence:** `Some(Ok(msg)) => Flow::redraw_if(apply_server_message(&mut model, msg))`. `apply_server_message` returns `true` for every state and log message and for `Ok(_)` events it does not act on ("A variant this build knows about but does not act on here"). Each `true` → one `terminal.draw`, and `render()` rebuilds every widget.
- **Impact:** TUI CPU follows daemon event rate, not frame rate; input latency during bursts.
- **Recommendation:**
  1. `event_applier.rs`: `Ok(_) => { tracing::debug!(..); false }`. Update the doc comment above the function.
  2. Add `src/tui/frame_scheduler.rs`: `pub(super) struct FrameScheduler { dirty: bool, last_draw: Instant, min_interval: Duration }` with `mark()`, `should_draw(now) -> bool`, `drawn(now)`; `min_interval` = 16 ms.
  3. In `run_loop` IPC arm only: after the first message, drain `channels.ipc_rx.try_recv()` up to 256 per pass, OR the redraw flags, then one draw. `Flow::Quit` first; key events, `Event::Resize` and the ticker still draw immediately.
  4. Add `tracing::trace_span!("tui.draw")` around `draw`.
- **Technique:** Introduce Object (`FrameScheduler`), batch-drain.
- **Target paths:** `src/tui/app.rs`, `src/tui/event_applier.rs`, `src/tui/frame_scheduler.rs`
- **Effort:** S · **Risk:** keep one input → one frame.
- **Depends on:** none
- **Verification:** `cargo test --lib tui::app tui::event_applier`; `cargo test --test tui_session`; manual `perf stat -e task-clock` on the TUI during an OBS fader drag.
- **Flagged by:** rust-linux-apps, performance-optimization
- **Verifier:** CONFIRMED.

### X3-08 — TUI loop awaits daemon round-trips and a blocking fsync inline

- **Severity:** medium · **Category:** TUI responsiveness / backpressure
- **Smell:** blocking call on UI loop; side effects mixed into `DaemonWork::run` (Long Method with IO + model mutation)
- **Locations:** `src/tui/app.rs:357-366` (event arm), `src/tui/app.rs:392-427` (`handle_terminal_event` awaits `handle_action`), `src/tui/actions.rs:126-190` (`DaemonWork::run`), `src/tui/actions.rs:677-690` (`persist_theme_choice`), `src/ipc/unix_client.rs:118-142` (30 s timeout)
- **Evidence:** `match handle_action(action, model, ctx).await` inside the `select!` arm. `DaemonWork::run` awaits `send_command`, `dispatch_palette_command`, `TuiEventSession::connect`; `RetryConnect` and `PaletteSubmit` mutate `model` after the await. `persist_theme_choice` calls `loader::load_or_default` and `writer::write_atomic` (fsync at `src/support/fs.rs:429`) synchronously. During the wait: no ticks, no keys; `ipc_rx` (cap 64, app.rs:236) fills; the forwarder blocks; daemon session writer (cap 64, unix_server.rs:125) fills; the session loop blocks in `writer.send().await`; its broadcast receivers lag and drop frames (`warn!("{} broadcast lagged {n}")`).
- **Impact:** UI freeze for the duration of slow commands (dump-config: 2 OBS round-trips + write), and lost log/event frames.
- **Recommendation:**
  1. Add `src/tui/daemon_worker.rs`: task owning `socket_path` and `config_path`, receiving `DaemonWork` on `mpsc::channel(16)`, running jobs sequentially, sending `DaemonOutcome { Status(String), Quit, OpenSettings, Reconnected(TuiEventSession), RetryFailed(String) }` back on a bounded channel.
  2. Split `DaemonWork::run` into `async fn perform(self, paths) -> DaemonOutcome` (no `&mut TuiModel`) and `fn apply(outcome, model, ipc_tx) -> ActionOutcome` run on the loop. Move `model.connected_to_daemon = true`, `spawn_session_forwarder`, `model.open_theme_picker()` into `apply`.
  3. New `select!` arm in `run_loop` for `outcome_rx.recv()`.
  4. Wrap `persist_theme_choice` body in `tokio::task::spawn_blocking` (or use X3-15's `write_atomic_async`).
  5. Optional: `model.pending_daemon_jobs: usize` spinner. All new strings through `t!` and `locales/en.yml`.
- **Technique:** Move Function, Separate Query from Modifier (perform vs apply).
- **Target paths:** `src/tui/daemon_worker.rs`, `src/tui/actions.rs`, `src/tui/app.rs`
- **Effort:** M · **Risk:** single worker keeps per-TUI command order. Palette quit becomes one channel hop later. Tests calling `handle_action` directly move to `perform`/`apply`.
- **Depends on:** X3-07 (shared `run_loop` edits; do X3-07 first to avoid conflicts).
- **Verification:** `cargo test --lib tui::actions tui::app`; `cargo test --test tui_session`; new test with `PreparedResponse::gated` showing ticks still draw while a command is pending.
- **Flagged by:** rust-linux-apps
- **Verifier:** CONFIRMED. Line refs adjusted (`DaemonWork::run` starts at 126; ipc channel at app.rs:236).

### X3-09 — Log-pane highlighting is O(chars x resources) per visible line per frame

- **Severity:** medium · **Category:** TUI performance + boundary
- **Smell:** per-frame recomputation; Primitive Obsession (linear `Vec` scan as an index); dependency inversion (`model.rs:15` imports `widgets::logs::ResourceIndex`)
- **Locations:** `src/tui/widgets/logs.rs:20-58` (`render`), `:118-202` (`highlight_message`), `:218-260` (`ResourceIndex::from_snapshot`), `src/tui/model.rs:15`
- **Evidence:** for each byte position, `resources.entries().iter().find(|(name, _)| resource_matches(rest, name))` — linear scan. Each plain char becomes `Span::styled(ch.to_string(), ..)`. Recomputed for every visible line on every draw (ticker default 250 ms plus every IPC redraw). Side note: `dedup_by` after a length sort removes only adjacent case-insensitive duplicates, so `["Main","Cam1","main"]` keeps both `Main` and `main` (cosmetic: extra scan entry only).
- **Impact:** dominant render cost on large OBS setups, independent of whether anything changed.
- **Recommendation:** measure first with `benches/tui_render.rs` (TestBackend 160x50, 200 entries, R ∈ {20,400}). Then:
  1. Move `ResourceIndex`, `ResourceKind`, `highlight_message`, `resource_matches`, `exact_resource_kind`, `KEYWORDS` and token helpers to `src/tui/log_highlight.rs`; change `model.rs:15` to `use crate::tui::log_highlight::ResourceIndex`; `widgets/logs.rs` imports from there.
  2. Add a first-byte (ASCII lowercase) bucket `HashMap<u8, Vec<usize>>` in `ResourceIndex`; keep longest-first order per bucket.
  3. Merge runs of same-style plain chars into one span.
  4. Optional: per-entry cache of `Line<'static>` keyed by (index generation, theme id, `rich_ui`), invalidated when the index is rebuilt or the theme changes.
  5. Dedup with a lowercase `HashSet` before sorting; test with `["Main","Cam1","main"]`.
- **Technique:** Extract Module, Replace Linear Search with Index, memoization.
- **Target paths:** `src/tui/log_highlight.rs`, `src/tui/widgets/logs.rs`, `src/tui/model.rs`, `benches/tui_render.rs`
- **Effort:** M · **Risk:** buffer output must stay identical (span count may change). Run `tests/tui_widget_rendering.rs` before and after.
- **Depends on:** X3-23
- **Verification:** `cargo bench --bench tui_render`; `cargo test --test tui_widget_rendering`; `cargo test --lib tui::`; `cargo test --test architecture_boundaries`.
- **Flagged by:** performance-optimization, rust-linux-apps
- **Verifier:** CONFIRMED; dedup note downgraded to cosmetic.

### X3-10 — Initial-state push races live broadcasts; every session subscribes to all topics at accept

- **Severity:** medium · **Category:** concurrency
- **Smell:** Temporal Coupling; eager resource acquisition
- **Locations:** `src/ipc/unix_server.rs:116-194` (`run_session`, eager receivers at 138-140), `:390-422` (`dispatch_and_forward` spawns the reply wait), `:427-497` (`handle_subscribe`, `send_initial_state`)
- **Evidence:** `subs.insert(*topic)` enables `state_rx` immediately; `send_initial_state` dispatches `GetSnapshot` and writes from a spawned task. Sequence S2 read → S3 committed and forwarded by the loop → spawned task writes S2. `TuiModel::apply_snapshot` replaces unconditionally, so the client shows S2 until the next change. The stats poller commits every 2 s, so the window is real. Every one-shot command connection also holds three receivers it never reads.
- **Impact:** stale dashboard after subscribe/reconnect (rare, visible); per-connection receivers pin ring slots.
- **Recommendation:**
  1. Replace the three eager receivers with `SessionReceivers { state: Option<Receiver<_>>, events: .., logs: .. }`; create a receiver in `handle_subscribe` only for newly subscribed topics. Select arms use a helper `async fn recv_opt(rx: &mut Option<Receiver<T>>)` that pends forever on `None` (replaces the `if subs.contains(..)` guards).
  2. For state: create `state_rx` first, then dispatch `GetSnapshot` and await the reply inline in `handle_subscribe` (no spawn), write the Event through `writer`, then return. Buffered broadcasts after that are newer full snapshots in commit order.
  3. Dropped handler / unreachable executor: skip silently, as today. `STATE_INIT_REQUEST_ID` unchanged.
  4. Test in `tests/ipc_integration.rs`: a test `CommandLanes` that delays the `GetSnapshot` reply while the test publishes a newer state; assert the last state frame received is the newer one.
- **Technique:** Inline (remove spawn), Lazy Initialization, Introduce Parameter Object (`SessionReceivers`).
- **Target paths:** `src/ipc/unix_server.rs` (or `src/ipc/session.rs` for `SessionReceivers`), `tests/ipc_integration.rs`
- **Effort:** M · **Risk:** the session stops reading for one local round-trip during subscribe; subscribe-only sessions issue no other commands.
- **Depends on:** none strictly; do after X3-04 to avoid conflicting edits to receiver types.
- **Verification:** `cargo test --lib ipc::unix_server`; `cargo test --test ipc_integration --test tui_session --test server_integration` (initial-snapshot-first assertions).
- **Flagged by:** rust-systems-contracts
- **Verifier:** CONFIRMED. `depends_on` loosened from hard to ordering.

### X3-11 — Snapshot size cliff at `MAX_IPC_LINE_BYTES` (64 KiB) with no signal and no test

- **Severity:** medium · **Category:** scalability
- **Smell:** hidden capacity limit, untested boundary
- **Locations:** `src/ipc/protocol.rs:11`, `src/ipc/unix_server.rs:245-274` (`send_oversized_fallback`), `:471-497` (`send_initial_state`), `src/obs/state.rs:6-56`
- **Evidence:** live state frames over the limit hit `warn!("Dropping oversized IPC message ...")` and are dropped. For the initial state, `send_initial_state` rewraps the `GetSnapshot` Response into an `Event` **before** `writer.send`, so the oversized initial state is also dropped with the same warning (the Response fallback never applies). The client sees no error and keeps stale or empty state.
- **Impact:** large setups (roughly hundreds of scenes plus profiles; exact cliff unmeasured) silently lose all state updates.
- **Recommendation:**
  1. Ignored capacity test (X3-23 scenario d): fake OBS returns S ∈ {100,300,600} scenes with 40-char names; record whether a subscriber gets a state frame; write the measured cliff into the test doc comment.
  2. `debug!` the encoded size per state broadcast; one-time `warn!` via `ServerLog` (reaches the logs topic) when a state frame exceeds 75% of the limit. Message through `t!` if user-facing.
  3. Owner decision, as one unit (README IPC Protocol table, `protocol.rs` constant, both peers, integration tests): raise the limit (e.g. 1 MiB; `FrameReader` already caps incrementally) or keep it and document scene capacity.
- **Technique:** add boundary test + capacity metric.
- **Target paths:** `tests/soak_daemon.rs` or `tests/server_integration.rs`, `src/server/state_store.rs`, `src/ipc/protocol.rs`, `README.md`
- **Effort:** S · **Risk:** raising the limit is a wire-contract change.
- **Depends on:** X3-23
- **Verification:** `cargo test --test soak_daemon -- --ignored snapshot_capacity`; README check.
- **Flagged by:** performance-engineering
- **Verifier:** ADJUSTED — evidence corrected: the oversized initial state is dropped as an oversized Event, not logged as "malformed state-init response". Scene-count estimate marked unmeasured.

### X3-22 — `server/state_store.rs` mixes five responsibilities

- **Severity:** medium · **Category:** god file
- **Smell:** Large Class / Divergent Change (697 production lines, tests 697-1478)
- **Locations:** `src/server/state_store.rs:28-80` (ConfigProjection), `:82-339` (StateStore), `:341-394` (PolledMetrics), `:396-425` (apply_*_config), `:427-553` (event fold), `:555-682` (refresh DTOs + build_snapshot), `:684-695` (alias_entries)
- **Evidence:** X3-04 (publish), X3-05 (fold), X3-14 (read API) and X3-18 (connect/disconnect) each change a different concern in the same file. Tests for all five are interleaved in one ~780-line module.
- **Impact:** publish-path performance work risks touching folding logic; review noise.
- **Recommendation (move-only, before X3-04):**
  1. `git mv src/server/state_store.rs src/server/state_store/mod.rs`.
  2. `state_store/projection.rs`: `ConfigProjection`, `apply_scene_config`, `apply_audio_config`, `alias_entries`.
  3. `state_store/metrics.rs`: `PolledMetrics`.
  4. `state_store/event_fold.rs`: `apply_to_snapshot`, `set_if_changed`, `mutate_snapshot`, the 5 handlers. Pure `&mut ObsSnapshot` functions; they depend on `obs::client::ObsEvent`, so they stay in `server` (not `domain`, which must not import `obs::client`).
  5. `state_store/refresh_model.rs`: `ObsVersions`, `Listing`, `RawInputState`, `OutputFlags`, `RefreshedObsState`, `build_snapshot`.
  6. `mod.rs` keeps `StateStore` and `pub use`s every moved public item so `crate::server::state_store::{..}` imports in `snapshot_refresh.rs`, `obs_supervisor.rs`, `stats_poller.rs`, `command_executor.rs` and tests keep compiling. Private helpers become `pub(super)`.
  7. Move each test group next to its code (`#[cfg(test)] mod tests` per file).
- **Technique:** Extract Module x4, Move Function.
- **Target paths:** `src/server/state_store/{mod,projection,metrics,event_fold,refresh_model}.rs`
- **Effort:** M · **Risk:** visibility; unused-import warnings are errors under clippy.
- **Depends on:** none
- **Verification:** `cargo fmt --check`; `cargo clippy --all-targets --all-features -- -D warnings`; `cargo test --lib server::state_store`; `cargo test --test server_integration --test architecture_boundaries --test dependency_boundaries`.
- **Flagged by:** refactoring-guru
- **Verifier:** ADJUSTED — line ranges corrected against actual item starts (ConfigProjection at 28, StateStore 82, PolledMetrics 341, apply_scene_config 396, apply_to_snapshot 427, ObsVersions 557, alias_entries 684). Coordinate with any other lane that proposes the same split; this lane's split is the canonical move table for `state_store`.

### X3-23 — No performance measurement infrastructure

- **Severity:** medium · **Category:** test gap
- **Smell:** untested non-functional contract
- **Locations:** `Cargo.toml:39-45` (dev-deps, no criterion), no `benches/` directory, `tests/support/fake_obs_server.rs:33-175`, `tests/server_integration.rs:1-140`
- **Evidence:** `ls benches` → no such directory. Fake OBS has `emit_event`, `push_event`, `set_response`, `PreparedResponse::delayed/gated`, but no connection counter and no bulk fixtures. CLAUDE.md: no CI runs tests, so any perf gate is local and ignored.
- **Impact:** nothing above can be proven or protected from regression.
- **Recommendation:**
  1. Dev-dep `criterion = { version = "0.5", default-features = false }` (owner approval: new dependency); `[[bench]] name = "broadcast_fanout" harness = false`, `[[bench]] name = "tui_render" harness = false`. Use only public `obsctl_rs` items; `#[doc(hidden)] pub` builders only if required.
  2. Spans: `state.broadcast{topic,bytes}`, `ipc.session.forward{topic}`, `obs.refresh`, `tui.draw`, `tui.apply_message{topic}`.
  3. Fake OBS: `active_connections()` (shared with X3-01), `with_scenes(n)`, `with_inputs(n)`.
  4. `tests/soak_daemon.rs` (inline `mod support { .. }` like other files, every test `#[ignore]`): (a) fan-out N ∈ {1,10,50}, meters 20 Hz + volume 30 Hz for 60 s, count frames per topic, Lagged warnings (tracing test layer), p50/p95/p99 event-to-receipt latency; (b) 10k sequential `ping` connections, `Handle::current().metrics().num_alive_tasks()` back to baseline, RSS growth < 5 MiB from `/proc/self/statm`; (c) 50 `reconnect_obs`, `active_connections() == 1`; (d) S ∈ {100,300,600} capacity; (e) lowered `RLIMIT_NOFILE` in a child daemon via `assert_cmd`, daemon survives.
  5. Initial SLOs at measured baseline: event-to-subscriber p95 < 20 ms, p99 < 50 ms at N=10; zero Lagged on discrete events for keeping-up clients; zero task/RSS growth after churn; daemon idle CPU < 1%; TUI draws/s ≤ max(1000/refresh_ms, 60) during bursts.
  6. Document in CLAUDE.md Commands: `cargo test --test soak_daemon -- --ignored --nocapture`, `cargo bench`.
- **Technique:** add harness.
- **Target paths:** `benches/broadcast_fanout.rs`, `benches/tui_render.rs`, `tests/soak_daemon.rs`, `tests/support/fake_obs_server.rs`, `Cargo.toml`, `CLAUDE.md`
- **Effort:** L · **Risk:** timing sensitivity — assert only deterministic counts; report latencies. No sleep-based readiness.
- **Depends on:** none
- **Verification:** soak suite green locally with `--ignored`; normal `cargo test --all-targets --all-features` unaffected.
- **Flagged by:** performance-engineering, performance-optimization
- **Verifier:** CONFIRMED. Confirm `num_alive_tasks` is stable (not `tokio_unstable`) in tokio 1.52 before relying on it; fall back to the X3-03 `len()` accessor otherwise.

### X3-12 — Events topic shares one 64-slot ring between meters and discrete events

- **Severity:** low · **Category:** performance
- **Smell:** Divergent traffic classes on one channel
- **Locations:** `src/ipc/session.rs:8-42`, `src/obs/client.rs:26-28` (subscribes `ES_INPUT_VOLUME_METERS`), `src/obs/client.rs:52` (comment "~60 fps"), `src/server/snapshot_refresh.rs:185-193`, `src/ipc/unix_server.rs:293-296`
- **Evidence:** meters at tens of Hz fill `events_tx` (cap 64) in a few seconds; a paused subscriber gets `Lagged(n)` and loses discrete events (`StreamStateChanged`, mute) too.
- **Impact:** lossy discrete events for slow clients; history not recoverable from the state topic.
- **Recommendation:** 1. Measure Lagged count with one client paused 2 s (X3-23 a). 2. Only if non-zero: internal `meters_tx` (cap 8, latest-wins) in `BroadcastHub` via `publish_meters`, delivered to `Topic::Events` subscribers — same wire topic and payload, no contract change. Discrete events stay at 64 or go to 256. 3. Fix the comment at client.rs:52 after checking obs-websocket docs (documented interval is 50 ms).
- **Technique:** Split Channel behind the same interface.
- **Target paths:** `src/ipc/broadcast.rs`, `src/server/snapshot_refresh.rs`, `src/obs/client.rs` (comment)
- **Effort:** S · **Risk:** relative order of meter vs discrete frames becomes non-deterministic; check order-sensitive assertions in `tests/server_integration.rs`.
- **Depends on:** X3-04, X3-23
- **Verification:** `cargo test --lib ipc::`; `cargo test --test server_integration`; soak lag counter 0 for discrete events.
- **Flagged by:** performance-engineering
- **Verifier:** CONFIRMED (conditional on measurement).

### X3-13 — Event pump clones every OBS event before applying it

- **Severity:** low · **Category:** performance
- **Smell:** needless clone
- **Locations:** `src/server/snapshot_refresh.rs:185-193`, `src/server/state_store.rs:484-486`
- **Evidence:** `state.apply_event(event.clone()).await;` then `normalize_obs_event(&event)`. For `InputVolumeMeters` the store arm is `=> false`, so cloning the `Vec<(String, f32)>` and taking the write lock are pure waste.
- **Recommendation:** 1. `let refresh = needs_full_refresh(&event); log_obs_event(&hub, &event); let payload = normalize_obs_event(&event);` 2. `if !matches!(event, ObsEvent::InputVolumeMeters { .. }) { state.apply_event(event).await; }` (move). 3. `if let Some(p) = payload { hub.publish_obs_event(p) }`. Publication order log → state → event stays identical.
- **Technique:** reorder to move instead of clone.
- **Target paths:** `src/server/snapshot_refresh.rs`
- **Effort:** S · **Risk:** keep publish order.
- **Verification:** `cargo test --lib server::`; `cargo test --test server_integration`.
- **Flagged by:** rust-systems-contracts
- **Verifier:** CONFIRMED.

### X3-14 — Command handlers clone the whole `ObsSnapshot` to read one or two fields

- **Severity:** low · **Category:** performance
- **Smell:** Feature Envy / over-fetching
- **Locations:** `src/server/command_executor.rs:190-205` (`cmd_server_status`), `:210-219` (`cmd_obs_status`), `:221-228` (`cmd_get_snapshot`), `:262-272` (`cmd_set_named_selection`), `:562`, `:681` (`scenes_hidden_by(&self.state.snapshot().await, ..)`); pattern to copy: `src/server/state_store.rs:145-154` (`scene_aliases`)
- **Recommendation:** 1. `pub async fn read<R>(&self, f: impl FnOnce(&ObsSnapshot) -> R) -> R { f(&*self.inner.read().await) }` on `StateStore`. 2. Replace the sites, e.g. `self.state.read(|s| (s.connected, s.last_error.clone())).await`. 3. `cmd_get_snapshot`: `self.state.read(serde_json::to_value).await.map_err(..)` with the same error mapping. 4. Keep `snapshot()` for tests.
- **Technique:** Replace whole-object copy with projection.
- **Target paths:** `src/server/state_store.rs` (`mod.rs` after X3-22), `src/server/command_executor.rs`
- **Effort:** S · **Risk:** closure is sync, so no await under the guard.
- **Verification:** `cargo test --lib server::command_executor`; `cargo test --test server_integration --test cli_integration`.
- **Flagged by:** rust-systems-contracts
- **Verifier:** CONFIRMED.

### X3-15 — Config writes (fsync) run synchronously on tokio workers

- **Severity:** low · **Category:** performance
- **Smell:** blocking IO in async context
- **Locations:** `src/server/command_executor.rs:389-390` (`write_backup`, `write_atomic` in dump-config), `:519-521` (scene-profile edit), `src/support/fs.rs:429` (`sync_all`), `src/tui/actions.rs:677-690`
- **Recommendation:** 1. `pub async fn write_atomic_async(config: Config, path: PathBuf) -> Result<()>` in `src/config/writer.rs` via `spawn_blocking`; map `JoinError` to the same `ObsctlError` variant the sync path returns for IO failure. 2. Use at both executor sites (keep the `config_file` lock across the await) and in `persist_theme_choice`. 3. `tracing::debug_span!("config.write")`.
- **Technique:** Wrap blocking call.
- **Target paths:** `src/config/writer.rs`, `src/server/command_executor.rs`, `src/tui/actions.rs`
- **Effort:** S · **Risk:** error mapping must stay identical (exit codes).
- **Verification:** `cargo test --lib server::command_executor config::`; `cargo test --test cli_integration --test server_integration`.
- **Flagged by:** rust-linux-apps
- **Verifier:** CONFIRMED.

### X3-16 — Blocking file log writer; `tracing-appender` declared but unused

- **Severity:** low · **Category:** performance / dead dependency
- **Smell:** Dead Code (dependency); blocking writer
- **Locations:** `src/runtime/logger.rs:79-90` (`with_writer(std::sync::Mutex::new(file))`), `Cargo.toml:24`
- **Evidence:** `grep -rn tracing_appender src` → nothing. Each log event does a locked write syscall on the calling worker; at debug level `StateStore::broadcast` logs per commit.
- **Recommendation:** decide explicitly: (A) `let (writer, guard) = tracing_appender::non_blocking::NonBlockingBuilder::default().lossy(false).finish(file);` return the `WorkerGuard` from `init_server` and hold it in the server branch of `cli::router` for the daemon's lifetime; or (B) remove `tracing-appender` from Cargo.toml.
- **Technique:** Remove Dead Code / swap writer.
- **Target paths:** `src/runtime/logger.rs`, `src/cli/router.rs`, `Cargo.toml`
- **Effort:** S · **Risk:** guard must outlive logging or the log tail is lost.
- **Verification:** `cargo build`; `cargo test --lib runtime::logger`; manual SIGTERM then check the file tail.
- **Flagged by:** rust-linux-apps
- **Verifier:** ADJUSTED — Cargo.toml line is 24, not 25; logger range corrected.

### X3-17 — Reconnect loop can busy-spin

- **Severity:** low · **Category:** performance / robustness
- **Smell:** pattern mismatch between sibling `select!`s; missing guard
- **Locations:** `src/server/obs_supervisor.rs:249-252` (`_ = self.reconnect_rx.recv()`), `:344` (correct `Some(()) = ..`), `src/runtime/reconnect_policy.rs:53-77`, `src/config/schema.rs:91-103`
- **Evidence:** the backoff arm fires on `None` (closed channel). `validate_reconnect_config` accepts `initial_delay_ms: 0, max_delay_ms: 0, jitter_ms: 0`, giving `Duration::ZERO`. Each pass warns to the logs topic and broadcasts a snapshot (X3-18).
- **Recommendation:** 1. Change the arm to `Some(()) = self.reconnect_rx.recv() => {..}`. 2. Floor in `next_delay`: `const MIN_RECONNECT_DELAY: Duration = Duration::from_millis(50)`; README Reconnect note in the same change (behavior change for 0-ms configs). Rejecting 0 in validation is the alternative but is a config contract change. 3. Unit test for the floor.
- **Technique:** Introduce guard.
- **Target paths:** `src/server/obs_supervisor.rs`, `src/runtime/reconnect_policy.rs`, `README.md`
- **Effort:** S · **Risk:** prefer the floor over rejection.
- **Verification:** `cargo test --lib runtime::reconnect_policy server::obs_supervisor config::schema`.
- **Flagged by:** rust-systems-contracts
- **Verifier:** CONFIRMED.

### X3-18 — `mark_connected` / `mark_disconnected` broadcast even when nothing but `updated_at` changes

- **Severity:** low · **Category:** performance
- **Smell:** missing change detection
- **Locations:** `src/server/state_store.rs:240-257`, `src/server/obs_supervisor.rs:176-180`
- **Recommendation:** 1. `mark_disconnected`: `let changed = set_if_changed(&mut guard.connected, false) | set_if_changed(&mut guard.last_error, error);` (non-short-circuit `|`); only if `changed` set `updated_at` and `commit`. 2. Same for `mark_connected` over its 4 fields. 3. Test: two identical `mark_disconnected` calls → one broadcast. 4. Note `set_if_changed` lives in `event_fold.rs` after X3-22; make it `pub(super)`.
- **Technique:** Reuse existing helper.
- **Target paths:** `src/server/state_store.rs`
- **Effort:** S · **Risk:** README does not promise `updated_at` advances per retry (checked: no such statement).
- **Verification:** `cargo test --lib server::state_store`; `cargo test --test server_integration`.
- **Flagged by:** code-simplification
- **Verifier:** CONFIRMED. Caveat: `serve` relies on `mark_connected` publishing the first snapshot of a connection; it always changes `connected` from false then, so the dedupe does not suppress it.

### X3-19 — Full refresh and stats poll issue independent OBS requests sequentially

- **Severity:** low · **Category:** performance
- **Smell:** sequential independent awaits
- **Locations:** `src/server/snapshot_refresh.rs:58-103` (`refresh_once`), `:365-400` (`fetch_input_state` mute then volume), `src/server/stats_poller.rs:55-77`
- **Recommendation:** 1. In `refresh_once`, keep `generation_before` first, then `tokio::join!` scenes, inputs, profiles, collections, stream, record; apply `?` to scenes first, then inputs (keep error precedence). 2. `tokio::join!` the two `field_or_warn` calls. 3. Poller: `tokio::join!` the three requests; keep `break` when GetStats fails; warning texts identical. 4. `debug_span!("obs.refresh")`; ignored timing test with `PreparedResponse::delayed(20ms)`.
- **Technique:** Parallelize independent awaits.
- **Target paths:** `src/server/snapshot_refresh.rs`, `src/server/stats_poller.rs`
- **Effort:** S · **Risk:** up to 2N+6 requests in flight on the `ObsClient` mpsc(64); bounded.
- **Verification:** `cargo test --lib server::`; `cargo test --test server_integration --test obs_client_integration`.
- **Flagged by:** performance-optimization
- **Verifier:** CONFIRMED.

### X3-20 — Unpruned TUI meter map; `Vec` used as a queue

- **Severity:** low · **Category:** performance
- **Smell:** wrong data structure; unbounded map
- **Locations:** `src/tui/model.rs:410` (`meters`), `:1107-1118` (`record_meter_level`), `:772-783` (`push_log` drain), `src/tui/series.rs:20-25`
- **Recommendation:** 1. In `apply_snapshot` (after X3-06), `self.meters.retain(|k, _| snapshot.audio_inputs.iter().any(|a| &a.name == k))`. 2. `VecDeque` for logs/series only if the X3-09 render bench shows it matters; otherwise skip (YAGNI).
- **Technique:** prune; Replace Data Structure (conditional).
- **Target paths:** `src/tui/model.rs`, `src/tui/series.rs`
- **Effort:** S · **Risk:** peak-hold resets if an input briefly disappears.
- **Verification:** `cargo test --lib tui::model`; `cargo test --test tui_widget_rendering`.
- **Flagged by:** rust-linux-apps
- **Verifier:** CONFIRMED.

### X3-21 — Clients decode every frame twice

- **Severity:** low · **Category:** performance (deferred)
- **Smell:** duplicate parsing
- **Locations:** `src/ipc/unix_client.rs:238-245`, `src/tui/event_applier.rs:13-62`
- **Evidence:** JSON → `ServerMessage { data: Value }` → `serde_json::from_value::<T>(data)`.
- **Recommendation:** do nothing unless the X3-23 benches show TUI decode is significant next to X3-07/X3-09. If so: typed decode via `Box<serde_json::value::RawValue>` (needs serde_json feature `raw_value`, a Cargo change), keeping `tui.events.undecodable_*` messages.
- **Target paths:** `src/ipc/unix_client.rs`, `src/tui/event_applier.rs`
- **Effort:** M · **Risk:** new feature flag.
- **Depends on:** X3-23
- **Verification:** client decode micro-bench; `cargo test --test tui_session --lib tui::event_applier ipc::unix_client`.
- **Flagged by:** performance-optimization
- **Verifier:** ADJUSTED — kept as deferred/conditional; not implementable until measured.

### X3-24 — Connection per TUI command; debouncer sends sequentially

- **Severity:** low · **Category:** performance
- **Smell:** connection-per-request on a long-lived client
- **Locations:** `src/tui/session.rs:31-34`, `src/tui/app.rs:450-475`, `src/ipc/unix_server.rs:116-141`
- **Recommendation:** after X3-08, `daemon_worker` holds `Option<IpcClient>` reused through `send_command_within_timeout`; on IO/protocol error drop and reconnect once. Route the volume debouncer's sends through the same queue. Keep `vol_tx` unbounded (comment justification holds).
- **Target paths:** `src/tui/daemon_worker.rs`, `src/tui/session.rs`, `src/tui/app.rs`
- **Effort:** S · **Risk:** a long-lived command connection counts in `client_count` (server-status). README does not define that number beyond "clients"; state the change in the README server-status description.
- **Depends on:** X3-08
- **Verification:** `cargo test --test tui_session --lib tui::`; soak churn scenario.
- **Flagged by:** rust-linux-apps
- **Verifier:** CONFIRMED.

---

## 5. Strengths to preserve

1. `FrameReader` (`src/ipc/codec.rs:70-145`) is cancellation-safe and caps reads incrementally at `MAX_IPC_LINE_BYTES`.
2. Bounded backpressure nearly everywhere: lanes `LANE_DEPTH = 32`, session writer mpsc(64), `ObsClient` request mpsc(64), OBS event mpsc(64), TUI ipc mpsc(64). The single unbounded channel (`vol_tx`) is justified in a comment.
3. Refresh coalescing: capacity-1 channel + `try_send`, `Weak` self-sender so the worker dies with the pump (`snapshot_refresh.rs:133-174`).
4. Generation fence in `StateStore::commit` with `PolledMetrics` carried across refreshes.
5. `set_if_changed` dedupes most event arms; meters never touch the snapshot and never force a redraw.
6. TUI caches (`cached_visible_scenes`, `cached_resource_index`) rebuilt only on snapshot change; log ring 200, series 32.
7. `join_all` for per-input refresh; poller uses `MissedTickBehavior::Delay`.
8. Oversized responses degrade to a protocol error with the same id (`unix_server.rs:245-274`).
9. `TerminalGuard` restores the terminal on every exit including panics; `refresh_ms` floor 50 ms.
10. Per-connection command lanes (2980e62) isolate slow clients.

---

## 6. Refuted findings appendix

None refuted. All 24 reviewer findings were located in the code. Adjustments (no drops):

| ID | Change |
|---|---|
| X3-06 | Line range and streaming-change condition made exact. |
| X3-08 | Line refs corrected. |
| X3-10 | Hard dependency on X3-04 relaxed to ordering. |
| X3-11 | Evidence corrected: oversized initial state is dropped as an oversized Event, not logged as malformed. |
| X3-16 | `Cargo.toml:24`, not 25. |
| X3-21 | Marked deferred until measured. |
| X3-22 | Line ranges corrected against item starts. |
