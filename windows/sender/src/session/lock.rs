//! Whether a locked Windows still shows the desktop on the receiver.
//!
//! The invariant: while Windows is locked, the last video frame the writer
//! put on the wire is the black frame, or the session ends. A running
//! pipeline gets `deadline` to send that frame; with none running nothing
//! would, so the session ends at once. Only confirmed writes count: a black
//! frame that was encoded but dropped or still queued shows nothing.

use std::time::{Duration, Instant};

pub struct LockWatch {
    deadline: Duration,
    locked_since: Option<Instant>,
    showing_desktop: bool,
}

impl LockWatch {
    pub fn new(deadline: Duration) -> Self {
        Self {
            deadline,
            locked_since: None,
            showing_desktop: false,
        }
    }

    /// The writer put a video frame on the wire: the black frame or not.
    pub fn written(&mut self, black: bool) {
        self.showing_desktop = !black;
    }

    /// Windows is `locked` at `now`, with a pipeline running or not. True
    /// if the session must end.
    pub fn check(&mut self, locked: bool, pipeline: bool, now: Instant) -> bool {
        if !locked {
            self.locked_since = None;
            return false;
        }
        let since = *self.locked_since.get_or_insert(now);
        self.showing_desktop && (!pipeline || now >= since + self.deadline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: Duration = Duration::from_millis(1500);

    #[test]
    fn a_lock_with_no_pipeline_ends_a_session_that_shows_the_desktop() {
        let t = Instant::now();
        let mut w = LockWatch::new(D);
        w.written(false);
        assert!(w.check(true, false, t));
    }

    #[test]
    fn a_running_pipeline_gets_the_deadline_for_its_black_frame() {
        let t = Instant::now();
        let mut w = LockWatch::new(D);
        w.written(false);
        assert!(!w.check(true, true, t));
        assert!(!w.check(true, true, t + D / 2));
        w.written(true);
        assert!(!w.check(true, true, t + D * 2));
        assert!(!w.check(true, false, t + D * 2), "black, between pipelines");
    }

    #[test]
    fn a_black_frame_that_never_went_out_does_not_count() {
        let t = Instant::now();
        let mut w = LockWatch::new(D);
        w.written(false);
        w.check(true, true, t);
        assert!(w.check(true, true, t + D));
    }

    #[test]
    fn a_desktop_image_written_during_the_lock_is_caught() {
        let t = Instant::now();
        let mut w = LockWatch::new(D);
        w.written(true);
        w.check(true, true, t);
        w.written(false);
        assert!(w.check(true, true, t + D));
    }

    #[test]
    fn nothing_shown_yet_shows_no_desktop() {
        let mut w = LockWatch::new(D);
        assert!(!w.check(true, false, Instant::now() + D * 4));
    }

    /// Lock and unlock, pipelines starting and stopping (resizes, reverts,
    /// failures, retries), black and desktop frames written or never
    /// written (a stalled writer, a dropped retry), and time passing, in any
    /// order. The session loop checks at least every `POLL`. After every
    /// step: a session still open while Windows has been locked longer than
    /// the deadline plus one poll shows black.
    #[test]
    fn a_locked_windows_never_shows_the_desktop_for_long_in_any_order_of_events() {
        const POLL: Duration = Duration::from_millis(250);
        for seed in 1..=2000u64 {
            let mut rng = crate::Rng::new(seed);
            let mut now = Instant::now();
            let mut w = LockWatch::new(D);
            let (mut locked, mut locked_at) = (false, now);
            let (mut pipeline, mut showing_desktop) = (false, false);
            let mut log = Vec::new();
            for _ in 0..80 {
                let e = rng.below(8);
                log.push(e);
                match e {
                    0 => {
                        if !locked {
                            locked_at = now;
                        }
                        locked = true;
                    }
                    1 => locked = false,
                    2 => pipeline = true,
                    3 => pipeline = false,
                    4 => showing_desktop = false,
                    5 => showing_desktop = true,
                    _ => {}
                }
                match e {
                    4 => w.written(true),
                    5 => w.written(false),
                    _ => {}
                }
                // Time passes, checked at least every poll.
                let mut left = Duration::from_millis(rng.below(700));
                let mut closed = w.check(locked, pipeline, now);
                while !closed && !left.is_zero() {
                    let step = left.min(POLL);
                    now += step;
                    left -= step;
                    closed = w.check(locked, pipeline, now);
                }
                if closed {
                    assert!(locked && showing_desktop, "seed {seed}, events {log:?}");
                    break;
                }
                let long = locked && now >= locked_at + D + POLL;
                assert!(!(long && showing_desktop), "seed {seed}, events {log:?}");
            }
        }
    }
}
