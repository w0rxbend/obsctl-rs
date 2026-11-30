//! The event loop: terminal input, daemon messages and redraws.

use std::path::Path;
use std::time::Duration;

use crossterm::event::{Event, EventStream, KeyEventKind};
use futures_util::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use rust_i18n::t;
use time::OffsetDateTime;
use tokio::sync::mpsc;

use super::frame_scheduler::FrameScheduler;
use super::options::TuiOptions;
use super::tasks::spawn_volume_debouncer;
use crate::error::Result;
use crate::ipc::protocol::{LogLevel, ServerMessage};
use crate::tui::appearance::AppearancePrefs;
use crate::tui::event_applier::{Redraw, apply_server_message};
use crate::tui::gateway::session::{SessionForwarder, TuiEventSession};
use crate::tui::hitboxes::Hitboxes;
use crate::tui::input::handle_key;
use crate::tui::model::{TuiLogEntry, TuiModel};
use crate::tui::mouse;
use crate::tui::render::render;
use crate::tui::update::{ActionCtx, ActionOutcome, handle_action};

/// The channels the event loop selects over, opened together by
/// [`start_session`] because they are only meaningful as a set.
struct LoopChannels {
    /// Feeds `ipc_rx`; a reconnect hands it the new session.
    forwarder: SessionForwarder,
    ipc_rx: mpsc::Receiver<std::result::Result<ServerMessage, String>>,
    /// Desired volume per input, drained by the debouncer task.
    vol_tx: mpsc::UnboundedSender<(String, u8)>,
    /// What the debouncer made of each `set_volume` it ended up sending.
    status_rx: mpsc::Receiver<String>,
}

/// Build the model, open the channels, start the background tasks, and make
/// the first attempt at reaching the daemon.
///
/// Split out so that [`run_loop`]'s body is the loop and nothing else — the
/// setup shares nothing with the per-event policy below it beyond what it
/// returns here.
async fn start_session(options: &TuiOptions, socket_path: &Path) -> (TuiModel, LoopChannels) {
    let mut model = TuiModel::with_appearance(AppearancePrefs {
        theme: options.theme,
        show_icons: options.show_icons,
        advanced_ui: options.advanced_ui,
    });
    model.command_palette.prefix = options.palette_prefix;
    if let Some(id) = &options.unknown_theme {
        model.push_log(TuiLogEntry::warning(t!("tui.theme.unknown", id = id)));
    }

    let (ipc_tx, ipc_rx) = mpsc::channel::<std::result::Result<ServerMessage, String>>(64);
    let forwarder = SessionForwarder::new(ipc_tx);

    // Volume changes are applied to the model optimistically on every keypress
    // and the latest target per input is forwarded to a background debouncer,
    // so the event loop never blocks on the IPC/OBS round-trip and OBS isn't
    // flooded with intermediate steps during a rapid up/down burst. The
    // debouncer reports each command's outcome back through `status_rx`.
    let (vol_tx, vol_rx) = mpsc::unbounded_channel::<(String, u8)>();
    let (status_tx, status_rx) = mpsc::channel::<String>(16);
    spawn_volume_debouncer(socket_path.to_path_buf(), vol_rx, status_tx);

    match TuiEventSession::connect(socket_path).await {
        Ok(session) => {
            model.daemon_link.mark_connected();
            forwarder.forward(session);
        }
        Err(e) => report_connect_failure(&mut model, e),
    }

    (
        model,
        LoopChannels {
            forwarder,
            ipc_rx,
            vol_tx,
            status_rx,
        },
    )
}

/// Starting with no daemon is normal — the TUI shows a "daemon unavailable"
/// screen and a click retries — so the failure is reported in both places the
/// user looks (the status line and the log pane) rather than aborting startup.
fn report_connect_failure(model: &mut TuiModel, error: impl std::fmt::Display) {
    model.daemon_link.mark_disconnected();
    let msg = t!("tui.session.cannot_connect", error = error.to_string()).into_owned();
    model.set_error(msg.clone());
    model.push_log(TuiLogEntry {
        level: LogLevel::Error,
        message: msg,
        target: None,
        timestamp: OffsetDateTime::now_utc(),
    });
}

/// What one pass through the event loop decided.
///
/// Each `tokio::select!` arm answers with a value and the loop itself has one
/// exit. A `return` from inside an arm, two levels down inside a macro, is easy
/// to miss when reading for "how does this loop end?".
enum Flow {
    /// Keep going. `redraw` is this arm's answer to the loop's one redraw
    /// question, asked and acted on in a single place at the bottom.
    Continue { redraw: bool },
    /// Leave the TUI with this process exit code.
    Quit(i32),
}

impl Flow {
    pub(super) fn redraw() -> Self {
        Self::Continue { redraw: true }
    }

    pub(super) fn idle() -> Self {
        Self::Continue { redraw: false }
    }

