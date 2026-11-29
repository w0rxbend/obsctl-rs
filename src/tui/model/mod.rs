//! The TUI's state: what the daemon last said, plus everything the user is
//! doing on screen. Leaf value types live in the submodules and are
//! re-exported here.

mod daemon_link;
mod focus;
mod keys;
mod logs;
mod meters;
mod metrics;
mod mode;
mod obs_mirror;
mod palette;
mod resource_index;
mod scene_profile;
mod status_line;
mod text_field;
mod theme_picker;

pub use daemon_link::DaemonLink;
pub use focus::*;
pub use keys::*;
pub use logs::*;
pub use meters::*;
pub use metrics::*;
pub use mode::{KeyMode, ModeInputs, Screen};
use obs_mirror::ObsMirror;
pub use palette::*;
pub(crate) use resource_index::{LogResourceKind, ResourceIndex};
pub use scene_profile::{
    SceneCatalog, SceneProfileCycle, SceneProfileEditor, SceneProfileNameError, SceneProfileRow,
    SceneProfileRowKind, SceneProfileSave, SceneProfileStage,
};
pub use status_line::*;
pub use text_field::*;
use theme_picker::ThemePicker;

pub use crate::config::ui::DEFAULT_PALETTE_PREFIX;
use crate::domain::volume::VolumePercent;
use crate::snapshot::{
    AudioState, ObsSnapshot, ObsStats, SceneProfileState, SceneState, ServerStatus,
};
use crate::tui::anim::AnimClock;
use crate::tui::appearance::{Appearance, AppearancePrefs};
use crate::tui::palette::completion::{self, CompletionSource};
use crate::tui::theme;
use crate::tui::theme::Theme;

#[derive(Debug, Clone, Default)]
pub struct TuiModel {
    /// The daemon's view of OBS and what is derived from it; see [`ObsMirror`].
    obs: ObsMirror,
    pub server_status: Option<ServerStatus>,
    pub logs: LogPane,
    pub command_palette: CommandPaletteState,
    /// The last command result, revealed with a typewriter animation.
    pub status_line: StatusLine,
    /// Whether the event session with the daemon is up.
    pub daemon_link: DaemonLink,
    pub focus: FocusPanel,
    /// Where the cursor sits in each panel's list. Read and written through
    /// [`panel_cursor`](TuiModel::panel_cursor) and
    /// [`set_panel_cursor`](TuiModel::set_panel_cursor), which clamp to the
    /// list length — the raw indices are private so no caller can park a
    /// cursor past the end of a list.
    cursors: PanelCursors,
    meters: AudioMeters,
    pub appearance: AppearancePrefs,
    pub metrics: StreamMetrics,
    /// Advances once per render tick; drives pulsing/spinner animations.
    pub anim: AnimClock,
    /// (scene name, tick it became active) — drives the brief flash
    /// highlight in the scenes panel right after a switch. Set by
    /// [`apply_snapshot`](TuiModel::apply_snapshot) when the incoming snapshot
    /// names a different `current_scene`.
    pub scene_flash: Option<(String, u64)>,
    /// Current top-level screen (main dashboard or the settings/theme picker).
    pub view: View,
    theme_picker: ThemePicker,
    /// Half-typed vim key sequence (`g…`, `<leader>…`). Anything other than
    /// [`Pending::None`] puts the which-key overlay on screen and routes the
    /// next keypress through [`crate::tui::keymap::resolve`].
    pub pending: Pending,
    /// Numeric count prefix accumulated so far (`12j`), if any.
    pub pending_count: Option<u32>,
    /// The scene-profile editor while it is open, `None` while it is not.
    ///
    /// A modal overlay rather than a [`View`]: the dashboard stays on screen
    /// underneath it, so nothing about panel focus, the panel cursors, or the
    /// motions that move them changes while it is up. Every field of it is
    /// written through the `scene_profile_*` methods below, each of which
    /// clamps the cursor of the stage it leaves the editor in.
    pub scene_profile: Option<SceneProfileEditor>,
}

impl TuiModel {
    pub const MAX_LOG_ENTRIES: usize = LogPane::MAX_ENTRIES;

    pub fn with_appearance(appearance: AppearancePrefs) -> Self {
        Self {
            appearance,
            ..Self::default()
        }
    }

    /// The typed count prefix, or 1 when none was typed — the multiplier
    /// every motion applies (`12j` moves twelve rows).
    pub fn count(&self) -> usize {
        self.pending_count.unwrap_or(1).max(1) as usize
    }

    /// Append a digit to the count prefix, saturating at [`MAX_COUNT`].
    pub fn push_count(&mut self, digit: u32) {
        let next = self
            .pending_count
            .unwrap_or(0)
            .saturating_mul(10)
            .saturating_add(digit);
        self.pending_count = Some(next.min(MAX_COUNT));
    }

    /// Abandon any half-typed sequence: closes the which-key overlay and
    /// drops the count prefix.
    ///
    /// This is the bookkeeping the event loop does after *every* completed
    /// action. What the user's own cancel key does is
    /// [`cancel`](TuiModel::cancel), which is deliberately more than this.
    pub fn clear_pending(&mut self) {
        self.pending = Pending::None;
        self.pending_count = None;
    }

    /// What Esc (and a right-click) does: abandon a half-typed sequence *and*
    /// snap the log pane back to the live tail.
    ///
    /// The tail snap used to sit inline in the action handler, which made
    /// "clear pending" mean two different things depending on whether the user
    /// asked for it or the event loop did it automatically after some other
    /// key. Naming the user-facing one separately keeps the automatic clear
    /// from dragging the log pane back down every time anything happens —
    /// which would make scrolling the log impossible.
    pub fn cancel(&mut self) {
        self.clear_pending();
        self.logs.follow();
    }

    /// Edit the command line and bring its completion list back into step.
    ///
    /// Every edit changes what could be completed, and the recompute used to
    /// be a separate call the five editing actions each had to remember; one
    /// forgotten call left a stale completion menu on screen offering
    /// candidates for a line that is no longer typed. Same mutate-then-
    /// re-derive shape as [`update_snapshot`](TuiModel::update_snapshot).
    pub fn edit_palette(&mut self, edit: impl FnOnce(&mut CommandPaletteState)) {
        edit(&mut self.command_palette);
        let input = self.command_palette.input.clone();
        let completions = completion::compute(&input, &self.completion_source());
        self.command_palette.completions = completions;
        self.command_palette.completion_idx = None;
    }

