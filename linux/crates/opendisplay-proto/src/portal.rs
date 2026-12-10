//! Messages of the input portal (§6.8): a sender's mouse and keyboard
//! driving the desktop of a receiver that is a computer in its own right.
//!
//! Wire types only. Nothing in this workspace acts on them yet: see
//! `linux/INPUT-PORTAL.md` for what a sender has to do with them.

use serde::{Deserialize, Serialize};

/// An edge of the video, as seen on the receiver's screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub fn from_wire(name: &str) -> Option<Edge> {
        match name {
            "l" => Some(Edge::Left),
            "r" => Some(Edge::Right),
            "t" => Some(Edge::Top),
            "b" => Some(Edge::Bottom),
            _ => None,
        }
    }

    pub fn as_wire(self) -> &'static str {
        match self {
            Edge::Left => "l",
            Edge::Right => "r",
            Edge::Top => "t",
            Edge::Bottom => "b",
        }
    }
}

/// `portal` (receiver to sender): the edges of the video with the
/// receiver's own desktop beyond them. Empty closes the portal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PortalOffer {
    #[serde(default)]
    pub edges: Vec<String>,
}

impl PortalOffer {
    /// The offered edges. Names this implementation does not know are
    /// skipped, as §6.8 asks.
    pub fn edges(&self) -> Vec<Edge> {
        let mut edges: Vec<Edge> = Vec::new();
        for edge in self.edges.iter().filter_map(|name| Edge::from_wire(name)) {
            if !edges.contains(&edge) {
                edges.push(edge);
            }
        }
        edges
    }
}

/// `portalEnter` (receiver to sender): the pointer is back in the video,
/// at a point normalised to it (§7).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PortalEnter {
    pub x: f64,
    pub y: f64,
}

/// What every sender message carries.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stamp {
    /// A counter over every `portal*` message of this connection. It only
    /// grows; the receiver ignores a message that is not above the last.
    pub s: u64,
    /// Pointer travel since `portalLeave`, a running total in points, y
    /// down. A total, not a step: a message that never arrives costs
    /// nothing.
    #[serde(default)]
    pub cx: f64,
    #[serde(default)]
    pub cy: f64,
    /// The sender's modifier flags in the `CGEventFlags` bit layout
    /// ([`flags`]).
    #[serde(default)]
    pub f: u64,
}

/// Modifier bits of [`Stamp::f`]: the `CGEventFlags` layout of macOS.
pub mod flags {
    pub const CAPS_LOCK: u64 = 0x0001_0000;
    pub const SHIFT: u64 = 0x0002_0000;
    pub const CONTROL: u64 = 0x0004_0000;
    /// Option on a Mac keyboard, Alt on a PC one.
    pub const ALTERNATE: u64 = 0x0008_0000;
    /// Command on a Mac keyboard; macOS gives it to the Super key of a PC one.
    pub const COMMAND: u64 = 0x0010_0000;
    pub const FN: u64 = 0x0080_0000;
}

/// `portalLeave`: the pointer left the video over `edge` at a normalised
/// point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortalLeave {
    #[serde(flatten)]
    pub stamp: Stamp,
    pub x: f64,
    pub y: f64,
    /// [`Edge::as_wire`].
    pub edge: String,
}

/// `portalMove`: pointer travel, all of it in the stamp.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PortalMove {
    #[serde(flatten)]
    pub stamp: Stamp,
}

/// `portalButton`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PortalButton {
    #[serde(flatten)]
    pub stamp: Stamp,
    /// 0 left, 1 right, 2 middle; the receiver accepts 0 to 31.
    pub b: u32,
    pub down: bool,
    /// 2 for a double click. The receiver caps it at 255.
    #[serde(default = "one")]
    pub clicks: u32,
}

/// `portalScroll`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PortalScroll {
    #[serde(flatten)]
    pub stamp: Stamp,
    /// Whole numbers, each within 100000: pixels, or lines when `px` is
    /// false (a notched wheel).
    pub dx: i64,
    pub dy: i64,
    #[serde(default = "yes")]
    pub px: bool,
}

