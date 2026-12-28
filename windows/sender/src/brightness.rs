//! A receiver's backlight, set from this PC (PROTOCOL.md 6.9), as the Mac
//! sender does it (`Mac/SenderBrightness.swift`, `Shared/BrightnessRules.swift`).
//! No Windows API here: the rules are tested with a clock of their own.
//!
//! Two parties meet in [`Desk`]: the app, which shows a slider for each
//! receiver and takes the level the user picks, and the receiver's session,
//! which sends that level and hears what the receiver reports. A receiver is
//! known by its id (`hello.id`), the same over the cable and Wi-Fi.
//!
//! * **The level shown** is what the slider stands at: the receiver's own
//!   level from its `hello` and its reports, and at once any level picked
//!   here. `None` while the receiver does not offer backlight control.
//! * **The desk level** is the last level picked here. It is sent again as
//!   the first `brightness` of every new connection, so the device returns
//!   to it after each lock. Only a pick here changes it: a report never
//!   does, or auto-brightness and the receiver's own restore would
//!   overwrite it.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// After a level picked here, the receiver's reports are not shown for this
/// long: a late echo of an older step would pull the slider back during a
/// drag.
pub const ECHO_WINDOW: Duration = Duration::from_millis(600);

/// Levels are sent at most this often, the last one of a burst always: a
/// slider drag must not queue every step behind video frames, which share
/// the stream (PROTOCOL.md 6.3).
pub const SEND_INTERVAL: Duration = Duration::from_millis(66);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Entry {
    /// What the slider shows; `None`: not offered now.
    shown: Option<f64>,
    /// The desk level, and how many times it was picked (so a session
    /// notices a pick of the same level again).
    desk: Option<(f64, u64)>,
    picked_at: Option<Instant>,
}

impl Entry {
    fn echoing(&self, now: Instant) -> bool {
        self.picked_at
            .is_some_and(|t| now.saturating_duration_since(t) < ECHO_WINDOW)
    }
}

/// The backlight of every receiver, by receiver id.
#[derive(Default)]
pub struct Desk {
    entries: Mutex<BTreeMap<String, Entry>>,
    /// Told when what a slider shows changed by the receiver's doing.
    watcher: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

/// The one the app and its sessions share.
pub fn desk() -> &'static Desk {
    static DESK: std::sync::LazyLock<Desk> = std::sync::LazyLock::new(Desk::default);
    &DESK
}

fn valid(level: f64) -> Option<f64> {
    (level.is_finite() && (0.0..=1.0).contains(&level)).then_some(level)
}

impl Desk {
    fn entry<R>(&self, id: &str, f: impl FnOnce(&mut Entry) -> R) -> R {
        let mut all = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        f(all.entry(id.to_ascii_lowercase()).or_default())
    }

    /// Call `f` whenever a session changes what a slider shows (an offer,
    /// a report, a connection that ended), so the app can draw it.
    pub fn watch(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.watcher.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }

    fn changed(&self, changed: bool) -> bool {
        if changed && let Some(f) = &*self.watcher.lock().unwrap_or_else(|e| e.into_inner()) {
            f();
        }
        changed
    }

    /// A desk level from an earlier run of the app (its settings).
    pub fn remember(&self, id: &str, level: f64) {
        if let Some(level) = valid(level) {
            self.entry(id, |e| e.desk = Some((level, 0)));
        }
    }

    /// The user picked `level` here. Returns it, clamped, to be kept in the
    /// settings; `None` while the receiver does not offer backlight control.
    pub fn pick(&self, id: &str, level: f64, now: Instant) -> Option<f64> {
        if !level.is_finite() {
            return None;
        }
        let level = level.clamp(0.0, 1.0);
        self.entry(id, |e| {
            e.shown?;
            e.shown = Some(level);
            e.desk = Some((level, e.desk.map_or(1, |(_, n)| n + 1)));
            e.picked_at = Some(now);
            Some(level)
        })
    }

    /// What the slider shows; `None`: no slider.
    pub fn shown(&self, id: &str) -> Option<f64> {
        self.entry(id, |e| e.shown)
    }