    /// What palette arguments can complete to right now.
    pub fn completion_source(&self) -> CompletionSource<'_> {
        CompletionSource {
            scenes: self
                .scenes()
                .iter()
                .map(|scene| (scene.name.as_str(), scene.alias.as_deref()))
                .collect(),
            audio: self
                .audio_inputs()
                .iter()
                .map(|input| (input.name.as_str(), input.alias.as_deref()))
                .collect(),
            profiles: self.profiles(),
            collections: self.scene_collections(),
            scene_profiles: self.scene_profile_names(),
        }
    }

    /// Open the command line, resolving `prefix` against the configured
    /// `ui.command_palette_prefix` when the binding did not name one.
    pub fn open_palette(&mut self, prefix: Option<char>, seed: &str) {
        let prefix = prefix.unwrap_or(self.command_palette.prefix);
        self.edit_palette(|palette| palette.open(prefix, seed));
    }

    pub fn symbol(&self, rich: &'static str, ascii: &'static str) -> &'static str {
        self.appearance_view().symbol(rich, ascii)
    }

    /// The appearance widgets draw with this frame.
    pub fn appearance_view(&self) -> Appearance {
        Appearance {
            prefs: self.appearance,
            anim: self.anim,
        }
    }

    pub fn rich_ui(&self) -> bool {
        self.appearance.rich_ui()
    }

    pub fn record_metric_sample(&mut self) {
        let stats = self.stats().copied();
        let bitrate = self.stream_bitrate_kbps();
        let streaming = self.streaming();
        self.metrics.record(stats, bitrate, streaming);
    }

    /// Set `last_result` and mark the current tick as its reveal start, so
    /// the command palette can replay it with a typewriter animation.
    ///
    /// Interim for producers that only have text (daemon reply lines): an
    /// English `error` prefix still classifies the line as a failure. Callers
    /// that know the outcome use [`set_ok`](Self::set_ok) /
    /// [`set_error`](Self::set_error).
    pub fn set_last_result(&mut self, message: impl Into<String>) {
        let message = message.into();
        let severity = if message.starts_with("error") {
            StatusSeverity::Error
        } else {
            StatusSeverity::Ok
        };
        self.status_line.set(message, severity, self.anim.frame);
    }

    /// Show a success on the status line.
    pub fn set_ok(&mut self, message: impl Into<String>) {
        self.status_line
            .set(message.into(), StatusSeverity::Ok, self.anim.frame);
    }

    /// Show a failure on the status line.
    pub fn set_error(&mut self, message: impl Into<String>) {
        self.status_line
            .set(message.into(), StatusSeverity::Error, self.anim.frame);
    }

    /// Whether the status line shows a success or a failure; `None` when it
    /// is empty.
    pub fn status_severity(&self) -> Option<StatusSeverity> {
        self.status_line.severity()
    }

    /// The last command result, if any.
    pub fn last_result(&self) -> Option<&str> {
        self.status_line.text()
    }

    /// Characters of `last_result` revealed so far, per `chars_per_tick`.
    /// Returns `None` if there is no result to show.
    pub fn revealed_last_result(&self, chars_per_tick: usize) -> Option<&str> {
        self.status_line.revealed(self.anim.frame, chars_per_tick)
    }

    pub fn push_log(&mut self, entry: TuiLogEntry) {
        self.logs.push(entry);
    }

    /// Scroll the log pane back from the live tail by `lines`. `visible` is
    /// the pane's current row count, which bounds how far back there is to go.
    pub fn scroll_logs_up(&mut self, lines: usize, visible: usize) {
        self.logs.scroll_up(lines, visible);
    }

    /// Scroll back toward the live tail; reaching `0` resumes following.
    pub fn scroll_logs_down(&mut self, lines: usize) {
        self.logs.scroll_down(lines);
    }

    /// Index of the first log entry to render given a pane showing `visible`
    /// rows, honouring how far the user has scrolled back.
    pub fn log_view_start(&self, visible: usize) -> usize {
        self.logs.view_start(visible)
    }

    /// The daemon's latest view of OBS, if one has arrived.
    pub fn snapshot(&self) -> Option<&ObsSnapshot> {
        self.obs.snapshot()
    }

    /// Read one field off the snapshot, or `default` while none has arrived —
    /// the shape of every trivial accessor below.
    fn snap<'a, T>(&'a self, f: impl FnOnce(&'a ObsSnapshot) -> T, default: T) -> T {
        self.obs.snapshot().map(f).unwrap_or(default)
    }

    /// Replace the snapshot and bring everything derived from it up to date.
    pub fn set_snapshot(&mut self, snapshot: ObsSnapshot) {
        self.obs.set(snapshot);
        self.after_snapshot_change();
    }

    /// Take a fresh snapshot from the daemon: flash the scenes panel if
    /// `current_scene` changed, replace the snapshot (re-deriving the caches)
    /// and record a metric sample for the sparklines.
    ///
    /// [`set_snapshot`](TuiModel::set_snapshot) stays flash-free: callers that
    /// merely seed a model with state (tests, fixtures) should not light up the
    /// scenes panel as though OBS had just switched scenes.
    pub fn apply_snapshot(&mut self, snapshot: ObsSnapshot) {
        // The comparison borrows the current snapshot, so decide the flash
        // first and assign only once that borrow has ended.
        let flash = match (
            self.obs
                .snapshot()
                .and_then(|current| current.current_scene.as_deref()),
            snapshot.current_scene.as_deref(),
        ) {
            (Some(previous), Some(next)) if previous != next => Some(next.to_string()),
            _ => None,
        };
        if let Some(name) = flash {
            self.scene_flash = Some((name, self.anim.frame));
        }
        self.set_snapshot(snapshot);
        self.record_metric_sample();
    }

    /// Forget the snapshot — the daemon has gone away, or has no OBS to
    /// describe — and clear what was derived from it.
    pub fn clear_snapshot(&mut self) {
        self.obs.clear();
        self.after_snapshot_change();
    }

    /// Change the snapshot in place, re-deriving afterwards. Does nothing if
    /// no snapshot has arrived yet.
    pub fn update_snapshot(&mut self, edit: impl FnOnce(&mut ObsSnapshot)) {
        if self.obs.update(edit) {
            self.after_snapshot_change();
        }
    }

    /// The names the log pane highlights, derived from the current snapshot.
    /// Returns the cached index; no allocation per frame.
    pub(crate) fn resource_index(&self) -> &ResourceIndex {
        self.obs.resource_index()
    }

    /// Visible (non-hidden) scenes, in snapshot order. Returns the cached slice; no allocation per call.
    pub fn scenes(&self) -> &[SceneState] {
        self.obs.visible_scenes()
    }

    pub fn audio_inputs(&self) -> &[AudioState] {
        self.snap(|s| s.audio_inputs.as_slice(), &[])
    }

    pub fn profiles(&self) -> &[String] {
        self.snap(|s| s.profiles.as_slice(), &[])
    }

    pub fn current_profile(&self) -> Option<&str> {
        self.snap(|s| s.current_profile.as_deref(), None)
    }

    pub fn scene_collections(&self) -> &[String] {
        self.snap(|s| s.scene_collections.as_slice(), &[])
    }

    pub fn current_scene_collection(&self) -> Option<&str> {
        self.snap(|s| s.current_scene_collection.as_deref(), None)
    }

    pub fn stats(&self) -> Option<&ObsStats> {
        self.snap(|s| s.stats.as_ref(), None)
    }

    pub fn streaming(&self) -> bool {
        self.snap(|s| s.streaming, false)
    }

    pub fn recording(&self) -> bool {
        self.snap(|s| s.recording, false)
    }

    /// Frames rendered and dropped since the current stream started.
    ///
    /// `None` when not streaming, and also on the sample that establishes
    /// the baseline — at that point no frames have been counted *since* it,
    /// so the deltas are all zero and a caller would be dividing by a zero
    /// total. Callers fall back to OBS's lifetime counters until the next
    /// poll gives this something to measure.
    pub fn stream_frame_drops(&self) -> Option<FrameCounters> {
        self.metrics.frame_drops(self.stats())
    }

    pub fn stream_bitrate_kbps(&self) -> Option<f64> {
        self.snap(|s| s.stream_bitrate_kbps, None)
    }

    pub fn stream_duration_ms(&self) -> Option<u64> {
        self.snap(|s| s.stream_duration_ms, None)
    }

    pub fn record_duration_ms(&self) -> Option<u64> {
        self.snap(|s| s.record_duration_ms, None)
    }

    pub fn current_scene(&self) -> Option<&str> {
        self.snap(|s| s.current_scene.as_deref(), None)
    }

    pub fn obs_connected(&self) -> bool {
        self.snap(|s| s.connected, false)
    }

    /// Number of rows in `panel`'s list.
    pub fn panel_len(&self, panel: FocusPanel) -> usize {
        match panel {
            FocusPanel::Scenes => self.scenes().len(),
            FocusPanel::Audio => self.audio_inputs().len(),
            FocusPanel::Profiles => self.profiles().len(),
            FocusPanel::Collections => self.scene_collections().len(),
        }
    }

    /// Cursor position within `panel`'s list.
    pub fn panel_cursor(&self, panel: FocusPanel) -> usize {
        self.cursors[panel]
    }

    /// Move `panel`'s cursor to `index`, clamped to the list.
    pub fn set_panel_cursor(&mut self, panel: FocusPanel, index: usize) {
        let max = self.panel_len(panel).saturating_sub(1);
        self.cursors[panel] = index.min(max);
    }

    pub fn move_up(&mut self) {
        self.move_up_by(1);
    }

    pub fn move_down(&mut self) {
        self.move_down_by(1);
    }

    pub fn move_up_by(&mut self, rows: usize) {
        let cursor = self.panel_cursor(self.focus).saturating_sub(rows);
        self.set_panel_cursor(self.focus, cursor);
    }

    pub fn move_down_by(&mut self, rows: usize) {
        let cursor = self.panel_cursor(self.focus).saturating_add(rows);
        self.set_panel_cursor(self.focus, cursor);
    }

    pub fn move_to_top(&mut self) {
        self.set_panel_cursor(self.focus, 0);
    }

    pub fn move_to_bottom(&mut self) {
        self.set_panel_cursor(self.focus, usize::MAX);
    }

    /// The four vertical motions (`k`/`j`, `gg`/`G`, `Home`/`End`, the
    /// half-page keys) mean two different things depending on which screen is
    /// up: on the dashboard they move the focused panel's list cursor, and in
    /// the settings view they move the theme cursor and live-preview whatever
    /// it lands on.
    ///
    /// Both meanings are decided here rather than at each of the six actions
    /// that produce a motion, and rather than in a second set of
    /// `SettingsNav*` actions that used to shadow these. One place decides, so
    /// a motion added to the keyboard or the mouse cannot work on one screen
    /// and silently do nothing on the other.
    pub fn nav_up(&mut self, rows: usize) {
        match self.view {
            View::Settings => self.preview_theme(self.theme_picker.cursor.saturating_sub(rows)),
            View::Main => self.move_up_by(rows),
        }
    }

    pub fn nav_down(&mut self, rows: usize) {
        match self.view {
            View::Settings => self.preview_theme(self.theme_picker.cursor.saturating_add(rows)),
            View::Main => self.move_down_by(rows),
        }
    }

    pub fn nav_top(&mut self) {
        match self.view {
            View::Settings => self.preview_theme(0),
            View::Main => self.move_to_top(),
        }
    }

    pub fn nav_bottom(&mut self) {
        match self.view {
            View::Settings => self.preview_theme(usize::MAX),
            View::Main => self.move_to_bottom(),
        }
    }

    /// Who answers the next key; see [`KeyMode`].
    pub fn key_mode(&self) -> KeyMode {
        KeyMode::of(self.mode_inputs())
    }

    /// Which page is drawn; see [`Screen`].
    pub fn screen(&self) -> Screen {
        Screen::of(self.mode_inputs())
    }

    fn mode_inputs(&self) -> ModeInputs {
        ModeInputs {
            palette_open: self.command_palette.active,
            editor_open: self.scene_profile.is_some(),
            sequence_pending: self.pending.is_active(),
            settings_open: self.view == View::Settings,
            daemon_connected: self.connected_to_daemon(),
        }
    }

    /// The theme picker's cursor into `theme::ALL`.
    pub fn settings_cursor(&self) -> usize {
        self.theme_picker.cursor
    }

    /// Whether the daemon event session is up.
    pub fn connected_to_daemon(&self) -> bool {
        self.daemon_link.is_connected()
    }

    /// Enter the settings view, remembering the theme that was active so a
    /// close without confirming can put it back.
    ///
    /// The theme picker is four fields moving together (`view`,
    /// picker cursor, `theme`, picker origin) and its invariant — the origin
    /// is `Some` exactly while the picker is open — was
    /// spread over four blocks in the event loop. Each transition is one named
    /// method here instead, beside the fields it constrains.
    pub fn open_theme_picker(&mut self) {
        self.theme_picker.origin = Some(self.appearance.theme);
        // A custom theme is not in the list; the picker opens at the top.
        self.theme_picker.cursor = self.appearance.theme.index().unwrap_or(0);
        self.view = View::Settings;
    }

    /// Leave the picker without choosing: restore the theme that was active
    /// when it opened, discarding whatever was being previewed.
    pub fn cancel_theme_picker(&mut self) {
        if let Some(original) = self.theme_picker.origin.take() {
            self.appearance.theme = original;
        }
        self.view = View::Main;
    }

    /// Confirm the previewed theme and leave the picker. Returns the chosen
    /// theme so the caller can persist it to the config file — that write is
    /// the one part of this transition that is not model state.
    pub fn apply_theme_picker(&mut self) -> Theme {
        let chosen = theme::at(self.theme_picker.cursor);
        self.appearance.theme = chosen;
        self.theme_picker.origin = None;
        self.view = View::Main;
        chosen
    }

    /// Move the settings cursor to `index` (clamped to the list of themes)
    /// and make that theme active straight away, so the user judges it on the
    /// whole UI rather than on a swatch. Leaving the picker without
    /// confirming puts the previous theme back — see
    /// [`cancel_theme_picker`](TuiModel::cancel_theme_picker).
    pub fn preview_theme(&mut self, index: usize) {
        self.theme_picker.cursor = index.min(theme::ALL.len().saturating_sub(1));
        self.appearance.theme = theme::at(self.theme_picker.cursor);
    }

    /// Keep cursors within valid list bounds. Runs after every snapshot change.
    /// Bring everything kept beside the snapshot back in line with it:
    /// the cursors, and the meter readings of inputs that are gone.
    fn after_snapshot_change(&mut self) {
        self.clamp_cursors();
        let inputs = self
            .obs
            .snapshot()
            .map(|snapshot| snapshot.audio_inputs.as_slice())
            .unwrap_or_default();
        self.meters
            .retain_inputs(inputs.iter().map(|input| input.name.as_str()));
    }

    fn clamp_cursors(&mut self) {
        for panel in FocusPanel::ALL {
            let max = self.panel_len(panel).saturating_sub(1);
            self.cursors[panel] = self.cursors[panel].min(max);
        }
        self.with_editor(|editor, catalog| editor.reclamp(catalog));
    }

    pub fn focused_scene(&self) -> Option<&SceneState> {
        self.obs
            .visible_scenes()
            .get(self.cursors[FocusPanel::Scenes])
    }

    pub fn focused_audio(&self) -> Option<&AudioState> {
        self.audio_inputs().get(self.cursors[FocusPanel::Audio])
    }

    /// Fold one `InputVolumeMeters` sample into the stored reading for
    /// `name`. The bar and the peak marker only ever jump *up* instantly;
    /// on the way down they decay, which is what stops the meter from
    /// flickering between full and empty on every sample.
    pub fn record_meter_level(&mut self, name: String, level: f32) {
        self.meters.record(name, level);
    }

    /// Meter state for `name`, or `None` when OBS has not reported a level
    /// for that input yet.
    pub fn meter(&self, name: &str) -> Option<MeterReading> {
        self.meters.get(name)
    }

    /// Compute the new volume percentage for the focused audio input after
    /// applying `delta` (clamped to 0..=100), returning the input's name and
    /// the new value. Returns `None` when no audio input is focused.
    pub fn adjusted_focused_volume(&self, delta: i16) -> Option<(String, u8)> {
        let a = self.focused_audio()?;
        let current = a
            .volume_percent
            .and_then(VolumePercent::new)
            .unwrap_or(VolumePercent::DEFAULT);
        Some((a.name.clone(), current.stepped(delta).get()))
    }

    /// Optimistically apply a volume change to the local snapshot so the UI
    /// reflects the new level immediately, before the daemon/OBS round-trip
    /// confirms it. The authoritative value arrives shortly after via an
    /// `InputVolumeChanged` event (which resolves to the same value).
    pub fn set_audio_volume_local(&mut self, name: &str, percent: u8) {
        self.update_snapshot(|snapshot| {
            if let Some(a) = snapshot.audio_inputs.iter_mut().find(|a| a.name == name) {
                a.set_level(crate::domain::volume::percent_to_mul(percent));
            }
        });
    }

    pub fn focused_profile(&self) -> Option<&str> {
        self.profiles()
            .get(self.cursors[FocusPanel::Profiles])
            .map(String::as_str)
    }

    pub fn focused_scene_collection(&self) -> Option<&str> {
        self.scene_collections()
            .get(self.cursors[FocusPanel::Collections])
            .map(String::as_str)
    }

    // --- the scene-profile editor ---
    //
    // Everything below is the only way the editor's fields are written. Each
    // transition leaves the editor on one stage and clamps that stage's
    // cursor, so no caller can park a cursor past the end of a list it did not
    // know had changed underneath it. The lists themselves come from the
    // snapshot, which changes without the editor being touched at all, so
    // `clamp_cursors` re-runs that clamp on every snapshot too.

    /// Every scene the daemon knows about, hidden ones included.
    ///
    /// [`scenes`](TuiModel::scenes) is the visible subset the dashboard draws;
    /// the editor has to show what it is choosing between, which is all of
    /// them.
    pub fn all_scenes(&self) -> &[SceneState] {
        self.snap(|s| s.scenes.as_slice(), &[])
    }

    /// Every scene profile the daemon's config defines.
    pub fn scene_profiles(&self) -> &[SceneProfileState] {
        self.snap(|s| s.scene_profiles.as_slice(), &[])
    }

    /// The scene profile currently switched on, if any.
    pub fn active_scene_profile(&self) -> Option<&str> {
        self.snap(|s| s.active_scene_profile.as_deref(), None)
    }

    /// Where the next press of the cycle key goes, given what is switched on
    /// now. See [`TuiModel::next_scene_profile`].
    ///
    /// A three-state answer rather than an `Option<String>`, because "switch
    /// scene-profile filtering off" and "there is nothing to switch to" are
    /// different keypresses with different outcomes, and an empty name would
    /// have had to stand in for one of them.
    ///
    /// The cycle runs through the profiles in the order the config file lists
    /// them and then through the baseline — no profile at all — before coming
    /// back to the first. The baseline is a stop rather than something to skip
    /// past, since seeing the unfiltered list again is half of what a user
    /// cycling profiles is checking.
    pub fn next_scene_profile(&self) -> SceneProfileCycle {
        scene_profile::next_cycle(&self.scene_catalog())
    }

    /// Names of the defined scene profiles, for the palette's completion pool.
    pub fn scene_profile_names(&self) -> Vec<String> {
        self.scene_profiles()
            .iter()
            .map(|profile| profile.name.clone())
            .collect()
    }

    /// What the scene-profile editor reads from the snapshot.
    pub fn scene_catalog(&self) -> SceneCatalog<'_> {
        SceneCatalog::from_snapshot(self.obs.snapshot())
    }

    /// Apply `step` to the open editor with the current catalog; nothing
    /// when the editor is closed.
    fn with_editor<T>(
        &mut self,
        step: impl FnOnce(&mut SceneProfileEditor, &SceneCatalog) -> T,
    ) -> Option<T> {
        let catalog = SceneCatalog::from_snapshot(self.obs.snapshot());
        self.scene_profile
            .as_mut()
            .map(|editor| step(editor, &catalog))
    }

    /// Open the editor on its picker; see [`SceneProfileEditor::open`].
    pub fn open_scene_profiles(&mut self) {
        self.scene_profile = Some(SceneProfileEditor::open(&self.scene_catalog()));
    }

    /// Close the editor, discarding whatever it was holding.
    pub fn close_scene_profiles(&mut self) {
        self.scene_profile = None;
    }

    /// Rows of the stage that is up, or an empty list when the editor is
    /// closed.
    pub fn scene_profile_rows(&self) -> Vec<SceneProfileRow> {
        self.scene_profile
            .as_ref()
            .map(|editor| editor.rows(&self.scene_catalog()))
            .unwrap_or_default()
    }

    /// The scene profile under the picker cursor, or `None` on row 0.
    pub fn selected_scene_profile(&self) -> Option<&SceneProfileState> {
        self.scene_profile
            .as_ref()?
            .selected_profile(&self.scene_catalog())
    }

    pub fn scene_profile_pending_delete(&self) -> Option<&str> {
        self.scene_profile
            .as_ref()
            .and_then(SceneProfileEditor::pending_delete)
    }

    pub fn scene_profile_request_delete(&mut self) -> Option<String> {
        self.with_editor(|editor, catalog| editor.request_delete(catalog))
            .flatten()
    }

    pub fn scene_profile_confirm_delete(&mut self) -> Option<String> {
        self.scene_profile
            .as_mut()
            .and_then(SceneProfileEditor::confirm_delete)
    }

    pub fn scene_profile_cancel_delete(&mut self) {
        if let Some(editor) = self.scene_profile.as_mut() {
            editor.cancel_delete();
        }
    }

    /// A click in the editor's list: move the cursor of the current stage to
    /// the row that was clicked.
    pub fn scene_profile_set_cursor(&mut self, index: usize) {
        self.with_editor(|editor, catalog| editor.cursor_to(index, catalog));
    }

    pub fn scene_profile_nav_up(&mut self, rows: usize) {
        self.with_editor(|editor, catalog| editor.nav_up(rows, catalog));
    }

    pub fn scene_profile_nav_down(&mut self, rows: usize) {
        self.with_editor(|editor, catalog| editor.nav_down(rows, catalog));
    }

    pub fn scene_profile_confirm_picker(&mut self) {
        self.with_editor(|editor, catalog| editor.confirm_picker(catalog));
    }

    pub fn scene_profile_begin_naming(&mut self) {
        if let Some(editor) = self.scene_profile.as_mut() {
            editor.begin_naming();
        }
    }

    pub fn scene_profile_commit_name(&mut self) -> std::result::Result<(), SceneProfileNameError> {
        self.with_editor(|editor, catalog| editor.commit_name(catalog))
            .unwrap_or(Ok(()))
    }

    pub fn scene_profile_cancel_name(&mut self) {
        if let Some(editor) = self.scene_profile.as_mut() {
            editor.cancel_name();
        }
    }

    pub fn scene_profile_edit_name(&mut self, edit: impl FnOnce(&mut TextField)) {
        if let Some(editor) = self.scene_profile.as_mut() {
            editor.edit_name(edit);
        }
    }

    pub fn scene_profile_toggle_hidden(&mut self) {
        self.with_editor(|editor, catalog| editor.toggle_hidden(catalog));
    }

    pub fn scene_profile_back(&mut self) {
        self.with_editor(|editor, catalog| editor.back(catalog));
    }
}

