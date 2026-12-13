// Release builds run without a console (tray app); debug builds keep it for development.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() {
    app::main();
}

/// Elsewhere only the portable network layer and its tests are of use.
#[cfg(not(windows))]
fn main() {
    eprintln!("od-receiver runs on Windows only");
    std::process::exit(1);
}
