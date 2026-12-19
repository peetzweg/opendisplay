//! OpenDisplay tray app: runs the sender in the background with an icon in
//! the notification area (status, options, quit) instead of a console window.

#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

#[cfg(any(windows, test))]
mod devices;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() {
    tray::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("OpenDisplay runs on Windows only");
    std::process::exit(1);
}
