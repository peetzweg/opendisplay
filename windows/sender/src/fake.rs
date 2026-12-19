//! Stand-ins for the Win32 modules the session loop uses (`console`,
//! `cursor`, `display`, `input`, `video`), so the real loop in
//! [`crate::session`] runs in tests on any OS against a real receiver session
//! over loopback. A test sets what Windows and the encoder do in [`SCRIPT`]
//! and reads back what reached them. The Windows CI job runs none of this.

// Mirrors the real modules' surface; not every test uses all of it.
#![allow(dead_code)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::SeqCst};

/// What Windows and the encoder do, and what reached them.
pub struct Script {
    /// The screen is locked or shows a secure prompt.
    pub locked: AtomicBool,
    /// Another Windows session is at the console.
    pub inactive: AtomicBool,
    /// The streamed monitor's refresh rate.
    pub hz: AtomicU32,
    /// `Video::open` fails (the monitor's output is gone).
    pub open_fails: AtomicBool,
    /// `Video::grab` fails (Desktop Duplication lost access).
    pub grab_fails: AtomicBool,
    /// Capture never gets a first image of the screen.
    pub no_image: AtomicBool,
    /// The next this many `encode` calls return nothing (an asynchronous
    /// encoder that holds its output back).
    pub withhold: AtomicU32,
    /// Forced keyframes come out as P-frames (the encoder ignores the force).
    pub ignore_force: AtomicBool,
    /// `black_keyframe` fails.
    pub black_fails: AtomicBool,
    /// Encoded frames are padded to this many bytes (0: as they are).
    pub frame_bytes: AtomicUsize,
    pub opens: AtomicUsize,
    pub encodes: AtomicUsize,
    pub black_attempts: AtomicUsize,
    /// Input events that reached the injector.
    pub input: AtomicUsize,
    /// `Injector::release` calls (held contacts let go).
    pub input_released: AtomicUsize,
}

pub static SCRIPT: Script = Script {
    locked: AtomicBool::new(false),
    inactive: AtomicBool::new(false),
    hz: AtomicU32::new(60),
    open_fails: AtomicBool::new(false),
    grab_fails: AtomicBool::new(false),
    no_image: AtomicBool::new(false),
    withhold: AtomicU32::new(0),
    ignore_force: AtomicBool::new(false),
    black_fails: AtomicBool::new(false),
    frame_bytes: AtomicUsize::new(0),
    opens: AtomicUsize::new(0),
    encodes: AtomicUsize::new(0),
    black_attempts: AtomicUsize::new(0),
    input: AtomicUsize::new(0),
    input_released: AtomicUsize::new(0),
};

/// One loopback test at a time: they share [`SCRIPT`].
pub static SERIAL: Mutex<()> = Mutex::new(());

impl Script {
    /// Back to a healthy, unlocked 60 Hz Windows.
    pub fn reset(&self) {
        for b in [
            &self.locked,
            &self.inactive,
            &self.open_fails,
            &self.grab_fails,
            &self.no_image,
            &self.ignore_force,
            &self.black_fails,
        ] {
            b.store(false, SeqCst);
        }
        self.hz.store(60, SeqCst);
        self.withhold.store(0, SeqCst);
        for n in [
            &self.frame_bytes,
            &self.opens,
            &self.encodes,
            &self.black_attempts,
            &self.input,
            &self.input_released,
        ] {
            n.store(0, SeqCst);
        }
    }
}

/// Counts one off `n`, if any is left.
fn take(n: &AtomicU32) -> bool {
    let mut v = n.load(SeqCst);
    while v > 0 {
        match n.compare_exchange(v, v - 1, SeqCst, SeqCst) {
            Ok(_) => return true,
            Err(now) => v = now,
        }
    }
    false
}

/// Ends the fake black keyframe (a filler NAL unit), so a test can tell
/// it from a desktop image.
pub const BLACK_MARK: &[u8] = &[0, 0, 0, 1, 0x0c, 0xb1, 0xac, 0x80];

/// A real 320x180 H.264 stream: (keyframe with SPS/PPS, P-frame).
fn clip() -> &'static (Vec<u8>, Vec<u8>) {
    static CLIP: std::sync::OnceLock<(Vec<u8>, Vec<u8>)> = std::sync::OnceLock::new();
    CLIP.get_or_init(|| {
        let raw = include_bytes!("../../../linux/testdata/clip-320x180-30.h264");
        let aus = opendisplay_proto::video::access_units(raw);
        let idr = aus
            .iter()
            .find(|a| a.is_idr)
            .expect("an IDR")
            .annexb
            .clone();
        let p = aus
            .iter()
            .find(|a| !a.is_idr)
            .expect("a P-frame")
            .annexb
            .clone();
        (idr, p)
    })
}

pub mod console {
    use super::*;