impl From<&TuiModel> for Appearance {
    fn from(model: &TuiModel) -> Self {
        model.appearance_view()
    }
}

#[cfg(test)]
mod tests {
    use crate::tui::test_support::{audio_at, hidden_scene, model_with_scenes, scene};
    use time::OffsetDateTime;

    use crate::ipc::protocol::LogLevel;

    use crate::snapshot::{AudioState, ObsStats};

    use crate::tui::series::RollingSeries;

    use crate::tui::theme;

    use super::*;

    use crate::snapshot::ObsSnapshot;

    #[test]
    fn count_prefix_accumulates_digits_and_saturates() {
        let mut model = TuiModel::default();
        assert_eq!(model.count(), 1, "no typed count means one repetition");

        model.push_count(1);
        model.push_count(2);
        assert_eq!(model.count(), 12);

        for _ in 0..6 {
            model.push_count(9);
        }
        assert_eq!(model.count(), MAX_COUNT as usize);

        model.clear_pending();
        assert_eq!(model.pending_count, None);
        assert_eq!(model.count(), 1);
    }

    #[test]
    fn motions_scale_by_the_count_and_stop_at_the_list_ends() {
        let mut model = model_with_scenes((0..10).map(|i| scene(&i.to_string())).collect());

        model.move_down_by(4);
        assert_eq!(model.panel_cursor(FocusPanel::Scenes), 4);
        model.move_down_by(100);
        assert_eq!(
            model.panel_cursor(FocusPanel::Scenes),
            9,
            "clamped to the last row"
        );
        model.move_up_by(3);
        assert_eq!(model.panel_cursor(FocusPanel::Scenes), 6);
        model.move_to_top();
        assert_eq!(model.panel_cursor(FocusPanel::Scenes), 0);
        model.move_to_bottom();
        assert_eq!(model.panel_cursor(FocusPanel::Scenes), 9);
        model.move_up_by(100);
        assert_eq!(
            model.panel_cursor(FocusPanel::Scenes),
            0,
            "saturates rather than wrapping"
        );
    }

