//! Which pointer owns the one contact the protocol carries (§6.1), as a plain state machine the
//! window feeds. The mouse and each touch or pen pointer are told apart by id, so one finger's
//! capture loss cannot end another's stroke. A contact that ends always says so, at its last
//! known position when there is no fresh one (the video went away, the pointer query failed).
//! A new session forgets the previous one's contacts: it never saw them begin.

use opendisplay_proto::control::{PencilPhase, TouchPhase};

/// A pointer that can drive `touch`: the mouse, or a touch pointer by its Windows pointer id.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pointer {
    Mouse,
    Touch(u32),
}

/// What happened to a pointer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Down,
    Move,
    Up,
    /// Ended abnormally: capture lost, or Windows flagged the contact cancelled.
    Cancel,
    /// Out of range (pen hover only).
    Leave,
}

/// An event's place on the picture: normalized and clamped, and whether it is inside the
/// video. None when there is no video or the position is unknown.
pub type At = Option<(f64, f64, bool)>;

/// What a pen event sends, in this order, at (`x`, `y`).
#[derive(Debug, PartialEq)]
pub struct Pen {
    pub pencil: Option<PencilPhase>,
    /// `proximity` entering (true) or leaving (false).
    pub proximity: Option<bool>,
    pub x: f64,
    pub y: f64,
}

#[derive(Default)]
pub struct Contacts {
    /// The session generation the contacts belong to.
    generation: u64,
    /// The pointer whose contact began inside the video and is still down.
    touch: Option<Pointer>,
    last: (f64, f64),
    /// The pen pointer that is down.
    pen: Option<u32>,
    pen_last: (f64, f64),
    /// The pen pointer the sender was told is in range.
    near: Option<u32>,
}

impl Contacts {
    fn follow(&mut self, generation: u64) {
        if self.generation != generation {
            *self = Self {
                generation,
                ..Self::default()
            };
        }
    }

    /// The `touch` to send for `act` of `p` at `at` during `generation`, if any.
    pub fn touch(
        &mut self,
        generation: u64,
        p: Pointer,
        act: Act,
        at: At,
    ) -> Option<(TouchPhase, f64, f64)> {
        self.follow(generation);
        let owns = self.touch == Some(p);
        let phase = match act {
            Act::Down if self.touch.is_none() && matches!(at, Some((_, _, true))) => {
                self.touch = Some(p);
                TouchPhase::Began
            }
            Act::Move if owns && at.is_some() => TouchPhase::Moved,
            Act::Up if owns => TouchPhase::Ended,
            // Where it was last seen: a cancelled contact's own position may be meaningless.
            Act::Cancel if owns => {
                self.touch = None;
                return Some((TouchPhase::Cancelled, self.last.0, self.last.1));
            }
            _ => return None,
        };
        if act == Act::Up {
            self.touch = None;
        }
        if let Some((x, y, _)) = at {
            self.last = (x, y);
        }
        Some((phase, self.last.0, self.last.1))
    }

