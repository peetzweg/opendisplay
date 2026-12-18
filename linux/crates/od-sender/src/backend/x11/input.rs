//! Touch and scroll (§6.1) as XTest pointer events. The requests go out on
//! their own thread and connection, and queued motion is coalesced, so a
//! burst of touch moves never backs up behind the X server.

use std::sync::mpsc;

use anyhow::{Context, Result};
use opendisplay_proto::control::{Pencil, Proximity, Scroll, Touch, TouchPhase};
use tracing::{debug, warn};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, MOTION_NOTIFY_EVENT};
use x11rb::protocol::xtest::ConnectionExt as _;

use super::capture::{Origin, Rect};
use crate::backend::{InputSink, LayoutRect};
use crate::bounded::{BoundedThread, DROP_JOIN};
use crate::pen;

/// Wheel clicks for a two-finger scroll across the display's full height.
/// X11 has no smooth scrolling through XTest, only buttons 4 to 7.
const CLICKS_PER_HEIGHT: f64 = 100.0;
/// At most this many clicks per axis for one scroll message; anything past
/// it is dropped, so a nonsense delta cannot flood the X server.
const MAX_CLICKS_PER_EVENT: f64 = 64.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Call {
    /// Absolute, root window coordinates.
    Motion(i32, i32),
    Button(u8, bool),
}

/// Pure mapping, for tests: normalized touch (§7) to root coordinates on
/// the display; scroll deltas (video pixels, natural-scrolling sign) to
/// wheel clicks.
pub struct Mapper {
    rect: Rect,
    step: f64,
    pressed: bool,
    acc: (f64, f64),
}

impl Mapper {
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            step: (rect.h as f64 / CLICKS_PER_HEIGHT).max(1.0),
            pressed: false,
            acc: (0.0, 0.0),
        }
    }

    /// The display moved (same size): taps land at its new place.
    pub fn move_to(&mut self, (x, y): (i32, i32)) {
        self.rect.x = x;
        self.rect.y = y;
    }

    pub fn touch(&mut self, t: &Touch) -> Vec<Call> {
        let r = self.rect;
        let x = r.x + (t.x.clamp(0.0, 1.0) * (r.w - 1) as f64).round() as i32;
        let y = r.y + (t.y.clamp(0.0, 1.0) * (r.h - 1) as f64).round() as i32;
        let mut out = vec![Call::Motion(x, y)];
        match t.phase {
            TouchPhase::Began if !self.pressed => {
                self.pressed = true;
                out.push(Call::Button(1, true));
            }
            TouchPhase::Ended | TouchPhase::Cancelled if self.pressed => {
                self.pressed = false;
                out.push(Call::Button(1, false));
            }
            _ => {}
        }
        out
    }

    /// Content follows the fingers: dragging down (dy > 0) scrolls up,
    /// button 4; right (dx > 0) scrolls left, button 6.
    /// Non-finite deltas are ignored, so they cannot poison the remainder.
    pub fn scroll(&mut self, s: &Scroll) -> Vec<Call> {
        let mut out = Vec::new();
        if !s.dx.is_finite() || !s.dy.is_finite() {
            return out;
        }
        self.acc.0 += s.dx;
        self.acc.1 += s.dy;
        for (acc, pos, neg) in [(&mut self.acc.1, 4u8, 5u8), (&mut self.acc.0, 6, 7)] {
            let whole = (acc.abs() / self.step).floor();
            let b = if *acc > 0.0 { pos } else { neg };
            for _ in 0..whole.min(MAX_CLICKS_PER_EVENT) as usize {
                out.push(Call::Button(b, true));
                out.push(Call::Button(b, false));
            }
            // Keep the sub-click remainder; past the cap, drop it all.
            *acc = if whole > MAX_CLICKS_PER_EVENT {
                0.0
            } else {
                *acc % self.step
            };
        }
        out
    }

    pub fn release(&mut self) -> Vec<Call> {
        if std::mem::take(&mut self.pressed) {
            vec![Call::Button(1, false)]
        } else {
            vec![]
        }
    }
}

enum Cmd {
    Touch(Touch),
    Scroll(Scroll),
    Pencil(Pencil),
    Proximity(Proximity),
}

pub struct XTestInput {
    tx: Option<mpsc::Sender<Cmd>>,
    thread: BoundedThread,
}

