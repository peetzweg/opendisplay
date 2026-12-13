//! od-sender: a Windows sender for OpenDisplay (https://opendisplay.app).
//! Extends (or mirrors) the Windows desktop onto an iPad/iPhone running the
//! OpenDisplay receiver app, or an Android device, over Wi-Fi or USB. Wire protocol: PROTOCOL.md pv 3,
//! implemented by the upstream `opendisplay-proto`/`opendisplay-session` crates.
//!
//! Two front ends share this library: the `od-sender` CLI
//! (`src/main.rs`) and the `OpenDisplay` tray app (`src/bin/OpenDisplay.rs`).

/// The version this build reports; see build.rs.
pub const VERSION: &str = env!("OD_SENDER_VERSION");

pub mod adb;
pub mod annexb;
pub mod app;
pub mod capture;
pub mod cursor;
/// The desktop planner, shared with the Linux sender.
pub use opendisplay_session::desktop;
pub mod discover;
pub mod display;
pub mod doctor;
pub mod driver;
pub mod encoder;
pub mod input;
#[allow(dead_code)]
pub mod latest;
pub mod modes;
pub mod pause;
pub mod rate;
pub mod redial;
pub mod session;
pub mod usbmux;