    #[test]
    fn moving_in_an_empty_panel_is_a_no_op() {
        let mut model = TuiModel::default();
        model.move_to_bottom();
        model.move_down_by(5);
        assert_eq!(model.panel_cursor(FocusPanel::Scenes), 0);
    }

    #[test]
    fn log_scrollback_is_bounded_and_returns_to_following() {
        let mut model = TuiModel::default();
        for i in 0..20 {
            model.push_log(TuiLogEntry {
                level: LogLevel::Info,
                message: format!("line {i}"),
                target: None,
                timestamp: OffsetDateTime::UNIX_EPOCH,
            });
        }

        assert_eq!(model.log_view_start(6), 14, "follows the tail by default");

        model.scroll_logs_up(6, 6);
        assert_eq!(model.log_view_start(6), 8);

        // Cannot scroll past the oldest entry we still hold.
        model.scroll_logs_up(1000, 6);
        assert_eq!(model.log_view_start(6), 0);

        // A new entry while scrolled back holds the viewport steady.
        let before = model.logs.entries()[model.log_view_start(6)]
            .message
            .clone();
        model.push_log(TuiLogEntry {
            level: LogLevel::Info,
            message: "line 20".to_string(),
            target: None,
            timestamp: OffsetDateTime::UNIX_EPOCH,
        });
        assert_eq!(
            model.logs.entries()[model.log_view_start(6)].message,
            before
        );

        model.scroll_logs_down(1000);
        assert_eq!(model.logs.scroll(), 0);
        assert_eq!(model.log_view_start(6), 15);
    }