impl XTestInput {
    /// Inject through `mapper`, kept at `origin` (which capture moves).
    pub fn start(display: Option<&str>, mut mapper: Mapper, origin: Origin) -> Result<Self> {
        let (conn, screen) = x11rb::connect(display).context("connecting to the X server")?;
        let root = conn.setup().roots[screen].root;
        conn.xtest_get_version(2, 2)?
            .reply()
            .context("the X server has no XTEST extension")?;
        // A forced --backend x11 can point at a remote server. The uinput pen
        // belongs to the local seat, so it would inject into the wrong desktop.
        let display_name = display
            .map(str::to_string)
            .or_else(|| std::env::var("DISPLAY").ok());
        let wayland_session = std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v == "wayland")
            || std::env::var_os("WAYLAND_DISPLAY").is_some();
        let local = !wayland_session
            && display_name
                .as_deref()
                .is_some_and(super::super::detect::local_display);
        let (tx, rx) = mpsc::channel::<Cmd>();
        let thread = BoundedThread::spawn("x11-input", move || {
            let screen_info = &conn.setup().roots[screen];
            let screen_size = (
                screen_info.width_in_pixels as i32,
                screen_info.height_in_pixels as i32,
            );
            let map_for = |rect: Rect| pen_map(rect, screen_size);
            let mut pen = if !local {
                warn!(
                    "pen injection skipped: not a local Xorg session (XWayland or remote display)"
                );
                None
            } else {
                match pen::Pen::open(
                    map_for(mapper.rect),
                    mapper.rect.w as f64 / mapper.rect.h.max(1) as f64,
                ) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        warn!(
                            "pen injection unavailable ({e}); touch and scroll still work. \
                             Make /dev/uinput writable: install the udev rule from the README, or join the input group"
                        );
                        None
                    }
                }
            };
            let send = |c: Call| {
                let r = match c {
                    Call::Motion(x, y) => conn.xtest_fake_input(
                        MOTION_NOTIFY_EVENT,
                        0,
                        x11rb::CURRENT_TIME,
                        root,
                        x as i16,
                        y as i16,
                        0,
                    ),
                    Call::Button(b, down) => conn.xtest_fake_input(
                        if down {
                            BUTTON_PRESS_EVENT
                        } else {
                            BUTTON_RELEASE_EVENT
                        },
                        b,
                        x11rb::CURRENT_TIME,
                        root,
                        0,
                        0,
                        0,
                    ),
                };
                if let Err(e) = r {
                    warn!("input: {e}");
                }
            };
            // Only the last of consecutive moves matters.
            let flush = |calls: &mut Vec<Call>| {
                let mut i = 0;
                while i < calls.len() {
                    let skip = matches!(calls[i], Call::Motion(..))
                        && matches!(calls.get(i + 1), Some(Call::Motion(..)));
                    if !skip {
                        send(calls[i]);
                    }
                    i += 1;
                }
                calls.clear();
            };
            while let Ok(first) = rx.recv() {
                mapper.move_to(origin.get());
                let mut calls = Vec::new();
                let mut pen_broken = false;
                for cmd in std::iter::once(first).chain(rx.try_iter()) {
                    match cmd {
                        Cmd::Touch(t) => calls.extend(mapper.touch(&t)),
                        Cmd::Scroll(s) => calls.extend(mapper.scroll(&s)),
                        Cmd::Pencil(p) => {
                            flush(&mut calls);
                            let _ = conn.flush();
                            if let Some(pn) = pen.as_mut() {
                                pn.set_map(map_for(mapper.rect));
                                pen_broken |= pn.pencil(&p).is_err();
                            }
                        }
                        Cmd::Proximity(p) => {
                            flush(&mut calls);
                            let _ = conn.flush();
                            if let Some(pn) = pen.as_mut() {
                                pn.set_map(map_for(mapper.rect));
                                pen_broken |= pn.proximity(&p).is_err();
                            }
                        }
                    }
                }
                if pen_broken {
                    warn!("pen: write failed; dropping the virtual pen");
                    pen = None;
                }
                flush(&mut calls);
                let _ = conn.flush();
            }
            if let Some(mut pn) = pen.take() {
                if let Err(e) = pn.release() {
                    warn!("pen: release on exit failed: {e}");
                }
            }
            mapper.release().into_iter().for_each(&send);
            let _ = conn.flush();
            debug!("x11 input thread done");
        })?;
        Ok(Self {
            tx: Some(tx),
            thread,
        })
    }

    fn send(&self, cmd: Cmd) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }
}

impl Drop for XTestInput {
    /// Ends the command loop and waits (bounded) for the button release.
    fn drop(&mut self) {
        self.tx = None;
        self.thread.join_within(DROP_JOIN);
    }
}

impl InputSink for XTestInput {
    fn touch(&mut self, t: &Touch) {
        self.send(Cmd::Touch(t.clone()));
    }

    fn scroll(&mut self, s: &Scroll) {
        self.send(Cmd::Scroll(s.clone()));
    }

    fn pencil(&mut self, p: &Pencil) {
        self.send(Cmd::Pencil(p.clone()));
    }

