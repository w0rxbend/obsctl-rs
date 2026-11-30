# ADR 0001: Context map, layering, and the error kernel

- Status: accepted
- Date: 2026-11-29
- Source: `review/2026-11-28-deep-review/00-PLAN.md` §2.1, §2.2, §7; tasks T-401, T-413, T-414

## Context

obsctl is one crate (`obsctl-rs`, lib `obsctl_rs`, bin `obsctl`) with three
runtime roles: the daemon (`obsctl server`), the TUI, and the CLI. Only the
daemon talks to OBS. The other two are thin IPC clients. Before Waves 0–4, the
modules had dependency cycles, and concepts were spread over many files. This
record states which code belongs to which context, how the contexts relate,
and which choices were made on purpose.

## Decision

### Contexts

| Context | Subdomain class | Home |
|---|---|---|
| Scene control (scenes, program scene, aliases, shortcuts, row numbers) | core | `domain/{aliases,names}.rs`, `server/commands/obs_control.rs`, the TUI scenes panel |
| Audio control (inputs, mute, volume, meters) | core | `domain/volume.rs` (`VolumePercent`), `server/commands/obs_control.rs`, `tui/update/audio.rs`, `tui/widgets/audio/` |
| Scene profiles (obsctl's visibility sets) | core | `domain/scene_profiles.rs` (pure rules), `config/scene_profile_edits.rs` (edits on `Config`), `server/commands/scene_profiles.rs`, `tui/model/scene_profile/`, `tui/gateway/scene_profiles.rs`, `ipc/protocol/replies.rs` |
| Outputs and telemetry (stream, record, stats, bitrate) | supporting | `obs/responses/stats.rs`, `server/supervisor/stats_poller.rs`, `tui/stream_health.rs` |
| OBS selections (profiles, scene collections) | supporting | `server/commands/obs_control.rs` |
| Configuration (file format shared with the Crystal obsctl) | supporting, shared kernel | `config/*`; locked writes in `config/store.rs` |
| Daemon IPC | supporting | `ipc/*` (Open Host Service), `snapshot/` (Published Language) |
| OBS link (supervisor, refresh, reconnect) | supporting | `server/supervisor/` |
| obs-websocket (external system) | generic, behind an ACL | `obs/*`, including `obs/responses/` and `obs/queries.rs` |
| Service management (systemd) | generic | `service/*` |
| Localization | generic | `localization.rs` |

### Relationships

- **`server -> obs` is an Anti-Corruption Layer.** obs-websocket field names
  stay inside `obs/`: events are decoded in `obs::events` and replies in
  `obs::responses`. The server calls `obs::queries`.
- **`cli`/`tui -> server` is an Open Host Service.** It runs through
  `ipc::protocol`, and `snapshot::ObsSnapshot` is the Published Language. The
  clients conform to it. `tui/event_applier.rs` is the TUI-side translation
  from wire DTOs to `TuiModel`.
- **The config file is a shared kernel** with one writer: the daemon. The TUI
  saves a theme with the `set_ui_theme` IPC command (T-802) and does not
  import `config::writer` or `config::store`. Daemon edits still take the
  cross-process lock on `<config>.lock` (`config::store`, T-407).
- **`ObsctlError` is the crate-wide shared-kernel error** in `src/error.rs`
  (T-401). Splitting it per context is gated (T-803).

### Layering

```
presentation   cli (composition root)            tui (IPC client; never obs or server)
application    server (daemon use cases)
adapters       obs (ACL)  ipc (OHS)  config (shared kernel)  service  runtime  localization
published      snapshot (wire contract; obs may use snapshot::stats only)
core           domain (names, aliases, scene_profiles, volume; pure)
kernel/leaf    error   platform -> support   support
```

`tests/architecture_boundaries/` enforces this as rules R1–R22. It also checks
two graphs as hard failures: the top-level module graph and the file graph
under `src/tui/` must both be acyclic. The violations ratchet is empty.

### Deliberate reuse of error variants

One variant is reused outside its literal meaning. A new IPC error code would
be a further public contract change. The existing taxonomy already describes
this case.

1. **`ConfigInvalid` for "scene profile not found" and "scene profile name
   taken".** Scene profiles exist only in the config file, so both are
   statements about the config.

`Internal` (wire code `SERVER_ERROR`, exit 1) covers a local serialization
failure and a reconnect or shutdown channel whose receiver is already gone.
Those used to borrow `ObsRequestFailed` and `ObsUnavailable`. Context errors
(`DomainError`, `ObsError`, `IpcError`) convert into the aggregate in
`error.rs`. The contexts do not import the aggregate.

### CLI and TUI command-to-wire mapping (T-413)

The two mappings stay separate. Both build `CommandPayload`s, but from
different vocabularies: CLI subcommands parsed by clap, and the palette's
`Command` enum. A shared builder would have to translate one vocabulary into
the other. `CommandPayload` constructors in `ipc::protocol::command` are
already the single wire-shape point.

## Consequences

- New code goes in the context that owns the concept. A new module adds or
  extends its rule row in `rules.rs`.
- A change to `snapshot/` or `ipc::protocol` is a wire-protocol change. See
  CLAUDE.md, "Public contracts change as one unit".

### No Cargo workspace yet

Revisit when both of these hold:

1. Zero top-level cycles have held for one release, with the ratchet at zero.
2. Build time is a measured pain, or the wire contract gets a second
   consumer.

The first extraction would then be `obsctl-protocol`: the error kernel,
`ipc::protocol` and `snapshot`.