    fn model_with_audio(inputs: Vec<AudioState>) -> TuiModel {
        let mut model = TuiModel::default();
        model.set_snapshot(ObsSnapshot {
            audio_inputs: inputs,
            ..Default::default()
        });
        model.focus = FocusPanel::Audio;
        model
    }

    #[test]
    fn adjusted_focused_volume_clamps_to_range() {
        let mut model = model_with_audio(vec![audio_at("Mic", 98), audio_at("Desktop", 3)]);

        assert_eq!(
            model.adjusted_focused_volume(5),
            Some(("Mic".to_string(), 100))
        );

        model.set_panel_cursor(FocusPanel::Audio, 1);
        assert_eq!(
            model.adjusted_focused_volume(-5),
            Some(("Desktop".to_string(), 0))
        );
    }

    #[test]
    fn adjusted_focused_volume_defaults_when_percent_unknown() {
        let model = model_with_audio(vec![AudioState {
            name: "Mic".to_string(),
            volume_percent: None,
            ..Default::default()
        }]);

        // Falls back to 50 before applying the delta.
        assert_eq!(
            model.adjusted_focused_volume(5),
            Some(("Mic".to_string(), 55))
        );
    }

    #[test]
    fn adjusted_focused_volume_is_none_without_audio() {
        let model = TuiModel::default();
        assert_eq!(model.adjusted_focused_volume(5), None);
    }