/// `portalKey`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PortalKey {
    #[serde(flatten)]
    pub stamp: Stamp,
    /// A macOS virtual key code (0 to 65535), not an evdev code.
    pub k: u32,
    pub down: bool,
    /// A modifier key changed; the flags in the stamp say which way and
    /// `down` means nothing.
    #[serde(rename = "mod", default)]
    pub modifier: bool,
    /// Auto-repeat.
    #[serde(default)]
    pub rep: bool,
}

/// `portalGesture`: a trackpad gesture the sender's system recognised.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortalGesture {
    #[serde(flatten)]
    pub stamp: Stamp,
    /// `h`, `v`, `p` (the swipes the Dock acts on), `z` (zoom), `r` (rotate).
    pub g: String,
    /// 1 began, 2 changed, 4 ended, 8 cancelled.
    pub ph: u8,
    /// Within 1000.
    pub v: f64,
    #[serde(default)]
    pub vel: f64,
    #[serde(default)]
    pub inv: bool,
}

/// `portalCancel`: the sender took its input back on its own.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PortalCancel {
    #[serde(flatten)]
    pub stamp: Stamp,
}

fn one() -> u32 {
    1
}

fn yes() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ControlMessage;

    fn stamp(s: u64) -> Stamp {
        Stamp {
            s,
            cx: 4.0,
            cy: 5.0,
            f: 0,
        }
    }

    /// The literal JSON the Mac apps pin in `MacTests/PortalWireTests.swift`.
    /// The three implementations update separately: what one writes, the
    /// others must read.
    #[test]
    fn reads_what_the_mac_sender_writes() {
        let cases: Vec<(&str, ControlMessage)> = vec![
            (
                r#"{"type":"portalLeave","s":1,"cx":0,"cy":0,"f":0,"x":0.25,"y":1,"edge":"b"}"#,
                ControlMessage::PortalLeave(PortalLeave {
                    stamp: Stamp {
                        s: 1,
                        cx: 0.0,
                        cy: 0.0,
                        f: 0,
                    },
                    x: 0.25,
                    y: 1.0,
                    edge: "b".into(),
                }),
            ),
            (
                r#"{"type":"portalMove","s":2,"cx":-120.5,"cy":33,"f":131072}"#,
                ControlMessage::PortalMove(PortalMove {
                    stamp: Stamp {
                        s: 2,
                        cx: -120.5,
                        cy: 33.0,
                        f: flags::SHIFT,
                    },
                }),
            ),
            (
                r#"{"type":"portalButton","s":3,"cx":4,"cy":5,"f":0,"b":1,"down":true,"clicks":2}"#,
                ControlMessage::PortalButton(PortalButton {
                    stamp: stamp(3),
                    b: 1,
                    down: true,
                    clicks: 2,
                }),
            ),
            (
                r#"{"type":"portalScroll","s":4,"cx":4,"cy":5,"f":0,"dx":-3,"dy":12,"px":false}"#,
                ControlMessage::PortalScroll(PortalScroll {
                    stamp: stamp(4),
                    dx: -3,
                    dy: 12,
                    px: false,
                }),
            ),
            (
                r#"{"type":"portalKey","s":5,"cx":4,"cy":5,"f":1048576,"k":1,"down":false,"mod":false,"rep":true}"#,
                ControlMessage::PortalKey(PortalKey {
                    stamp: Stamp {
                        f: flags::COMMAND,
                        ..stamp(5)
                    },
                    k: 1,
                    down: false,
                    modifier: false,
                    rep: true,
                }),
            ),
            (
                r#"{"type":"portalCancel","s":7,"cx":4,"cy":5,"f":0}"#,
                ControlMessage::PortalCancel(PortalCancel { stamp: stamp(7) }),
            ),
            (
                r#"{"type":"portalGesture","s":8,"cx":4,"cy":5,"f":0,"g":"v","ph":4,"v":0.25,"vel":3.5,"inv":true}"#,
                ControlMessage::PortalGesture(PortalGesture {
                    stamp: stamp(8),
                    g: "v".into(),
                    ph: 4,
                    v: 0.25,
                    vel: 3.5,
                    inv: true,
                }),
            ),
        ];
        for (json, message) in cases {
            assert_eq!(
                ControlMessage::parse(json.as_bytes()).unwrap(),
                message,
                "{json}"
            );
        }
    }

    #[test]
    fn reads_what_the_mac_receiver_writes() {
        let offer =
            ControlMessage::parse(br#"{"type":"portal","edges":["l","t","q","t"]}"#).unwrap();
        let ControlMessage::Portal(offer) = offer else {
            panic!("not an offer")
        };
        // Unknown names are skipped; a repeated one counts once.
        assert_eq!(offer.edges(), vec![Edge::Left, Edge::Top]);

        let closed = ControlMessage::parse(br#"{"type":"portal","edges":[]}"#).unwrap();
        assert_eq!(closed, ControlMessage::Portal(PortalOffer::default()));

        assert_eq!(
            ControlMessage::parse(br#"{"type":"portalEnter","x":0.5,"y":0.25}"#).unwrap(),
            ControlMessage::PortalEnter(PortalEnter { x: 0.5, y: 0.25 })
        );
        assert_eq!(
            ControlMessage::parse(br#"{"type":"portalAlive"}"#).unwrap(),
            ControlMessage::PortalAlive
        );
    }

    /// What this crate writes, byte for byte. The Mac receiver reads `s`,
    /// `f`, `b`, `k`, `dx`, `dy`, `clicks` and `ph` as whole numbers: none of
    /// them may gain a decimal point.
    #[test]
    fn writes_whole_numbers_where_the_mac_receiver_wants_them() {
        let p = ControlMessage::PortalButton(PortalButton {
            stamp: stamp(3),
            b: 1,
            down: true,
            clicks: 2,
        })
        .to_payload()
        .unwrap();
        assert_eq!(
            p,
            br#"{"type":"portalButton","s":3,"cx":4.0,"cy":5.0,"f":0,"b":1,"down":true,"clicks":2}"#
        );
        let p = ControlMessage::PortalScroll(PortalScroll {
            stamp: stamp(4),
            dx: -3,
            dy: 12,
            px: true,
        })
        .to_payload()
        .unwrap();
        assert_eq!(
            p,
            br#"{"type":"portalScroll","s":4,"cx":4.0,"cy":5.0,"f":0,"dx":-3,"dy":12,"px":true}"#
        );
        let p = ControlMessage::PortalKey(PortalKey {
            stamp: Stamp {
                f: flags::SHIFT,
                ..stamp(5)
            },
            k: 0,
            down: true,
            modifier: false,
            rep: false,
        })
        .to_payload()
        .unwrap();
        assert_eq!(
            p,
            br#"{"type":"portalKey","s":5,"cx":4.0,"cy":5.0,"f":131072,"k":0,"down":true,"mod":false,"rep":false}"#
        );
        let p = ControlMessage::PortalLeave(PortalLeave {
            stamp: Stamp {
                s: 1,
                cx: 0.0,
                cy: 0.0,
                f: 0,
            },
            x: 0.25,
            y: 1.0,
            edge: Edge::Bottom.as_wire().into(),
        })
        .to_payload()
        .unwrap();
        assert_eq!(
            p,
            br#"{"type":"portalLeave","s":1,"cx":0.0,"cy":0.0,"f":0,"x":0.25,"y":1.0,"edge":"b"}"#
        );
        let p = ControlMessage::PortalCancel(PortalCancel { stamp: stamp(7) })
            .to_payload()
            .unwrap();
        assert_eq!(
            p,
            br#"{"type":"portalCancel","s":7,"cx":4.0,"cy":5.0,"f":0}"#
        );
        assert_eq!(
            ControlMessage::PortalAlive.to_payload().unwrap(),
            br#"{"type":"portalAlive"}"#
        );
    }

    #[test]
    fn a_known_portal_type_with_bad_fields_is_malformed_not_unknown() {
        assert!(ControlMessage::parse(br#"{"type":"portalKey","s":1}"#).is_err());
        assert!(
            ControlMessage::parse(br#"{"type":"portalButton","s":1,"b":1.5,"down":true}"#).is_err()
        );
        assert!(ControlMessage::parse(br#"{"type":"portalMove"}"#).is_err());
    }

    #[test]
    fn optional_fields_have_the_specs_defaults() {
        assert_eq!(
            ControlMessage::parse(br#"{"type":"portalButton","s":1,"b":0,"down":true}"#).unwrap(),
            ControlMessage::PortalButton(PortalButton {
                stamp: Stamp {
                    s: 1,
                    cx: 0.0,
                    cy: 0.0,
                    f: 0
                },
                b: 0,
                down: true,
                clicks: 1,
            })
        );
    }
}
