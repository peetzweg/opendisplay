//! The frame rate a stream really runs at, which is what `streamConfig`
//! announces (PROTOCOL.md §6.2), and the schedule that holds it. No Windows
//! API, so it unit-tests anywhere.

use std::time::{Duration, Instant};

/// The rate to capture, encode and announce: the plan's, but never above the
/// streamed monitor's refresh (Desktop Duplication delivers at most one
/// image per refresh) nor above the encoder's own limit. `None`, 0 or 1:
/// not known, no limit (Windows reports 0 or 1 for "hardware default").
pub fn stream_fps(plan: u32, refresh: Option<u32>, encoder: Option<u32>) -> u32 {
    [refresh, encoder]
        .into_iter()
        .flatten()
        .filter(|&f| f > 1)
        .fold(plan, u32::min)
        .max(1)
}

/// The frame rate cap as a schedule, not a pause after each frame. A
/// display that refreshes at the stream's rate delivers its frames right
/// when they are due, a little early as often as late: one that is early by
/// less than a quarter interval is taken at once, and the schedule moves on
/// by exactly one interval. Waiting out the rest of the interval instead
/// (and counting the next one from there) fell further behind with every
/// frame, until one was skipped: about 45 fps of a 60 fps desktop.
pub struct Schedule {
    interval: Duration,
    slack: Duration,
    next_due: Instant,
}

impl Schedule {
    pub fn new(interval: Duration, now: Instant) -> Self {
        Self {
            interval,
            slack: interval / 4,
            next_due: now,
        }
    }

    /// The earliest time the next frame may be taken.
    pub fn earliest(&self) -> Instant {
        self.next_due
            .checked_sub(self.slack)
            .unwrap_or(self.next_due)
    }

    /// A frame was taken at `now`. On schedule: one interval on. Late by
    /// more than the slack (the desktop was idle, or is slower than the
    /// stream): start over from now.
    pub fn took(&mut self, now: Instant) {
        self.next_due = (self.next_due + self.interval).max(now + self.interval - self.slack);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames taken in two seconds of a 60 Hz desktop streamed at 60 fps,
    /// capped by a pause of one interval after each frame taken (`pause`,
    /// the earlier rule) or by the schedule. Frames arrive every interval,
    /// give or take 0.3 ms; the capture call returns at once when one
    /// arrives, else oversleeps its timeout by `late`, as a coarse Windows
    /// timer does.
    fn taken(late: Duration, pause: bool) -> u32 {
        let interval = Duration::from_secs_f64(1.0 / 60.0);
        let start = Instant::now();
        let mut rng = crate::Rng::new(7);
        let mut arrival = |k: u32| {
            start + interval * k + Duration::from_micros(rng.below(600))
                - Duration::from_micros(300)
        };
        let mut schedule = Schedule::new(interval, start);
        let mut paused_until = start;
        let (mut t, mut k, mut dirty, mut n) = (start, 1, false, 0);
        let mut next = arrival(k);
        while t < start + Duration::from_secs(2) {
            let due = if pause {
                paused_until
            } else {
                schedule.earliest()
            };
            let timeout = due.max(t + Duration::from_millis(1)) + late;
            if next <= timeout {
                t = t.max(next);
                dirty = true;
                k += 1;
                next = arrival(k);
            } else {
                t = timeout;
            }
            if dirty && t >= due {
                dirty = false;
                n += 1;
                paused_until = t.max(paused_until) + interval;
                schedule.took(t);
            }
        }
        n
    }

    #[test]
    fn a_60_hz_desktop_streams_at_60_fps() {
        for late in [0, 2, 5].map(Duration::from_millis) {
            let now = taken(late, false);
            assert!(now >= 118, "{late:?}: {now} frames in 2 s");
        }
        // The pause fell behind once the timer oversleeps: 54 and 50 fps.
        assert!(taken(Duration::from_millis(2), true) < 110);
        assert!(taken(Duration::from_millis(5), true) < 110);
    }

    #[test]
    fn a_late_frame_restarts_the_schedule() {
        let t = Instant::now();
        let i = Duration::from_millis(16);
        let mut s = Schedule::new(i, t);
        s.took(t);
        assert_eq!(s.earliest(), t + i - i / 4);
        // Taken 100 ms late (an idle desktop): no burst to catch up.
        s.took(t + Duration::from_millis(100));
        assert_eq!(s.earliest(), t + Duration::from_millis(100) + i / 2);
    }

    #[test]
    fn the_plan_rate_when_nothing_is_slower() {
        assert_eq!(stream_fps(60, Some(60), None), 60);
        assert_eq!(stream_fps(60, Some(144), None), 60);
        assert_eq!(stream_fps(60, None, None), 60);
    }

    #[test]
    fn never_above_the_monitor_refresh() {
        // A Linux or Windows receiver on a 120/144 Hz panel gets a 120 plan,
        // but every virtual display mode runs at 60 Hz.
        assert_eq!(stream_fps(120, Some(60), None), 60);
        assert_eq!(stream_fps(144, Some(59), None), 59);
    }

    #[test]
    fn never_above_the_encoder() {
        // The software encoder's cap.
        assert_eq!(stream_fps(60, Some(60), Some(30)), 30);
        assert_eq!(stream_fps(120, Some(144), Some(30)), 30);
        // A battery-saver plan is already below it.
        assert_eq!(stream_fps(30, Some(60), Some(30)), 30);
    }

    #[test]
    fn unknown_limits_change_nothing() {
        assert_eq!(stream_fps(60, Some(0), Some(0)), 60);
        assert_eq!(stream_fps(60, Some(1), None), 60);
        assert_eq!(stream_fps(0, None, None), 1);
    }
}