    #[test]
    fn set_audio_volume_local_updates_percent_mul_and_db_together() {
        let mut model = model_with_audio(vec![audio_at("Mic", 50), audio_at("Desktop", 50)]);

        model.set_audio_volume_local("Desktop", 75);

        let mic = &model.audio_inputs()[0];
        let desktop = &model.audio_inputs()[1];
        // Untargeted input is left untouched.
        assert_eq!(mic.volume_percent, Some(50));
        // Targeted input reflects the new level across all three fields.
        assert_eq!(desktop.volume_percent, Some(75));
        assert_eq!(
            desktop.volume_mul,
            Some(crate::domain::volume::percent_to_mul(75))
        );
        assert!(desktop.volume_db.is_some());
    }

    #[test]
    fn set_audio_volume_local_ignores_unknown_input() {
        let mut model = model_with_audio(vec![audio_at("Mic", 50)]);
        // Must not panic or mutate anything for a name that isn't present.
        model.set_audio_volume_local("Nonexistent", 10);
        assert_eq!(model.audio_inputs()[0].volume_percent, Some(50));
    }

    #[test]
    fn scenes_excludes_hidden() {
        let model = model_with_scenes(vec![
            scene("visible_a"),
            hidden_scene("hidden_x"),
            scene("visible_b"),
            hidden_scene("hidden_y"),
        ]);

        let visible: Vec<&str> = model.scenes().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(visible, vec!["visible_a", "visible_b"]);
    }

    #[test]
    fn cursor_stays_zero_when_all_scenes_hidden() {
        let mut model = model_with_scenes(vec![hidden_scene("hidden_a"), hidden_scene("hidden_b")]);
        model.set_panel_cursor(FocusPanel::Scenes, 5); // set an out-of-bounds cursor before clamping
        model.clamp_cursors();

        assert_eq!(model.scenes().len(), 0);
        assert_eq!(model.panel_cursor(FocusPanel::Scenes), 0);
    }

    #[test]
    fn profile_navigation_clamps_and_focuses() {
        let mut model = TuiModel::default();
        model.set_snapshot(ObsSnapshot {
            profiles: vec!["Default".to_string(), "Streaming".to_string()],
            ..Default::default()
        });
        model.focus = FocusPanel::Profiles;

        assert_eq!(model.focused_profile(), Some("Default"));
        model.move_down();
        assert_eq!(model.focused_profile(), Some("Streaming"));
        model.move_down(); // already at last entry; stays put
        assert_eq!(model.focused_profile(), Some("Streaming"));
        model.move_up();
        assert_eq!(model.focused_profile(), Some("Default"));
    }

    fn stats(fps: f64, render_skipped: u64, render_total: u64) -> ObsStats {
        ObsStats {
            active_fps: fps,
            average_frame_render_time_ms: 4.0,
            render_skipped_frames: render_skipped,
            render_total_frames: render_total,
            output_skipped_frames: render_skipped,
            output_total_frames: render_total,
            ..ObsStats::default()
        }
    }

    fn model_with_stats(streaming: bool, stats: ObsStats) -> TuiModel {
        let mut model = TuiModel::default();
        model.set_snapshot(ObsSnapshot {
            streaming,
            stats: Some(stats),
            ..Default::default()
        });
        model.record_metric_sample();
        model
    }

    fn set_stats(model: &mut TuiModel, stats: ObsStats) {
        model.update_snapshot(|snapshot| snapshot.stats = Some(stats));
        model.record_metric_sample();
    }

    #[test]
    fn stream_frame_baseline_latches_on_the_first_sample_of_a_stream() {
        let mut model = model_with_stats(true, stats(60.0, 100, 50_000));

        // The sample that sets the baseline has nothing to measure yet.
        assert_eq!(
            model.metrics.frame_baseline,
            Some(FrameCounters {
                render_skipped: 100,
                render_total: 50_000,
                output_skipped: 100,
                output_total: 50_000,
            })
        );
        assert_eq!(model.stream_frame_drops(), None);

        // Later samples report only what this stream lost, not OBS's
        // since-launch totals.
        set_stats(&mut model, stats(60.0, 103, 50_600));
        let drops = model.stream_frame_drops().expect("per-stream drops");
        assert_eq!(drops.render_skipped, 3);
        assert_eq!(drops.render_total, 600);
    }

    #[test]
    fn stream_frame_baseline_clears_when_the_stream_stops() {
        let mut model = model_with_stats(true, stats(60.0, 0, 1_000));
        assert!(model.metrics.frame_baseline.is_some());

        model.update_snapshot(|snapshot| snapshot.streaming = false);
        model.record_metric_sample();
        assert_eq!(model.metrics.frame_baseline, None);
        assert_eq!(model.stream_frame_drops(), None);

        // Starting a second stream re-baselines against the counters as of
        // that moment rather than reusing the first stream's.
        model.update_snapshot(|snapshot| snapshot.streaming = true);
        set_stats(&mut model, stats(60.0, 7, 9_000));
        assert_eq!(
            model.metrics.frame_baseline.map(|b| b.render_total),
            Some(9_000)
        );
    }

    #[test]
    fn stream_frame_drops_survive_counters_resetting_mid_stream() {
        let mut model = model_with_stats(true, stats(60.0, 40, 90_000));
        // OBS restarted: counters go backwards. Saturating subtraction must
        // not wrap into a nonsense drop count.
        set_stats(&mut model, stats(60.0, 1, 500));
        let drops = model.stream_frame_drops();
        assert!(
            drops.is_none_or(|d| d.render_skipped == 0 && d.render_total == 0),
            "counter reset should read as no measurable drops, got {drops:?}"
        );
    }

    #[test]
    fn not_streaming_never_reports_per_stream_drops() {
        let model = model_with_stats(false, stats(60.0, 5, 1_000));
        assert_eq!(model.metrics.frame_baseline, None);
        assert_eq!(model.stream_frame_drops(), None);
        assert!(!model.streaming());
    }

    #[test]
    fn fps_history_tracks_each_stats_sample() {
        let mut model = model_with_stats(true, stats(60.0, 0, 100));
        set_stats(&mut model, stats(48.5, 0, 200));

        assert_eq!(model.metrics.fps.samples(), [60.0, 48.5]);
    }

    /// State pushes arrive for every mute, volume and scene change, and each
    /// carries the stats of the last poll. Sampling on every push would fill
    /// the sparklines with repeats of one poll.
    #[test]
    fn state_pushes_with_unchanged_stats_add_no_samples() {
        let mut model = model_with_stats(true, stats(60.0, 0, 100));
        for percent in 0..10u8 {
            let mut next = model.snapshot().cloned().unwrap();
            next.audio_inputs = vec![AudioState {
                name: "Mic".into(),
                volume_percent: Some(percent),
                ..AudioState::default()
            }];
            model.apply_snapshot(next);
        }

        assert_eq!(model.metrics.fps.samples(), [60.0]);
        assert_eq!(model.metrics.cpu.samples().len(), 1);
    }

