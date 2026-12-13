//! OpenDisplay receiver for Windows: independent implementation of PROTOCOL.md (pv 3).
//!
//! The network and protocol layer is portable and its tests run on any OS. Decoding,
//! presentation, the window and monitor queries are Win32 and build on Windows only.

pub mod clock;
pub mod config;
pub mod control;
pub mod cursor;
pub mod framing;
pub mod h264;
#[cfg(windows)]
pub mod mf;
#[cfg(windows)]
pub mod monitor;
pub mod net;
#[cfg(windows)]
pub mod present;
#[cfg(windows)]
pub mod video;
#[cfg(windows)]
pub mod window;

/// Protocol version this receiver speaks.
pub const PV: u32 = 3;
