//! OpenDisplay receiver for Windows (PROTOCOL.md, pv 3). Framing, control messages, video
//! frame layout and clock sync come from the shared `opendisplay-proto` and
//! `opendisplay-session` crates.
//!
//! The network and protocol layer ([`owner`], [`net`]) is portable and its tests run on any OS. Decoding,
//! presentation, the window and monitor queries are Win32 and build on Windows only.

/// `od-receiver <version>`, as the log and the tray tooltip show it (see build.rs).
pub const NAME_VERSION: &str = concat!("od-receiver ", env!("OD_RECEIVER_VERSION"));

pub mod config;
pub mod contact;
pub mod cursor;
pub mod logfile;
#[cfg(windows)]
pub mod mf;
#[cfg(windows)]
pub mod monitor;
pub mod net;
pub mod nv12;
pub mod owner;
pub mod path;
#[cfg(windows)]
pub mod present;
pub mod stats;
#[cfg(any(windows, test))]
pub mod video;
#[cfg(windows)]
pub mod window;

// Elsewhere the render loop is tested against stand-ins for the Win32 modules.
#[cfg(all(test, not(windows)))]
mod fake;
#[cfg(all(test, not(windows)))]
use fake::{mf, monitor, present, window};