    /// `RollingSeries` owns the trimming, but the model still has to keep
    /// feeding it — this guards the wiring, not the window arithmetic.
    #[test]
    fn metric_history_is_bounded() {
        let mut model = TuiModel::default();
        model.metrics.cpu = (0..40).map(f64::from).collect();
        model.metrics.bitrate = (0..40).map(f64::from).collect();
        model.record_metric_sample();
        assert_eq!(model.metrics.cpu.samples().len(), RollingSeries::CAPACITY);
        assert_eq!(
            model.metrics.bitrate.samples().len(),
            RollingSeries::CAPACITY
        );
    }

    #[test]
    fn scene_collection_navigation_clamps_and_focuses() {
        let mut model = TuiModel::default();
        model.set_snapshot(ObsSnapshot {
            scene_collections: vec!["Podcast".to_string(), "Gaming".to_string()],
            ..Default::default()
        });
        model.focus = FocusPanel::Collections;

        assert_eq!(model.focused_scene_collection(), Some("Podcast"));
        model.move_down();
        assert_eq!(model.focused_scene_collection(), Some("Gaming"));
        model.move_down(); // already at last entry; stays put
        assert_eq!(model.focused_scene_collection(), Some("Gaming"));
        model.move_up();
        assert_eq!(model.focused_scene_collection(), Some("Podcast"));
    }

    #[test]
    fn opening_the_theme_picker_remembers_the_current_theme() {
        let mut model = TuiModel::default();
        let original_theme = model.appearance.theme;

        model.open_theme_picker();

        assert_eq!(model.view, View::Settings);
        assert_eq!(model.theme_picker.origin, Some(original_theme));
        assert_eq!(Some(model.settings_cursor()), original_theme.index());
    }

    /// Previewing then cancelling must leave no trace: the theme goes back and
    /// the "we are previewing" marker is dropped, or the next cancel would
    /// restore a theme from a picker session that ended long ago.
    #[test]
    fn cancelling_the_theme_picker_restores_the_theme_it_opened_with() {
        let mut model = TuiModel::default();
        let original_theme = model.appearance.theme;

        model.open_theme_picker();
        model.nav_down(2);
        assert_ne!(
            model.appearance.theme, original_theme,
            "previewing changes the theme"
        );

        model.cancel_theme_picker();
        assert_eq!(model.appearance.theme, original_theme);
        assert_eq!(model.theme_picker.origin, None);
        assert_eq!(model.view, View::Main);
    }

    #[test]
    fn applying_the_theme_picker_keeps_the_previewed_theme() {
        let mut model = TuiModel::default();
        model.open_theme_picker();
        model.nav_bottom();
        let previewed = model.appearance.theme;

        let chosen = model.apply_theme_picker();

        assert_eq!(chosen, previewed);
        assert_eq!(model.appearance.theme, previewed);
        assert_eq!(model.theme_picker.origin, None);
        assert_eq!(model.view, View::Main);
    }

    /// The same motion means "move the list cursor" on the dashboard and
    /// "move the theme cursor" in the picker, decided in one place.
    #[test]
    fn vertical_motions_follow_the_screen_that_is_up() {
        let mut model = model_with_scenes((0..10).map(|i| scene(&i.to_string())).collect());

        model.nav_down(3);
        assert_eq!(model.panel_cursor(FocusPanel::Scenes), 3);
        assert_eq!(model.settings_cursor(), 0, "the picker is not open");

        model.view = View::Settings;
        model.nav_down(2);
        assert_eq!(model.settings_cursor(), 2);
        assert_eq!(
            model.panel_cursor(FocusPanel::Scenes),
            3,
            "the list cursor stays where it was"
        );

        model.nav_top();
        assert_eq!(model.settings_cursor(), 0);
        model.nav_bottom();
        assert_eq!(model.settings_cursor(), theme::ALL.len() - 1);
    }

    /// Editing the command line re-derives its completions, so no editing key
    /// can leave a menu describing a line that is no longer typed.
    #[test]
    fn editing_the_palette_refreshes_its_completions() {
        let mut model = TuiModel::default();

        model.open_palette(Some(':'), "sce");
        assert_eq!(model.command_palette.input, ":sce");
        assert!(
            model
                .command_palette
                .completions
                .iter()
                .any(|c| c == ":scene"),
            "completions: {:?}",
            model.command_palette.completions
        );

        model.edit_palette(CommandPaletteState::clear_to_prefix);
        assert_eq!(model.command_palette.input, ":");
        assert!(
            model.command_palette.completions.len() > 1,
            "an empty line offers every command"
        );
        assert_eq!(model.command_palette.completion_idx, None);
    }

    /// The configured prompt character is used when a binding does not name
    /// one of its own.
    #[test]
    fn opening_the_palette_falls_back_to_the_configured_prefix() {
        let mut model = TuiModel {
            ..Default::default()
        };
        model.command_palette.prefix = '/';
        model.open_palette(None, "");
        assert_eq!(model.command_palette.input, "/");
        assert!(model.command_palette.active);
    }

    /// Esc snaps the log pane back to the live tail; the automatic clear the
    /// event loop does after every action must not, or the pane would jump
    /// back down on the next keypress and scrollback would be unusable.
    #[test]
    fn cancelling_follows_the_log_tail_again_but_clearing_pending_does_not() {
        let mut model = TuiModel::default();
        for i in 0..20 {
            model.push_log(TuiLogEntry {
                level: LogLevel::Info,
                message: format!("line {i}"),
                target: None,
                timestamp: OffsetDateTime::UNIX_EPOCH,
            });
        }
        model.scroll_logs_up(5, 6);
        model.pending = Pending::G;

        model.clear_pending();
        assert_eq!(model.pending, Pending::None);
        assert_eq!(
            model.logs.scroll(),
            5,
            "still reading scrolled-back history"
        );

        model.cancel();
        assert_eq!(model.logs.scroll(), 0);
    }

    #[test]
    fn revealed_last_result_is_none_without_a_result() {
        let model = TuiModel::default();
        assert_eq!(model.revealed_last_result(3), None);
    }

    #[test]
    fn revealed_last_result_grows_with_ticks_then_settles() {
        let mut model = TuiModel::default();
        model.set_last_result("scene set: Main");

        assert_eq!(model.revealed_last_result(3), Some(""));
        model.anim.tick();
        assert_eq!(model.revealed_last_result(3), Some("sce"));
        model.anim.tick();
        assert_eq!(model.revealed_last_result(3), Some("scene "));
        for _ in 0..10 {
            model.anim.tick();
        }
        assert_eq!(model.revealed_last_result(3), Some("scene set: Main"));
    }

