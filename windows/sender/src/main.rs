//! od-sender: a Windows sender for OpenDisplay (https://opendisplay.app).
//! Extends (or mirrors) the Windows desktop onto an iPad/iPhone or Android device running the
//! OpenDisplay receiver app, over Wi-Fi or USB. Wire protocol: PROTOCOL.md pv 3,
//! implemented by the upstream `opendisplay-proto`/`opendisplay-session` crates.

// The parser is portable (and tested anywhere); the commands are Windows'.
#[cfg_attr(not(windows), allow(dead_code))]
mod args;
#[cfg(windows)]
mod cli;

#[cfg(windows)]
fn main() {
    cli::main();
}

/// Elsewhere only the portable library and its tests are of use.
#[cfg(not(windows))]
fn main() {
    eprintln!("od-sender runs on Windows only");
    std::process::exit(1);
}
