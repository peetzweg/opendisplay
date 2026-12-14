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

/// Longest `cursorImg` base64 taken: every control message is under 32 KiB (§4).
pub const MAX_SPRITE_BASE64: usize = 32 * 1024;
/// Largest sprite side, px: a 24 kB PNG can still declare huge dimensions.
pub const MAX_SPRITE_SIDE: u32 = 1024;

/// Checks a `cursorImg` before any native code sees it (§6.2): base64 that is neither empty
/// (Win32 reads a zero length as "NUL-terminated") nor longer than a control message, and
/// finite geometry. Returns (nw, nh, ax, ay) clamped to 0..1.
pub fn sprite_geometry(img: &control::CursorImg) -> Result<[f32; 4], String> {
    if img.png.is_empty() || img.png.len() > MAX_SPRITE_BASE64 {
        return Err(format!("sprite is {} bytes of base64", img.png.len()));
    }
    let g = [img.nw, img.nh, img.ax, img.ay];
    if !g.iter().all(|v| v.is_finite()) {
        return Err("sprite geometry is not finite".into());
    }
    Ok(g.map(|v| v.clamp(0.0, 1.0) as f32))
}

/// Size of a `w` x `h` 32-bit image, at most `max_side` px a side; None if empty or too big.
pub fn bgra_len(w: u32, h: u32, max_side: u32) -> Option<usize> {
    if w == 0 || h == 0 || w > max_side || h > max_side {
        return None;
    }
    (w as usize).checked_mul(h as usize)?.checked_mul(4)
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
    fn sprites_are_checked_before_native_code() {
        let img = |png: &str, nw: f64| control::CursorImg {
            nw,
            nh: 0.02,
            ax: -1.0,
            ay: 0.5,
            png: png.into(),
        };
        assert_eq!(
            sprite_geometry(&img("AA==", 2.0)),
            Ok([1.0, 0.02, 0.0, 0.5])
        );
        assert!(sprite_geometry(&img("", 0.01)).is_err(), "empty");
        let long = "A".repeat(MAX_SPRITE_BASE64 + 1);
        assert!(
            sprite_geometry(&img(&long, 0.01)).is_err(),
            "longer than a control message"
        );
        assert!(sprite_geometry(&img("AA==", f64::NAN)).is_err());
        assert!(sprite_geometry(&img("AA==", f64::INFINITY)).is_err());

        assert_eq!(bgra_len(32, 16, MAX_SPRITE_SIDE), Some(2048));
        assert_eq!(bgra_len(1024, 1024, MAX_SPRITE_SIDE), Some(4 << 20));
        assert_eq!(bgra_len(0, 16, MAX_SPRITE_SIDE), None);
        assert_eq!(bgra_len(1025, 1, MAX_SPRITE_SIDE), None);
        assert_eq!(bgra_len(u32::MAX, u32::MAX, u32::MAX), None, "overflow");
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
