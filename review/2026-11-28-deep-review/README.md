# obsctl-rs deep review (2026-11-28)

A deep architecture and code-quality review of `obsctl-rs` at `89a1e92` (v0.9.1). It is written as a plan for other agents to carry out later. The main goal is fewer code smells and a real file layout: no god types, no god files, splits done step by step along real boundaries, and dependencies pointing inward (DDD).

## How it was produced

1. **Baseline.** The earlier refactor rounds (c516762, 5ba49a8, b011b90, 2e30b98, 96a1236, 26c7d26, d10cb6f, 64156bb, 1d71ff0) were checked with `git show --stat`. Work that is already done is not proposed again; see `00-PLAN.md` section 7.
2. **Reviewer swarm.** 12 read-only lanes. 8 lanes each cover one scope: TUI state, TUI control, TUI presentation, IPC, server, OBS + domain, edge (CLI/config/runtime/service/support), and tests. 4 lanes cut across the whole crate: architecture/DDD, security, performance, Rust contracts. Each lane loaded its assigned skills and applied their checklists. The skills included clean-code-guard, code-complete, code-perfection, code-review, code-review-and-quality, refactoring-guru, architecture, strategic-ddd, security-and-hardening, performance-engineering, rust-linux-apps, rust-systems-contracts, frontend-ui-engineering, frontend-design and testing-strategies. Skills that did not fit (for example security-best-practices, which has no Rust references, or architecture-review, which needs the absent Ontoly CLI) are noted in each lane header.
3. **Adversarial verification.** A separate verifier re-checked every finding line by line against HEAD. It marked each one CONFIRMED, ADJUSTED (lines, dependencies or severity fixed) or REFUTED. Result: 319 findings kept, 0 refuted as a whole. One sub-claim was refuted and a few severities were downgraded; these are listed in `00-PLAN.md` section 7.
4. **Lead-architect synthesis.** All lane reports were read and the 36 conflicts between lanes' split proposals were decided (`00-PLAN.md` section 2.6; the completeness critic added C37-C39). The result is one target tree, a rule table for the architecture guard, and 152 dependency-ordered tasks in 9 waves.

## Files

| File | What it is |
|---|---|
| `99-CRITIC.md` | Completeness critic: what was checked, what changed in `00-PLAN.md` (marked "critic addition" / "critic fix"), residual gaps, and what implementers must double-check. |
| `00-PLAN.md` | **Start here.** The master plan: executive summary, target architecture (context map, layers, target `src/` and `tests/` trees, file mapping, conflict decisions), guardrails, 152 tasks in Waves 0-8 with steps, acceptance criteria and checks, rules for implementers, risk register, do-not-do list, finding index. |
| `lanes/X1-architecture-ddd.md` | Backbone. Whole-crate module graph, the 6-module cycle, context map, dependency rules R1-R16, migration order. |
| `lanes/L01-tui-state.md` | `TuiModel` god type and file. Plan for the `tui/model/` directory and the scene-profile editor. |
| `lanes/L02-tui-control.md` | Input / actions / daemon gateway. Plan for `update/`, `input/`, `gateway/`, `app/`. Inline daemon awaits. |
| `lanes/L03-tui-presentation.md` | Widgets, chrome, theme, appearance. `parse_hex` panic, ASCII mode, i18n, contrast. |
| `lanes/L04-ipc.md` | `ipc/protocol.rs` split, `unix_server` split, `socket_path` split, `ClientRegistry` back-edge, accept-loop bug. |
| `lanes/L05-server.md` | `CommandExecutor` god type, `state_store` split, shared-state owners, reconnect leak, dump-config bug. |
| `lanes/L06-obs-domain.md` | OBS anti-corruption layer, published snapshot, `obs/client.rs` split, domain dedupe, row-number bug. |
| `lanes/L07-edge.md` | `cli/router.rs` split, config cycles, `support/fs` split, service/runtime fixes. |
| `lanes/L08-tests.md` | Test tree: guard scanner, TestDaemon harness, god test files, characterization gaps, fake OBS. |
| `lanes/X2-security.md` | Trust boundaries: accept loop, session caps, redaction sinks, setup wizard, file permissions, systemd unit. |
| `lanes/X3-performance.md` | Hot paths: reconnect leak, broadcast fan-out, TUI redraws, log highlighter, benches. |
| `lanes/X4-rust-contracts.md` | Task ownership, error type, manifest, lints, shutdown fan-out, casts. |

## How an implementing agent should use this

1. Read `00-PLAN.md` sections 0-3 once: the target, the conflict decisions and the guard rules.
2. Pick the lowest-numbered open task whose `Depends` tasks are all merged, starting with **Wave 0** (T-001 first). Tasks that are marked parallel can run in separate sessions, except on the hot files named in section 4.
3. For each task, open the linked finding in its lane file (search for `### <ID>`). It has the exact items, line numbers at `89a1e92`, and the smell and technique names. The plan's task block decides the destination path and the order; where a lane disagrees, the plan wins.
4. Do one task per PR. Keep moves separate from behavior changes. Run gate G and the listed test targets. Update `KNOWN_VIOLATIONS` and the rule rows.
5. Tick the task and its findings in `00-PLAN.md` section 8. Stop at each wave checkpoint for owner review.
6. Wave 8 tasks change public contracts. Do not start one without a written owner decision.
