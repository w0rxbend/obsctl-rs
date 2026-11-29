//! The startup splash, shown until it times out or a key is pressed.

use std::time::Duration;

use crossterm::event::{Event, EventStream, KeyEventKind, MouseEventKind};
use futures_util::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::domain::result::Result;
use crate::tui::theme::Theme;
use crate::tui::widgets;

/// Total time the startup splash is shown, unless skipped by a keypress.
const SPLASH_DURATION: Duration = Duration::from_millis(2000);

const SPLASH_FRAME_INTERVAL: Duration = Duration::from_millis(50);

/// Show the animated "obsctl" splash for `SPLASH_DURATION`, or until the
/// user presses any key.
pub(super) async fn run_splash(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    events: &mut EventStream,
    theme: Theme,
    show_icons: bool,
    advanced_ui: bool,
) -> Result<()> {
    let total_frames =
        (SPLASH_DURATION.as_millis() / SPLASH_FRAME_INTERVAL.as_millis().max(1)) as u64;
    let mut ticker = tokio::time::interval(SPLASH_FRAME_INTERVAL);
    let mut frame = 0u64;

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                terminal.draw(|f| {
                    widgets::fill_background(f, theme);
                    widgets::splash::render_with_appearance(
                        f,
                        theme,
                        frame,
                        total_frames,
                        show_icons,
                        advanced_ui,
                    );
                })?;
                if frame >= total_frames {
                    return Ok(());
                }
                frame += 1;
            }
            maybe_event = events.next() => {
                match maybe_event {
                    Some(Ok(Event::Key(key))) if key.kind == KeyEventKind::Press => return Ok(()),
                    Some(Ok(Event::Mouse(m))) if matches!(m.kind, MouseEventKind::Down(_)) => {
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
    }
}