    /// What pen pointer `id` sends for `act` at `at` during `generation`. A move while the pen
    /// is up is a hover; proximity follows whether the pen hovers over the video.
    pub fn pen(&mut self, generation: u64, id: u32, act: Act, at: At) -> Pen {
        self.follow(generation);
        let inside = matches!(at, Some((_, _, true)));
        let down = self.pen == Some(id);
        // Another pen hovering meanwhile does not move the stroke's last position.
        if let Some((x, y, _)) = at
            && (down || self.pen.is_none())
        {
            self.pen_last = (x, y);
        }
        let pencil = match act {
            Act::Down if inside && self.pen.is_none() => {
                self.pen = Some(id);
                Some(PencilPhase::Down)
            }
            Act::Move if down && at.is_some() => Some(PencilPhase::Move),
            Act::Move if self.pen.is_none() && inside => Some(PencilPhase::Hover),
            // `pencil` has no cancelled phase: lifting is the closest.
            Act::Up | Act::Cancel if down => {
                self.pen = None;
                Some(PencilPhase::Up)
            }
            _ => None,
        };
        // Only the pen in range can take itself out of it.
        let near = inside && !matches!(act, Act::Leave | Act::Cancel);
        let proximity = (self.pen.is_none()
            && self.near.is_none_or(|n| n == id)
            && near != self.near.is_some())
        .then(|| {
            self.near = near.then_some(id);
            near
        });
        Pen {
            pencil,
            proximity,
            x: self.pen_last.0,
            y: self.pen_last.1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TouchPhase::*;

    const IN: At = Some((0.5, 0.5, true));

    #[test]
    fn one_contact_owned_by_pointer_id() {
        let mut c = Contacts::default();
        let (a, b) = (Pointer::Touch(7), Pointer::Touch(8));
        assert_eq!(c.touch(1, a, Act::Down, IN), Some((Began, 0.5, 0.5)));
        assert_eq!(c.touch(1, b, Act::Down, IN), None, "one contact at a time");
        assert_eq!(c.touch(1, Pointer::Mouse, Act::Move, IN), None);
        assert_eq!(
            c.touch(1, b, Act::Cancel, None),
            None,
            "another finger's capture loss"
        );
        assert_eq!(
            c.touch(1, a, Act::Move, Some((0.6, 0.4, false))),
            Some((Moved, 0.6, 0.4))
        );
        assert_eq!(
            c.touch(1, a, Act::Up, Some((0.7, 0.4, true))),
            Some((Ended, 0.7, 0.4))
        );
        assert_eq!(
            c.touch(1, b, Act::Down, IN),
            Some((Began, 0.5, 0.5)),
            "free again"
        );
    }

    #[test]
    fn a_contact_always_ends() {
        let mut c = Contacts::default();
        let m = Pointer::Mouse;
        c.touch(1, m, Act::Down, Some((0.2, 0.3, true)));
        assert_eq!(c.touch(1, m, Act::Move, None), None, "no position, no move");
        assert_eq!(
            c.touch(1, m, Act::Up, None),
            Some((Ended, 0.2, 0.3)),
            "the video went away: ended where last seen"
        );
        c.touch(1, m, Act::Down, Some((0.2, 0.3, true)));
        c.touch(1, m, Act::Move, Some((0.4, 0.3, true)));
        assert_eq!(
            c.touch(1, m, Act::Cancel, Some((0.9, 0.9, true))),
            Some((Cancelled, 0.4, 0.3)),
            "cancelled, not ended, at the last good position"
        );
        assert_eq!(c.touch(1, m, Act::Up, IN), None, "already over");
        assert_eq!(
            c.touch(1, m, Act::Down, Some((0.5, 0.5, false))),
            None,
            "began outside"
        );
    }

    #[test]
    fn a_new_session_forgets_contacts() {
        let mut c = Contacts::default();
        c.touch(1, Pointer::Mouse, Act::Down, IN);
        c.pen(1, 3, Act::Down, IN);
        assert_eq!(
            c.touch(2, Pointer::Mouse, Act::Up, IN),
            None,
            "never began here"
        );
        assert_eq!(c.pen(2, 3, Act::Up, IN).pencil, None);
        assert_eq!(
            c.touch(2, Pointer::Mouse, Act::Down, IN),
            Some((Began, 0.5, 0.5))
        );
    }

    #[test]
    fn pen_hover_stroke_and_cancel() {
        let mut c = Contacts::default();
        let p = c.pen(1, 3, Act::Move, Some((0.1, 0.1, true)));
        assert_eq!(
            (p.pencil, p.proximity),
            (Some(PencilPhase::Hover), Some(true))
        );
        let p = c.pen(1, 3, Act::Down, Some((0.2, 0.2, true)));
        assert_eq!((p.pencil, p.proximity), (Some(PencilPhase::Down), None));
        assert_eq!(
            c.pen(1, 4, Act::Down, IN).pencil,
            None,
            "a second pen waits"
        );
        assert_eq!(c.pen(1, 3, Act::Move, None).pencil, None);
        let p = c.pen(1, 3, Act::Cancel, None);
        assert_eq!(
            p,
            Pen {
                pencil: Some(PencilPhase::Up),
                proximity: Some(false),
                x: 0.2,
                y: 0.2
            },
            "lifted and gone, where last seen"
        );
        let p = c.pen(1, 3, Act::Move, IN);
        assert_eq!(
            (p.pencil, p.proximity),
            (Some(PencilPhase::Hover), Some(true))
        );
        assert_eq!(c.pen(1, 3, Act::Leave, None).proximity, Some(false));
    }

    #[test]
    fn only_the_pen_in_range_leaves_it() {
        let mut c = Contacts::default();
        assert_eq!(c.pen(1, 11, Act::Move, IN).proximity, Some(true));
        assert_eq!(c.pen(1, 12, Act::Cancel, None).proximity, None);
        assert_eq!(c.pen(1, 12, Act::Leave, None).proximity, None);
        assert_eq!(c.pen(1, 11, Act::Leave, None).proximity, Some(false));
        assert_eq!(c.pen(1, 12, Act::Move, IN).proximity, Some(true));
    }
}