    fn proximity(&mut self, p: &Proximity) {
        self.send(Cmd::Proximity(p.clone()));
    }
}

/// The pen's device rectangle: `rect` inside the root window, which is what
/// XInput2 maps an absolute tablet over.
fn pen_map(rect: Rect, screen: (i32, i32)) -> pen::Map {
    pen::Map::within(
        LayoutRect {
            x: rect.x,
            y: rect.y,
            width: rect.w as i32,
            height: rect.h as i32,
        },
        LayoutRect {
            x: 0,
            y: 0,
            width: screen.0,
            height: screen.1,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Rect = Rect {
        x: 3840,
        y: 0,
        w: 392,
        h: 844,
    };

    fn touch(phase: TouchPhase, x: f64, y: f64) -> Touch {
        Touch {
            phase,
            x,
            y,
            t: None,
        }
    }

    #[test]
    fn taps_land_on_the_display_and_click_once() {
        let mut m = Mapper::new(R);
        assert_eq!(
            m.touch(&touch(TouchPhase::Began, 0.5, 0.5)),
            [Call::Motion(3840 + 196, 422), Call::Button(1, true)]
        );
        assert_eq!(m.touch(&touch(TouchPhase::Began, 0.5, 0.5)).len(), 1);
        assert_eq!(
            m.touch(&touch(TouchPhase::Moved, 2.0, -1.0)),
            [Call::Motion(3840 + 391, 0)]
        );
        assert_eq!(
            m.touch(&touch(TouchPhase::Ended, 0.0, 1.0)),
            [Call::Motion(3840, 843), Call::Button(1, false)]
        );
        assert!(m.release().is_empty());
        m.touch(&touch(TouchPhase::Began, 0.1, 0.1));
        assert_eq!(m.release(), [Call::Button(1, false)]);
        // Moved by the desktop: the same tap follows it.
        m.move_to((0, 1080));
        assert_eq!(
            m.touch(&touch(TouchPhase::Moved, 0.5, 0.5)),
            [Call::Motion(196, 1080 + 422)]
        );
    }

    #[test]
    fn scroll_accumulates_into_wheel_clicks() {
        let mut m = Mapper::new(R); // step 8.44 video pixels
        assert!(m.scroll(&Scroll { dx: 0.0, dy: 5.0 }).is_empty());
        assert_eq!(
            m.scroll(&Scroll { dx: 0.0, dy: 5.0 }),
            [Call::Button(4, true), Call::Button(4, false)]
        );
        let up = m.scroll(&Scroll { dx: 0.0, dy: -20.0 });
        assert_eq!(up.len(), 4, "{up:?}");
        assert!(up.iter().all(|c| matches!(c, Call::Button(5, _))));
        let side = m.scroll(&Scroll { dx: 9.0, dy: 0.0 });
        assert_eq!(side, [Call::Button(6, true), Call::Button(6, false)]);
    }

    #[test]
    fn nonsense_scroll_is_bounded_and_does_not_stick() {
        let mut m = Mapper::new(R);
        let huge = m.scroll(&Scroll { dx: 0.0, dy: 1e300 });
        assert_eq!(huge.len(), 2 * MAX_CLICKS_PER_EVENT as usize);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(m.scroll(&Scroll { dx: bad, dy: bad }).is_empty());
        }
        // Scrolling still works afterwards, from a clean remainder.
        assert_eq!(
            m.scroll(&Scroll { dx: 0.0, dy: 9.0 }),
            [Call::Button(4, true), Call::Button(4, false)]
        );
    }

    #[test]
    fn the_pen_maps_the_display_inside_the_root_screen() {
        // A 1920x1080 display at x=3440 on a 5360x1440 X screen (the two
        // monitors side by side). XInput2 maps the tablet over the root, so
        // the display gets its right-hand share of the device range.
        let map = pen_map(
            Rect {
                x: 3440,
                y: 0,
                w: 1920,
                h: 1080,
            },
            (5360, 1440),
        );
        assert_eq!(map.point(0.0, 0.0), (42_060, 0));
        assert_eq!(map.point(1.0, 1.0), (65_535, 49_151));
        let middle = map.point(0.5, 0.5);
        assert!(middle.0 > 50_000 && middle.0 < 60_000, "{middle:?}");
        assert!(middle.1 > 20_000 && middle.1 < 30_000, "{middle:?}");
        // A single-monitor screen is the whole device range.
        let single = pen_map(
            Rect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            },
            (1920, 1080),
        );
        assert_eq!(single.point(0.0, 0.0), (0, 0));
        assert_eq!(single.point(1.0, 1.0), (65_535, 65_535));
    }
}