    /// The session: a `hello` offers backlight control at `level`, or does
    /// not (`None`). True if what the slider shows changed.
    pub fn hello(&self, id: &str, level: Option<f64>, now: Instant) -> bool {
        let changed = self.entry(id, |e| {
            let before = e.shown;
            match level.and_then(valid) {
                None => e.shown = None,
                Some(l) if e.shown.is_none() || !e.echoing(now) => e.shown = Some(l),
                Some(_) => {}
            }
            e.shown != before
        });
        self.changed(changed)
    }

    /// The session: the receiver reported its level. True if what the
    /// slider shows changed.
    pub fn report(&self, id: &str, level: f64, now: Instant) -> bool {
        let Some(level) = valid(level) else {
            return false;
        };
        let changed = self.entry(id, |e| {
            if e.shown.is_none() || e.echoing(now) || e.shown == Some(level) {
                return false;
            }
            e.shown = Some(level);
            true
        });
        self.changed(changed)
    }

    /// The session: the connection is gone, and with it the offer. True if
    /// a slider was showing.
    pub fn gone(&self, id: &str) -> bool {
        let changed = self.entry(id, |e| e.shown.take().is_some());
        self.changed(changed)
    }

    /// The session: the desk level and its pick count.
    pub fn desk_level(&self, id: &str) -> Option<(f64, u64)> {
        self.entry(id, |e| e.desk)
    }
}

/// What a session sends on one connection, and when.
#[derive(Debug, Default)]
pub struct Sending {
    /// The first `brightness` of the connection went out.
    opened: bool,
    /// The pick count of the desk level last taken.
    taken: Option<u64>,
    last_sent: Option<Instant>,
    /// A level that waits for `SEND_INTERVAL` to pass.
    pending: Option<f64>,
}

/// What to send now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// This level.
    Level(f64),
    /// No level: only ask for the receiver's reports.
    Ask,
}

impl Sending {
    /// Called often while the receiver's latest `hello` offers backlight
    /// control, with the desk level as it is now. The first call of a
    /// connection sends the desk level, or asks for reports when there is
    /// none; later ones send a level picked since, paced.
    pub fn poll(&mut self, desk: Option<(f64, u64)>, now: Instant) -> Option<Step> {
        if !self.opened {
            self.opened = true;
            self.taken = desk.map(|(_, n)| n);
            return Some(match desk {
                Some((level, _)) => {
                    self.last_sent = Some(now);
                    Step::Level(level)
                }
                None => Step::Ask,
            });
        }
        if let Some((level, n)) = desk
            && self.taken != Some(n)
        {
            self.taken = Some(n);
            self.pending = Some(level);
        }
        let due = self
            .last_sent
            .is_none_or(|t| now.saturating_duration_since(t) >= SEND_INTERVAL);
        let level = self.pending.filter(|_| due)?;
        self.pending = None;
        self.last_sent = Some(now);
        Some(Step::Level(level))
    }

