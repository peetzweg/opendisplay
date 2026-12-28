//! od-sender: a Windows sender for OpenDisplay (https://opendisplay.app).
//! Extends (or mirrors) the Windows desktop onto an iPad/iPhone running the
//! OpenDisplay receiver app, or an Android device, over Wi-Fi or USB. Wire protocol: PROTOCOL.md pv 3,
//! implemented by the upstream `opendisplay-proto`/`opendisplay-session` crates.
//!
//! Two front ends share this library: the `od-sender` CLI
//! (`src/main.rs`) and the `OpenDisplay` tray app (`src/bin/OpenDisplay/`).
//!
//! The session loop and the policy modules are portable and their tests run
//! on any OS, against stand-ins for the Win32 modules (`fake`). Capture,
//! encoding, input, displays and the driver are Win32 and build on Windows only.

/// The version this build reports; see build.rs.
pub const VERSION: &str = env!("OD_SENDER_VERSION");

/// xorshift64*: the same steps for the same seed, for the seeded
/// interleaving tests.
#[cfg(test)]
pub(crate) struct Rng(u64);

#[cfg(test)]
impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    /// A number below `n`.
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) % n
    }
}

pub mod adb;
pub mod annexb;
#[cfg(windows)]
pub mod app;
pub mod brightness;
#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod console;
#[cfg(windows)]
pub mod cursor;
/// The desktop planner, shared with the Linux sender.
pub use opendisplay_session::desktop;
pub mod discover;
#[cfg(windows)]
pub mod display;
#[cfg(windows)]
pub mod doctor;
#[cfg(windows)]
pub mod driver;
#[cfg(windows)]
pub mod encoder;
#[cfg(windows)]
pub mod input;
pub mod layout;
pub mod modes;
pub mod monitor;
pub mod pause;
pub mod rate;
pub mod redial;
#[cfg(any(windows, test))]
pub mod session;
pub mod size;
pub mod usbmux;
#[cfg(windows)]
pub mod video;

// Elsewhere the session loop is tested against stand-ins for the Win32 modules.
#[cfg(all(test, not(windows)))]
mod fake;
#[cfg(all(test, not(windows)))]
use fake::{console, cursor, display, input, video};
