//! When the event loop may put a frame on screen.

use std::time::{Duration, Instant};

/// A dirty flag plus a minimum interval between frames: a burst of events
/// marks the screen dirty many times but draws it at most once per
/// interval. Nothing is lost by waiting, because the loop's ticker fires
/// at least every refresh interval and draws whatever is still dirty.
#[derive(Debug)]
pub(super) struct FrameScheduler {
    dirty: bool,
    last_frame: Option<Instant>,
    min_interval: Duration,
}

impl FrameScheduler {
    /// About 60 frames a second.
    pub(super) const MIN_INTERVAL: Duration = Duration::from_millis(16);

    pub(super) fn new(min_interval: Duration) -> Self {
        Self {
            dirty: true,
            last_frame: None,
            min_interval,
        }
    }

    pub(super) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// When the pending frame may be drawn, if one is pending: the loop
    /// sleeps until then, so the last change of a burst is not left waiting
    /// for the ticker.
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.dirty.then(|| {
            self.last_frame
                .map_or_else(Instant::now, |last| last + self.min_interval)
        })
    }

    /// Whether to draw at `now`. Returning `true` records the frame.
    pub(super) fn take_frame(&mut self, now: Instant) -> bool {
        let due = self
            .last_frame
            .is_none_or(|last| now.duration_since(last) >= self.min_interval);
        if !(self.dirty && due) {
            return false;
        }
        self.dirty = false;
        self.last_frame = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_inside_one_interval_draws_once() {
        let start = Instant::now();
        let mut frames = FrameScheduler::new(Duration::from_millis(16));
        assert!(frames.take_frame(start), "the first frame draws at once");
        for ms in 1..10 {
            frames.mark_dirty();
            assert!(!frames.take_frame(start + Duration::from_millis(ms)));
        }
        assert!(
            frames.take_frame(start + Duration::from_millis(16)),
            "still dirty once the interval is up"
        );
    }

    #[test]
    fn a_pending_frame_is_due_one_interval_after_the_last() {
        let start = Instant::now();
        let mut frames = FrameScheduler::new(Duration::from_millis(16));
        assert!(frames.take_frame(start));
        assert_eq!(frames.deadline(), None, "nothing pending");
        frames.mark_dirty();
        assert_eq!(frames.deadline(), Some(start + Duration::from_millis(16)));
    }

    #[test]
    fn a_clean_screen_is_not_redrawn() {
        let start = Instant::now();
        let mut frames = FrameScheduler::new(Duration::from_millis(16));
        assert!(frames.take_frame(start));
        assert!(!frames.take_frame(start + Duration::from_secs(1)));
    }
}
