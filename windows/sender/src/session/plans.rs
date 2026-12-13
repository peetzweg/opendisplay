//! Which desktop plan to prepare the display for, and when.
//!
//! Three facts, kept apart: the plan the receiver last asked for
//! (`wanted`), the plan the display was last set up for (`display`, also
//! by work that was then discarded), and the plan the pipeline streams
//! (`running`). The invariant: `running` is `None` or `wanted`. Whatever
//! order hellos, finished preparations and pipeline stops arrive in,
//! `next` keeps scheduling work until `running == wanted`.

use std::time::{Duration, Instant};

pub struct Plans<P> {
    /// How long a new plan must hold before the display changes for it.
    delay: Duration,
    wanted: Option<P>,
    since: Instant,
    display: Option<P>,
    preparing: Option<P>,
    running: Option<P>,
    retry: Option<Instant>,
}

impl<P: Copy + PartialEq> Plans<P> {
    pub fn new(delay: Duration) -> Self {
        Self {
            delay,
            wanted: None,
            since: Instant::now(),
            display: None,
            preparing: None,
            running: None,
            retry: None,
        }
    }

    /// A hello asked for `p`. True if the running pipeline must stop: it
    /// streams another plan.
    pub fn hello(&mut self, p: P, now: Instant) -> bool {
        if self.wanted != Some(p) {
            self.wanted = Some(p);
            self.since = now;
        }
        let stop = self.running.is_some_and(|r| r != p);
        if stop {
            self.running = None;
        }
        stop
    }

    /// The plan to prepare now, if any. The display changes only once a new
    /// plan held for the delay (the first plan and a return to the one the
    /// display already has go at once), one preparation at a time.
    pub fn next(&mut self, now: Instant) -> Option<P> {
        let w = self.wanted?;
        let due = self.preparing.is_none()
            && self.running != Some(w)
            && self.retry.is_none_or(|t| now >= t)
            && (self.display.is_none()
                || self.display == Some(w)
                || now >= self.since + self.delay);
        if !due {
            return None;
        }
        self.preparing = Some(w);
        self.retry = None;
        Some(w)
    }

    /// The display is set up for `p`. True if a pipeline is to stream it:
    /// it is still what the receiver wants. Otherwise the work is discarded
    /// and `next` prepares the wanted plan.
    pub fn prepared(&mut self, p: P) -> bool {
        self.preparing = None;
        self.display = Some(p);
        let start = self.wanted == Some(p);
        if start {
            self.running = Some(p);
        }
        start
    }

    /// The pipeline stopped on its own (a capture failure, an unlock): the
    /// display is prepared again at `retry`.
    pub fn stopped(&mut self, retry: Instant) {
        self.running = None;
        self.retry = Some(retry);
    }

    /// When `next` may next have work, for the event loop's timeout.
    pub fn deadline(&self) -> Option<Instant> {
        let w = self.wanted?;
        if self.preparing.is_some() || self.running == Some(w) {
            return None;
        }
        let settle =
            (self.display.is_some() && self.display != Some(w)).then_some(self.since + self.delay);
        match (settle, self.retry) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    #[cfg(test)]
    pub fn running(&self) -> Option<P> {
        self.running
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: Duration = Duration::from_millis(300);

    /// Drive `next`/`prepared` as the session does, the preparation taking
    /// no time.
    fn settle(p: &mut Plans<u32>, now: Instant) -> Option<u32> {
        while let Some(x) = p.next(now) {
            p.prepared(x);
        }
        p.running()
    }

    #[test]
    fn the_first_plan_streams_at_once() {
        let t = Instant::now();
        let mut p = Plans::new(D);
        assert!(!p.hello(320, t));
        assert_eq!(settle(&mut p, t), Some(320));
    }

    #[test]
    fn a_plan_discarded_while_preparing_is_prepared_again_when_asked_for() {
        let t = Instant::now();
        let mut p = Plans::new(D);
        p.hello(320, t);
        assert_eq!(p.next(t), Some(320));
        p.hello(160, t + Duration::from_millis(70));
        assert!(!p.prepared(320), "160 is wanted now");
        p.hello(320, t + Duration::from_millis(285));
        assert_eq!(p.next(t + Duration::from_millis(285)), Some(320));
        assert!(p.prepared(320));
        assert_eq!(p.running(), Some(320));
    }

    #[test]
    fn a_change_and_back_during_a_preparation_streams_again() {
        let t = Instant::now();
        let mut p = Plans::new(D);
        p.hello(320, t);
        settle(&mut p, t);
        assert!(p.hello(160, t), "a new plan stops the old stream");
        let later = t + D;
        assert_eq!(p.next(later), Some(160));
        p.hello(320, later + Duration::from_millis(70));
        assert!(!p.prepared(160));
        p.hello(160, later + Duration::from_millis(280));
        assert_eq!(
            settle(&mut p, later + Duration::from_millis(280)),
            Some(160)
        );
    }

    #[test]
    fn a_new_plan_waits_for_the_flurry_to_settle() {
        let t = Instant::now();
        let mut p = Plans::new(D);
        p.hello(320, t);
        settle(&mut p, t);
        p.hello(160, t);
        assert_eq!(p.next(t + D / 2), None);
        assert_eq!(p.deadline(), Some(t + D));
        assert_eq!(settle(&mut p, t + D), Some(160));
    }

    #[test]
    fn a_stopped_pipeline_is_prepared_again_once_the_retry_is_due() {
        let t = Instant::now();
        let mut p = Plans::new(D);
        p.hello(320, t);
        settle(&mut p, t);
        p.stopped(t + D);
        assert_eq!(p.next(t), None);
        assert_eq!(settle(&mut p, t + D), Some(320));
    }

    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) % n
        }
    }

    /// Hellos for a few plans, preparations finishing late, pipeline
    /// failures and resumes, and time passing, in any order. After every
    /// step the pipeline streams nothing or the wanted plan; once events
    /// stop, it streams the wanted plan.
    #[test]
    fn the_pipeline_streams_the_wanted_plan_in_any_order_of_events() {
        for seed in 1..=500u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let mut now = Instant::now();
            let mut p = Plans::new(D);
            let mut job: Option<u32> = None;
            let mut wanted = None;
            let mut log = Vec::new();
            for _ in 0..60 {
                let e = rng.below(6);
                log.push(e);
                match e {
                    0 | 1 => {
                        let w = [160, 320, 640][rng.below(3) as usize];
                        wanted = Some(w);
                        p.hello(w, now);
                    }
                    2 => {
                        if let Some(x) = job.take() {
                            p.prepared(x);
                        }
                    }
                    3 => p.stopped(now + Duration::from_millis(rng.below(600))),
                    4 => now += Duration::from_millis(rng.below(400)),
                    _ => {}
                }
                if job.is_none() {
                    job = p.next(now);
                }
                let r = p.running();
                assert!(r.is_none() || r == wanted, "seed {seed}, events {log:?}");
            }
            if let Some(x) = job.take() {
                p.prepared(x);
            }
            now += D + Duration::from_secs(1);
            assert_eq!(settle(&mut p, now), wanted, "seed {seed}, events {log:?}");
        }
    }
}