    /// When `poll` next has something to send, if a level waits.
    pub fn deadline(&self) -> Option<Instant> {
        self.pending?;
        Some(self.last_sent? + SEND_INTERVAL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "6F1C-AAAA";

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn no_slider_without_an_offer() {
        let desk = Desk::default();
        let t = Instant::now();
        assert_eq!(desk.shown(ID), None);
        // Nothing to pick on a receiver that does not offer it.
        assert_eq!(desk.pick(ID, 0.4, t), None);
        assert_eq!(desk.desk_level(ID), None);
        // A report from a receiver that never offered is not shown either.
        assert!(!desk.report(ID, 0.5, t));
        assert!(desk.hello(ID, Some(0.62), t));
        assert_eq!(desk.shown(ID), Some(0.62));
        // An offer that is none: out of range, or withdrawn.
        assert!(desk.hello(ID, Some(1.5), t));
        assert_eq!(desk.shown(ID), None);
        assert!(desk.hello(ID, Some(0.62), t));
        assert!(desk.gone(ID));
        assert_eq!(desk.shown(ID), None);
        assert!(!desk.gone(ID));
    }

    #[test]
    fn a_pick_shows_at_once_and_becomes_the_desk_level() {
        let desk = Desk::default();
        let t = Instant::now();
        desk.hello(ID, Some(0.62), t);
        assert_eq!(desk.pick(ID, 0.4, t), Some(0.4));
        assert_eq!(desk.shown(ID), Some(0.4));
        assert_eq!(desk.desk_level(ID), Some((0.4, 1)));
        // Clamped, and every pick counts, the same level again too.
        assert_eq!(desk.pick(ID, 7.0, t), Some(1.0));
        assert_eq!(desk.pick(ID, 1.0, t), Some(1.0));
        assert_eq!(desk.desk_level(ID), Some((1.0, 3)));
        assert_eq!(desk.pick(ID, f64::NAN, t), None);
        // The id is the same in any case.
        assert_eq!(desk.shown(&ID.to_lowercase()), Some(1.0));
    }

    #[test]
    fn reports_move_the_slider_but_never_the_desk_level() {
        let desk = Desk::default();
        let t = Instant::now();
        desk.remember(ID, 0.3);
        desk.hello(ID, Some(0.62), t);
        assert_eq!(desk.desk_level(ID), Some((0.3, 0)));
        // Auto-brightness on the device.
        assert!(desk.report(ID, 0.8, t));
        assert_eq!(desk.shown(ID), Some(0.8));
        assert_eq!(desk.desk_level(ID), Some((0.3, 0)));
        assert!(!desk.report(ID, 0.8, t), "nothing new");
        assert!(!desk.report(ID, 2.0, t));
    }

    #[test]
    fn a_late_echo_does_not_pull_the_slider_back_during_a_drag() {
        let desk = Desk::default();
        let t = Instant::now();
        desk.hello(ID, Some(0.62), t);
        desk.pick(ID, 0.2, t);
        // The receiver answers an older step of the drag.
        assert!(!desk.report(ID, 0.5, t + ms(100)));
        assert!(!desk.hello(ID, Some(0.5), t + ms(100)));
        assert_eq!(desk.shown(ID), Some(0.2));
        // Later it is the device's own doing.
        assert!(desk.report(ID, 0.5, t + ECHO_WINDOW));
        assert_eq!(desk.shown(ID), Some(0.5));
    }

    #[test]
    fn a_connection_opens_with_the_desk_level_or_with_the_question() {
        let t = Instant::now();
        // Never picked here: ask for reports, change nothing.
        let mut s = Sending::default();
        assert_eq!(s.poll(None, t), Some(Step::Ask));
        assert_eq!(s.poll(None, t + ms(500)), None);
        // Picked in an earlier run: the device returns to it.
        let mut s = Sending::default();
        assert_eq!(s.poll(Some((0.3, 0)), t), Some(Step::Level(0.3)));
        assert_eq!(s.poll(Some((0.3, 0)), t + ms(500)), None, "once");
        // The next connection sends it again.
        let mut s = Sending::default();
        assert_eq!(s.poll(Some((0.3, 0)), t), Some(Step::Level(0.3)));
    }

    #[test]
    fn a_drag_is_paced_and_its_last_step_always_goes_out() {
        let t = Instant::now();
        let mut s = Sending::default();
        assert_eq!(s.poll(None, t), Some(Step::Ask));
        // The first pick goes at once.
        assert_eq!(s.poll(Some((0.10, 1)), t + ms(10)), Some(Step::Level(0.10)));
        assert_eq!(s.deadline(), None);
        // Steps that follow faster than the interval wait; the newest wins.
        assert_eq!(s.poll(Some((0.11, 2)), t + ms(20)), None);
        assert_eq!(s.poll(Some((0.12, 3)), t + ms(30)), None);
        assert_eq!(s.deadline(), Some(t + ms(10) + SEND_INTERVAL));
        assert_eq!(
            s.poll(Some((0.12, 3)), t + ms(10) + SEND_INTERVAL),
            Some(Step::Level(0.12))
        );
        assert_eq!(s.poll(Some((0.12, 3)), t + ms(900)), None);
        // The same level picked again is sent: the device may have moved.
        assert_eq!(
            s.poll(Some((0.12, 4)), t + ms(950)),
            Some(Step::Level(0.12))
        );
    }
}
