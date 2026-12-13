//! The cursor position the session owner publishes and the present thread draws (PROTOCOL.md
//! §6.2, §6.3). Sequencing is the shared session's; this only holds the latest accepted state.

use opendisplay_proto::control;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// 24 bits per normalized coordinate: finer than a pixel at any video size.
const MASK: u64 = 0xFF_FFFF;
const VISIBLE: u64 = 1 << 48;

#[derive(Default)]
pub struct Cursor {
    /// x | y << 24 | visible << 48. Written by the owner only; read without locking.
    pos: AtomicU64,
    /// A wake-up for the present thread is already queued.
    pub woken: AtomicBool,
}

impl Cursor {
    /// Applies an accepted `cursor`; true if position or visibility changed.
    pub fn set(&self, x: Option<f64>, y: Option<f64>, visible: bool) -> bool {
        let old = self.pos.load(Ordering::Relaxed);
        // Absent x/y (allowed when hidden) keep the last position.
        let q = |n: Option<f64>, old: u64| {
            n.map_or(old, |n| (n.clamp(0.0, 1.0) * MASK as f64).round() as u64)
        };
        let new =
            q(x, old & MASK) | q(y, old >> 24 & MASK) << 24 | if visible { VISIBLE } else { 0 };
        self.pos.store(new, Ordering::Release);
        new != old
    }

    /// Hidden at the origin: a new connection starts here, and a session that ended leaves nothing.
    pub fn clear(&self) {
        self.pos.store(0, Ordering::Release);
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

    #[test]
    fn hidden_keeps_the_position_and_clamps() {
        let c = Cursor::default();
        assert_eq!(Cursor::unpack(c.raw()), None, "hidden until told");
        assert!(c.set(Some(0.0), Some(1.0), true));
        assert!(!c.set(Some(0.0), Some(1.0), true), "unchanged");
        assert!(c.set(None, None, false));
        assert_eq!(Cursor::unpack(c.raw()), None);
        assert!(c.set(None, None, true));
        assert_eq!(
            Cursor::unpack(c.raw()),
            Some((0.0, 1.0)),
            "hidden without x/y keeps the position"
        );
        c.set(Some(9.0), Some(-1.0), true);
        assert_eq!(
            Cursor::unpack(c.raw()),
            Some((1.0, 0.0)),
            "clamped to the video"
        );
        c.clear();
        assert_eq!(Cursor::unpack(c.raw()), None);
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