    pub fn screen_locked() -> bool {
        SCRIPT.locked.load(SeqCst)
    }

    pub fn session_is_active() -> bool {
        !SCRIPT.inactive.load(SeqCst)
    }
}

pub mod cursor {
    use crate::monitor::Rect;
    use opendisplay_proto::control::CursorImg;

    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct CursorPos {
        pub x: f64,
        pub y: f64,
        pub visible: bool,
    }

    #[derive(Debug, Clone, Copy)]
    pub struct Handle(pub isize);

    pub fn poll(_: &Rect) -> (CursorPos, Option<Handle>) {
        let pos = CursorPos {
            x: 0.25,
            y: 0.5,
            visible: true,
        };
        (pos, None)
    }

    pub fn sprite(_: Handle, _: &Rect) -> Option<CursorImg> {
        None
    }
}

pub mod display {
    use super::*;

    pub fn refresh_hz(_: &str) -> Option<u32> {
        Some(SCRIPT.hz.load(SeqCst))
    }
}

pub mod input {
    use super::*;
    use crate::monitor::Rect;
    use opendisplay_proto::control::{Pencil, Proximity, Scroll, Touch};

    pub struct Injector;

    impl Injector {
        pub fn new(_: Rect) -> Self {
            Self
        }
        pub fn set_rect(&mut self, _: Rect) {}
        pub fn touch(&mut self, _: &Touch) {
            SCRIPT.input.fetch_add(1, SeqCst);
        }
        pub fn scroll(&mut self, _: &Scroll) {
            SCRIPT.input.fetch_add(1, SeqCst);
        }
        pub fn pencil(&mut self, _: &Pencil) {
            SCRIPT.input.fetch_add(1, SeqCst);
        }
        pub fn proximity(&mut self, _: &Proximity) {
            SCRIPT.input.fetch_add(1, SeqCst);
        }
        pub fn release(&mut self) {
            SCRIPT.input_released.fetch_add(1, SeqCst);
        }
    }

    impl Drop for Injector {
        fn drop(&mut self) {
            self.release();
        }
    }
}

pub mod video {
    use super::*;
    use crate::annexb::Encoded;
    use anyhow::{Result, bail};

    pub const SOFTWARE_MAX_FPS: u32 = 30;

    #[derive(Clone, Copy)]
    pub struct EncoderConfig {
        pub width: u32,
        pub height: u32,
        pub fps: u32,
        pub bitrate: u32,
        pub prefer_software: bool,
        pub low_power: bool,
    }

    pub struct Runtime;

    impl Runtime {
        pub fn start() -> Result<Self> {
            Ok(Self)
        }
    }

    pub struct Video {
        pub fps: u32,
        /// Encodes since the last keyframe came out (a P-frame needs one).
        started: bool,
    }

    impl Video {
        pub fn open(_: &str, cfg: &EncoderConfig) -> Result<Self> {
            SCRIPT.opens.fetch_add(1, SeqCst);
            if SCRIPT.open_fails.load(SeqCst) {
                bail!("no DXGI output");
            }
            Ok(Self {
                fps: cfg.fps,
                started: false,
            })
        }

        /// A static desktop: nothing new after the first image.
        pub fn grab(&mut self, timeout_ms: u32) -> Result<bool> {
            std::thread::sleep(std::time::Duration::from_millis(timeout_ms.min(5).into()));
            if SCRIPT.grab_fails.load(SeqCst) {
                bail!("AcquireNextFrame: access lost");
            }
            Ok(false)
        }

        pub fn have_frame(&self) -> bool {
            !SCRIPT.no_image.load(SeqCst)
        }

        pub fn wants_keyframe(&mut self) -> bool {
            false
        }

        pub fn encode(&mut self, idr: bool) -> Result<Vec<Encoded>> {
            SCRIPT.encodes.fetch_add(1, SeqCst);
            if take(&SCRIPT.withhold) {
                return Ok(Vec::new());
            }
            let keyframe = (idr && !SCRIPT.ignore_force.load(SeqCst)) || !self.started;
            self.started = true;
            let (i, p) = clip();
            let mut annexb = if keyframe { i.clone() } else { p.clone() };
            annexb.resize(annexb.len().max(SCRIPT.frame_bytes.load(SeqCst)), 0);
            Ok(vec![Encoded {
                annexb,
                idr: keyframe,
            }])
        }
    }

    pub fn black_keyframe(_: &str, cfg: &EncoderConfig) -> Result<(u32, Vec<Encoded>)> {
        SCRIPT.black_attempts.fetch_add(1, SeqCst);
        if SCRIPT.black_fails.load(SeqCst) {
            bail!("no DXGI output");
        }
        let mut annexb = clip().0.clone();
        annexb.extend_from_slice(BLACK_MARK);
        Ok((cfg.fps, vec![Encoded { annexb, idr: true }]))
    }
}
