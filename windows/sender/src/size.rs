//! The per-device display size, as the Mac sender has it (`DisplaySize` in
//! `Mac/DesktopPolicy.swift`), on Windows' terms. No Windows API here.
//!
//! macOS gives a display another size by rendering a larger or smaller
//! desktop. On Windows the virtual monitor keeps the receiver's pixels (the
//! stream stays 1:1) and its scaling changes instead, so what things "look
//! like" follows the Mac's factors as closely as Windows' scaling steps
//! allow.
//!
//! Windows also lays monitors out by their pixels, not by the size they
//! look like: a 1620x2160 iPad at 200% takes the room of a screen larger
//! than a 2560x1440 monitor at 100%, and the pointer crosses between them
//! at places that do not match what is on the desk. `real_size` trades
//! sharpness for that: the monitor gets the receiver's desktop in points at
//! 100% (810x1080 for that iPad), which the receiver enlarges.

use serde::{Deserialize, Serialize};

use crate::desktop::OutputMode;

/// The Mac sender's choices, relative to the receiver's default desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisplaySize {
    /// Looks like 0.8 of the default desktop.
    LargerText,
    #[default]
    Default,
    /// Looks like 1.25 of the default desktop.
    MoreSpace,
    /// The receiver's pixels at 100%.
    Native,
}

impl DisplaySize {
    pub const ALL: [DisplaySize; 4] = [
        Self::LargerText,
        Self::Default,
        Self::MoreSpace,
        Self::Native,
    ];

    /// As the Mac app names them.
    pub fn title(self) -> &'static str {
        match self {
            Self::LargerText => "Larger Text",
            Self::Default => "Default",
            Self::MoreSpace => "More Space",
            Self::Native => "Native (1x)",
        }
    }
}

/// How a receiver's virtual monitor is sized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sizing {
    pub size: DisplaySize,
    /// The desktop in points at 100% instead of the receiver's pixels
    /// scaled (see the module text).
    pub real_size: bool,
}

fn even(v: f64) -> u32 {
    ((v / 2.0).round() as u32 * 2).max(2)
}

/// The monitor for `default` (the receiver's default desktop: its pixels
/// and the Windows scaling that goes with them) under `sizing`. The default
/// sizing changes nothing.
pub fn output(default: &OutputMode, sizing: Sizing) -> OutputMode {
    let own = if default.scale.is_finite() && default.scale >= 1.0 {
        default.scale
    } else {
        1.0
    };
    let (width, height, scale) = match (sizing.real_size, sizing.size) {
        (_, DisplaySize::Native) => (default.width, default.height, 1.0),
        (false, DisplaySize::Default) => (default.width, default.height, own),
        (false, DisplaySize::LargerText) => (default.width, default.height, own / 0.8),
        // Windows does not scale below 100%.
        (false, DisplaySize::MoreSpace) => (default.width, default.height, (own / 1.25).max(1.0)),
        (true, size) => {
            let (w, h) = (
                even(f64::from(default.width) / own),
                even(f64::from(default.height) / own),
            );
            // At 100% already: More Space has nowhere to go.
            let scale = if size == DisplaySize::LargerText {
                1.25
            } else {
                1.0
            };
            (w, h, scale)
        }
    };
    OutputMode {
        width,
        height,
        scale,
        ..*default
    }
}

/// Windows' scaling steps, in percent.
pub const STEPS: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

/// The scaling Windows gives for a wanted `scale`: the nearest step at or
/// below it.
pub fn step(scale: f64) -> u32 {
    let percent = (scale * 100.0).round() as u32;
    STEPS
        .iter()
        .rev()
        .find(|&&s| s <= percent)
        .copied()
        .unwrap_or(100)
}

/// What a monitor looks like: its pixels over its scaling.
pub fn looks_like(mode: &OutputMode) -> (u32, u32) {
    let percent = step(mode.scale);
    (mode.width * 100 / percent, mode.height * 100 / percent)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IPAD: OutputMode = OutputMode {
        width: 1620,
        height: 2160,
        hz: 60,
        scale: 2.0,
    };

    fn sized(size: DisplaySize, real_size: bool) -> (u32, u32, u32) {
        let m = output(&IPAD, Sizing { size, real_size });
        (m.width, m.height, step(m.scale))
    }

    #[test]
    fn the_default_changes_nothing() {
        assert_eq!(output(&IPAD, Sizing::default()), IPAD);
        // A receiver at one and a half keeps its own scaling.
        let tablet = OutputMode { scale: 1.5, ..IPAD };
        assert_eq!(output(&tablet, Sizing::default()), tablet);
    }

    #[test]
    fn a_size_keeps_the_pixels_and_changes_the_scaling() {
        use DisplaySize::*;
        assert_eq!(sized(LargerText, false), (1620, 2160, 250));
        // 160% is not a step of Windows: the one below it.
        assert_eq!(sized(MoreSpace, false), (1620, 2160, 150));
        assert_eq!(sized(Native, false), (1620, 2160, 100));
        let looks = |size| {
            looks_like(&output(
                &IPAD,
                Sizing {
                    size,
                    real_size: false,
                },
            ))
        };
        assert_eq!(looks(Default), (810, 1080));
        assert_eq!(looks(LargerText), (648, 864));
        assert_eq!(looks(MoreSpace), (1080, 1440));
        assert_eq!(looks(Native), (1620, 2160));
    }

    #[test]
    fn a_real_size_monitor_has_the_pixels_it_looks_like() {
        use DisplaySize::*;
        assert_eq!(sized(Default, true), (810, 1080, 100));
        assert_eq!(sized(LargerText, true), (810, 1080, 125));
        assert_eq!(sized(MoreSpace, true), (810, 1080, 100));
        assert_eq!(sized(Native, true), (1620, 2160, 100));
        // The rate goes along.
        assert_eq!(
            output(
                &IPAD,
                Sizing {
                    size: Default,
                    real_size: true
                }
            )
            .hz,
            60
        );
        // A desktop at 100% is its own real size.
        let pc = OutputMode { scale: 1.0, ..IPAD };
        let same = output(
            &pc,
            Sizing {
                size: Default,
                real_size: true,
            },
        );
        assert_eq!((same.width, same.height, same.scale), (1620, 2160, 1.0));
        // Odd halves become even: the encoder needs even sizes.
        let odd = OutputMode {
            width: 2732,
            height: 2050,
            ..IPAD
        };
        let m = output(
            &odd,
            Sizing {
                size: Default,
                real_size: true,
            },
        );
        assert_eq!((m.width, m.height), (1366, 1026));
    }

    #[test]
    fn scaling_is_the_step_at_or_below() {
        assert_eq!(step(2.0), 200);
        assert_eq!(step(1.6), 150);
        assert_eq!(step(0.5), 100);
        assert_eq!(step(9.0), 500);
    }
}
