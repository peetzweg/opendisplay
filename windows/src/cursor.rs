//! Cursor state shared by the TCP and UDP receive paths and the present thread (PROTOCOL.md §6.2, §6.3).

use opendisplay_proto::control::{self, CursorImg};
use opendisplay_session::cursor::CursorSeqTracker;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// 24 bits per normalized coordinate: finer than a pixel at any video size.
const MASK: u64 = 0xFF_FFFF;
const VISIBLE: u64 = 1 << 48;

#[derive(Default)]
pub struct Cursor {
    /// Writers hold it while publishing `pos`, so positions from the TCP and UDP threads land
    /// in `s` order.
    seq: Mutex<CursorSeqTracker>,
    /// x | y << 24 | visible << 48. The present thread reads it without locking.
    pos: AtomicU64,
    /// Bumped per TCP connection; the UDP thread then treats the next datagram as a new flow.
    pub conn: AtomicU64,
    /// Messages dropped because their `s` was not greater than the highest seen.
    pub stale: AtomicU64,
    /// A `cursorImg` waiting for the present thread to decode it.
    pub sprite: Mutex<Option<CursorImg>>,
    /// A wake-up for the present thread is already queued.
    pub woken: AtomicBool,
}

impl Cursor {
    /// Applies a `cursor` message. Returns (accepted, position or visibility changed).
    pub fn apply(&self, c: &control::Cursor) -> (bool, bool) {
        let mut seq = self.seq.lock().unwrap();
        if !seq.accept(c.s) {
            self.stale.fetch_add(1, Ordering::Relaxed);
            return (false, false);
        }
        let old = self.pos.load(Ordering::Relaxed);
        // Absent x/y (allowed when hidden) keep the last position.
        let q = |n: Option<f64>, old: u64| {
            n.map_or(old, |n| (n.clamp(0.0, 1.0) * MASK as f64).round() as u64)
        };
        let new = q(c.x, old & MASK)
            | q(c.y, old >> 24 & MASK) << 24
            | if c.visible() { VISIBLE } else { 0 };
        self.pos.store(new, Ordering::Release);
        (true, new != old)
    }

    /// New UDP flow: the sequence restarts (§6.3).
    pub fn new_flow(&self) {
        self.seq.lock().unwrap().reset();
    }

    /// New TCP connection: sequence restarts, cursor hidden until the sender says otherwise.
    pub fn new_connection(&self) {
        let mut seq = self.seq.lock().unwrap();
        seq.reset();
        self.pos.store(0, Ordering::Release);
        self.conn.fetch_add(1, Ordering::AcqRel);
    }

    /// Packed state; compare to detect changes, [`Cursor::unpack`] to draw.
    pub fn raw(&self) -> u64 {
        self.pos.load(Ordering::Acquire)
    }

    /// Normalized video position, or None while hidden.
    pub fn unpack(raw: u64) -> Option<(f32, f32)> {
        (raw & VISIBLE != 0).then(|| {
            (
                (raw & MASK) as f32 / MASK as f32,
                (raw >> 24 & MASK) as f32 / MASK as f32,
            )
        })
    }
}

/// A `cursor` datagram from the UDP side channel (§6.3). Unlike TCP, UDP requires `s`.
pub fn datagram(payload: &[u8]) -> Option<control::Cursor> {
    match control::ControlMessage::parse(payload) {
        Ok(control::ControlMessage::Cursor(c)) if c.s.is_some() => Some(c),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: Option<f64>, y: Option<f64>, v: u32, s: Option<u64>) -> control::Cursor {
        control::Cursor { x, y, v, s }
    }

    #[test]
    fn sequence_drops_stale_and_duplicates() {
        let c = Cursor::default();
        assert_eq!(
            c.apply(&at(Some(0.5), Some(0.25), 1, Some(1))),
            (true, true)
        );
        assert_eq!(
            c.apply(&at(Some(0.6), Some(0.25), 1, Some(3))),
            (true, true)
        );
        assert_eq!(
            c.apply(&at(Some(0.1), Some(0.1), 1, Some(2))),
            (false, false),
            "reordered"
        );
        assert_eq!(
            c.apply(&at(Some(0.1), Some(0.1), 1, Some(3))),
            (false, false),
            "duplicate (TCP mirror)"
        );
        assert_eq!(c.stale.load(Ordering::Relaxed), 2);
        let (x, y) = Cursor::unpack(c.raw()).unwrap();
        assert!((x - 0.6).abs() < 1e-6 && (y - 0.25).abs() < 1e-6);
        assert_eq!(
            c.apply(&at(Some(0.6), Some(0.25), 1, Some(4))),
            (true, false),
            "same position"
        );
    }

    #[test]
    fn tcp_without_s_applies_unconditionally() {
        let c = Cursor::default();
        c.apply(&at(Some(0.5), Some(0.5), 1, Some(10)));
        assert_eq!(c.apply(&at(Some(0.2), Some(0.2), 1, None)), (true, true));
        assert_eq!(
            c.apply(&at(Some(0.3), Some(0.3), 1, Some(10))),
            (false, false),
            "highest s is still 10"
        );
    }

    #[test]
    fn resets_and_hidden() {
        let c = Cursor::default();
        c.apply(&at(Some(1.0), Some(0.0), 1, Some(50)));
        c.new_flow();
        assert!(
            c.apply(&at(Some(0.0), Some(1.0), 1, Some(1))).0,
            "new flow restarts at 1"
        );
        assert_eq!(c.apply(&at(None, None, 0, Some(2))), (true, true));
        assert_eq!(Cursor::unpack(c.raw()), None);
        assert_eq!(c.apply(&at(None, None, 1, Some(3))), (true, true));
        assert_eq!(
            Cursor::unpack(c.raw()),
            Some((0.0, 1.0)),
            "hidden without x/y keeps the position"
        );
        c.new_connection();
        assert_eq!(Cursor::unpack(c.raw()), None);
        assert!(c.apply(&at(Some(0.5), Some(0.5), 1, Some(1))).0);
        c.apply(&at(Some(9.0), Some(-1.0), 1, Some(2)));
        assert_eq!(
            Cursor::unpack(c.raw()),
            Some((1.0, 0.0)),
            "clamped to the video"
        );
    }

    #[test]
    fn datagrams_need_a_sequence() {
        let d = datagram(br#"{"type":"cursor","x":0.4210,"y":0.7735,"v":1,"s":88,"extra":[1]}"#)
            .unwrap();
        assert_eq!(
            (d.x, d.y, d.v, d.s),
            (Some(0.421), Some(0.7735), 1, Some(88))
        );
        assert!(
            datagram(br#"{"type":"cursor","v":1}"#).is_none(),
            "s is required on UDP"
        );
        assert!(datagram(br#"{"type":"cursor","v":1,"s":1.5}"#).is_none());
        assert!(datagram(br#"{"type":"kf"}"#).is_none());
    }
}