    /// Only a snapshot that actually names a *different* current scene should
    /// light up the scenes panel, and only when it arrives through the daemon
    /// path — seeding a model with `set_snapshot` must stay flash-free.
    #[test]
    fn applying_a_snapshot_flashes_only_when_the_current_scene_changes() {
        fn snapshot_of(scene: &str) -> ObsSnapshot {
            ObsSnapshot {
                current_scene: Some(scene.to_string()),
                ..Default::default()
            }
        }

        let mut model = TuiModel::default();

        model.apply_snapshot(snapshot_of("Intro"));
        assert!(
            model.scene_flash.is_none(),
            "the first snapshot has no previous scene to differ from"
        );

        model.apply_snapshot(snapshot_of("Intro"));
        assert!(model.scene_flash.is_none(), "the scene did not change");

        model.apply_snapshot(snapshot_of("Main"));
        assert_eq!(
            model.scene_flash.as_ref().map(|(name, _)| name.as_str()),
            Some("Main")
        );

        model.scene_flash = None;
        model.set_snapshot(snapshot_of("Outro"));
        assert!(
            model.scene_flash.is_none(),
            "set_snapshot must not flash the scenes panel"
        );
    }

    // --- public API with no other direct test (characterization) ---

    #[test]
    fn nav_up_on_the_dashboard_moves_the_focused_cursor_and_stops_at_zero() {
        let mut model = model_with_scenes(vec![scene("A"), scene("B"), scene("C")]);
        model.set_panel_cursor(FocusPanel::Scenes, 2);

        model.nav_up(1);
        assert_eq!(model.panel_cursor(FocusPanel::Scenes), 1);
        model.nav_up(5);
        assert_eq!(model.panel_cursor(FocusPanel::Scenes), 0);
    }

    #[test]
    fn nav_up_in_settings_previews_the_theme_above() {
        let mut model = TuiModel::default();
        model.open_theme_picker();
        model.preview_theme(2);

        model.nav_up(1);

        assert_eq!(model.settings_cursor(), 1);
        assert_eq!(model.appearance.theme, theme::at(1));
    }

    #[test]
    fn preview_theme_clamps_and_keeps_the_origin_for_cancel() {
        let mut model = TuiModel::default();
        let original = model.appearance.theme;
        model.open_theme_picker();

        model.preview_theme(usize::MAX);
        assert_eq!(model.settings_cursor(), theme::ALL.len() - 1);
        assert_eq!(model.appearance.theme, theme::at(theme::ALL.len() - 1));

        model.cancel_theme_picker();
        assert_eq!(model.appearance.theme, original);
    }

    fn palette_with_completions() -> CommandPaletteState {
        CommandPaletteState {
            active: true,
            input: ":sc".to_string(),
            completions: vec![":scene".to_string(), ":scenes".to_string()],
            completion_idx: None,
            ..CommandPaletteState::default()
        }
    }

    #[test]
    fn cycle_next_starts_at_the_first_completion_and_wraps() {
        let mut palette = palette_with_completions();

        palette.cycle_next();
        assert_eq!(
            (palette.completion_idx, palette.input.as_str()),
            (Some(0), ":scene")
        );
        palette.cycle_next();
        palette.cycle_next();
        assert_eq!(
            (palette.completion_idx, palette.input.as_str()),
            (Some(0), ":scene")
        );
    }

    #[test]
    fn cycle_prev_starts_at_the_last_completion_and_wraps() {
        let mut palette = palette_with_completions();

        palette.cycle_prev();
        assert_eq!(
            (palette.completion_idx, palette.input.as_str()),
            (Some(1), ":scenes")
        );
        palette.cycle_prev();
        palette.cycle_prev();
        assert_eq!(
            (palette.completion_idx, palette.input.as_str()),
            (Some(1), ":scenes")
        );
    }

    #[test]
    fn cycling_without_completions_changes_nothing() {
        let mut palette = CommandPaletteState {
            input: ":x".to_string(),
            ..palette_with_completions()
        };
        palette.completions.clear();

        palette.cycle_next();
        palette.cycle_prev();

        assert_eq!(
            (palette.completion_idx, palette.input.as_str()),
            (None, ":x")
        );
    }

    #[test]
    fn panel_len_counts_each_list_and_hides_hidden_scenes() {
        let mut model = TuiModel::default();
        model.set_snapshot(ObsSnapshot {
            scenes: vec![scene("A"), hidden_scene("B")],
            audio_inputs: vec![audio_at("Mic", 50)],
            profiles: vec!["Default".to_string(), "Streaming".to_string()],
            scene_collections: vec!["Podcast".to_string()],
            ..Default::default()
        });

        assert_eq!(model.panel_len(FocusPanel::Scenes), 1);
        assert_eq!(model.panel_len(FocusPanel::Audio), 1);
        assert_eq!(model.panel_len(FocusPanel::Profiles), 2);
        assert_eq!(model.panel_len(FocusPanel::Collections), 1);
    }

    #[test]
    fn focused_rows_are_none_without_a_snapshot() {
        let model = TuiModel::default();
        assert!(model.focused_scene().is_none());
        assert!(model.focused_audio().is_none());
        for panel in FocusPanel::ALL {
            assert_eq!(model.panel_len(panel), 0);
        }
    }

    #[test]
    fn focused_rows_follow_the_cursors() {
        let mut model = TuiModel::default();
        model.set_snapshot(ObsSnapshot {
            scenes: vec![scene("A"), scene("B")],
            audio_inputs: vec![audio_at("Mic", 50), audio_at("Desktop", 80)],
            ..Default::default()
        });
        model.set_panel_cursor(FocusPanel::Scenes, 1);
        model.set_panel_cursor(FocusPanel::Audio, 1);

        assert_eq!(model.focused_scene().map(|s| s.name.as_str()), Some("B"));
        assert_eq!(
            model.focused_audio().map(|a| a.name.as_str()),
            Some("Desktop")
        );
    }

    #[test]
    fn rich_ui_needs_both_icons_and_advanced_ui() {
        let mut model = TuiModel::default();
        for (show_icons, advanced_ui, rich) in [
            (true, true, true),
            (true, false, false),
            (false, true, false),
            (false, false, false),
        ] {
            model.appearance.show_icons = show_icons;
            model.appearance.advanced_ui = advanced_ui;
            assert_eq!(
                model.rich_ui(),
                rich,
                "icons={show_icons} advanced={advanced_ui}"
            );
            assert_eq!(model.symbol("●", "*"), if rich { "●" } else { "*" });
        }
    }

    // --- the picker's hidden count, pinned beside the daemon's (T-012) ---
    //
    // The picker counts *entries* that match a scene; the daemon counts
    // *scenes* (`server::commands::scenes_hidden_by`).

    /// A meter reading belongs to an input; once the input is gone from the
    /// snapshot (removed or renamed in OBS) its reading must go too, or the
    /// map grows for as long as the TUI runs.
    #[test]
    fn meters_for_inputs_no_longer_in_the_snapshot_are_dropped() {
        let mut model = model_with_audio(vec![audio_at("Mic", 50), audio_at("Desktop", 50)]);
        model.record_meter_level("Mic".to_string(), 0.5);
        model.record_meter_level("Desktop".to_string(), 0.5);

        model.set_snapshot(ObsSnapshot {
            audio_inputs: vec![audio_at("Desktop", 50)],
            ..Default::default()
        });

        assert_eq!(model.meter("Mic"), None);
        assert!(model.meter("Desktop").is_some());
    }
}