    pub(super) fn redraw_if(redraw: bool) -> Self {
        Self::Continue { redraw }
    }
}

pub(super) async fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    socket_path: &Path,
    options: &TuiOptions,
) -> Result<i32> {
    let config_path = options.config_path.clone();
    let refresh = Duration::from_millis(options.refresh_ms.max(50));
    // Where the last frame put each panel; mouse events resolve against it.
    let mut hits = Hitboxes::default();

    let (mut model, mut channels) = start_session(options, socket_path).await;

    let mut events = EventStream::new();
    let mut ticker = tokio::time::interval(refresh);
    let mut frames = FrameScheduler::new(FrameScheduler::MIN_INTERVAL);

    loop {
        let frame_deadline = frames.deadline();
        let flow = tokio::select! {
            _ = ticker.tick() => {
                model.anim.tick();
                Flow::redraw()
            }

            // `channels.forwarder` holds the sender for as long as this loop
            // runs, so the channel never closes; the pattern only says so.
            Some(forwarded) = channels.ipc_rx.recv() => {
                match forwarded {
                    Ok(msg) => Flow::redraw_if(apply_server_message(&mut model, msg) == Redraw::Yes),
                    Err(e) => {
                        model.daemon_link.mark_disconnected();
                        model.set_error(
                            t!("tui.session.daemon_disconnected", error = e).into_owned(),
                        );
                        Flow::redraw()
                    }
                }
            }

            // A frame was held back by the minimum interval; wake to draw it.
            _ = tokio::time::sleep_until(frame_deadline.unwrap_or_else(std::time::Instant::now).into()),
                if frame_deadline.is_some() => Flow::idle(),

            maybe_status = channels.status_rx.recv() => {
                match maybe_status {
                    Some(status) => {
                        model.set_last_result(status);
                        Flow::redraw()
                    }
                    None => Flow::idle(),
                }
            }

            maybe_event = events.next() => {
                let ctx = ActionCtx {
                    socket_path,
                    config_path: config_path.as_deref(),
                    session: &channels.forwarder,
                    vol_tx: &channels.vol_tx,
                    hits: &hits,
                };
                handle_terminal_event(maybe_event, &mut model, &ctx).await
            }
        };

        // One redraw rule, in one place: the arms decide *whether* the screen
        // changed, and only this line puts a frame on it.
        match flow {
            Flow::Quit(code) => return Ok(code),
            Flow::Continue { redraw } => {
                if redraw {
                    frames.mark_dirty();
                }
                if frames.take_frame(std::time::Instant::now()) {
                    draw(terminal, &model, &mut hits)?;
                }
            }
        }
    }
}

/// Turn one event from the terminal into the loop's next step.
///
/// Keeps the loop body flat: the nesting of "which event, then which action,
/// then what did the action say" lives here rather than three levels deep
/// inside the `select!` macro.
async fn handle_terminal_event(
    event: Option<std::io::Result<Event>>,
    model: &mut TuiModel,
    ctx: &ActionCtx<'_>,
) -> Flow {
    let event = match event {
        // A resize changes nothing in the model, but the frame that was drawn
        // for the old size no longer fits it.
        Some(Ok(Event::Resize(_, _))) => return Flow::redraw(),
        // The terminal's event stream ended or broke: nobody is left to drive
        // the TUI, so stop with a failure code.
        None | Some(Err(_)) => return Flow::Quit(1),
        Some(Ok(event)) => event,
    };

    let action = match event {
        Event::Key(key) if key.kind == KeyEventKind::Press => handle_key(model, key),
        Event::Mouse(m) => mouse::handle_mouse(model, ctx.hits, m),
        _ => None,
    };

    // A key that is bound to nothing leaves the screen exactly as it was.
    let Some(action) = action else {
        return Flow::idle();
    };

    match handle_action(action, model, ctx).await {
        ActionOutcome::Quit => Flow::Quit(0),
        ActionOutcome::Status(status) => {
            model.set_last_result(status);
            Flow::redraw()
        }
        ActionOutcome::Continue => Flow::redraw(),
    }
}

/// Render a frame and remember where it put things, so the next mouse event
/// has something to hit-test against.
pub(super) fn draw(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    model: &TuiModel,
    hits: &mut Hitboxes,
) -> Result<()> {
    let span = tracing::debug_span!("tui.draw");
    let _entered = span.enter();
    terminal.draw(|f| *hits = render(f, model))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::model::StatusSeverity;

    /// "Cannot connect to daemon: ..." does not start with "error", and no
    /// uk string does, so a text prefix cannot carry the severity.
    #[test]
    fn a_connect_failure_is_an_error_line_whatever_its_wording() {
        let mut model = TuiModel::default();
        report_connect_failure(&mut model, "connection refused");
        assert_eq!(model.status_severity(), Some(StatusSeverity::Error));
    }
}
