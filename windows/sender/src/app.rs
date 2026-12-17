//! What both front ends (the `od-sender` CLI and the `OpenDisplay`
//! tray app) share: the run configuration, display backend choice, the
//! find-then-stream loop, and the one-sender-per-PC guard.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Result, bail};
use tracing::info;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::w;

use crate::desktop::{DesktopOptions, ScalePolicy};
use crate::discover;
use crate::display::{self, DisplayBackend, ExistingMonitor, Source};
use crate::session::{self, Status, StatusFn};

#[derive(Clone, PartialEq)]
pub struct RunConfig {
    /// See `discover::resolve`: name/id, ip, `usb`, `wifi`, or `None` (the
    /// cable, and the network only for `receiver`).
    pub to: Option<String>,
    /// The id of the receiver the user picked: only it is streamed to.
    pub receiver: Option<String>,
    /// `virtual`, `primary`, `DISPLAYn`, `path:<monitor device path>`, or
    /// `auto` (virtual when there is one, else the primary monitor).
    pub display: String,
    pub resize: Option<bool>,
    pub desktop: DesktopOptions,
    pub bitrate: Option<u32>,
    pub software_encoder: bool,
    /// Keep waiting when the receiver's app is closed.
    pub stay: bool,
    /// Keep looking until a receiver appears.
    pub wait: bool,
    /// Battery saver: 30 fps cap, lower bitrate, fastest encoder preset.
    pub battery_saver: bool,
    /// With several runs in one process: which virtual monitor this one
    /// takes when it is free (see `monitor::VirtualMonitor::sharing`).
    pub screen: Option<usize>,
    /// With several runs in one process: the one cabled device this run may
    /// dial, `usb:<udid>` or `adb:<serial>` (see `discover::Target::only`).
    pub cable: Option<String>,
    /// The display size chosen for the receiver (the tray app's Size).
    pub sizing: crate::size::Sizing,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            to: None,
            receiver: None,
            display: DEFAULT_DISPLAY.into(),
            resize: None,
            desktop: DesktopOptions {
                scale: ScalePolicy::Mac,
                max_fps: None,
                max_output_edge: None,
            },
            bitrate: None,
            software_encoder: false,
            stay: true,
            wait: true,
            battery_saver: false,
            screen: None,
            cable: None,
            sizing: Default::default(),
        }
    }
}

pub use crate::monitor::DEFAULT_DISPLAY;

/// `primary`, `DISPLAYn` / `\\.\DISPLAYn`, or `path:<monitor device path>`.
pub fn monitor_source(display: &str) -> Source {
    match display {
        "primary" => Source::Primary,
        d if d.starts_with("path:") => Source::Path(d[5..].to_string()),
        d if d.starts_with(r"\\.\") => Source::Name(d.to_string()),
        d => Source::Name(format!(r"\\.\{}", d.to_uppercase())),
    }
}

pub fn backend(
    display: &str,
    resize: Option<bool>,
    screen: Option<usize>,
) -> Box<dyn DisplayBackend> {
    match display {
        "auto" => return Box::new(display::AutoDisplay::default()),
        "virtual" => return Box::new(display::virtual_monitor(screen)),
        _ => {}
    }
    let source = monitor_source(display);
    let resize = resize.unwrap_or(false) && matches!(source, Source::Name(_));
    Box::new(ExistingMonitor::new(source, resize))
}

/// Physical pixels everywhere: capture, cursor and input share one space.
pub fn set_dpi_awareness() {
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
}

/// Find the receiver (retrying with `wait`) and stream until `stop`.
pub fn run(cfg: &RunConfig, stop: Arc<AtomicBool>, status: Option<StatusFn>) -> Result<()> {
    let report = |s: Status| {
        if let Some(f) = &status {
            f(s)
        }
    };
    report(Status::Searching);
    let target = loop {
        if stop.load(Ordering::Relaxed) {
            report(Status::Stopped);
            return Ok(());
        }
        match discover::resolve(
            cfg.to.as_deref(),
            cfg.receiver.as_deref(),
            Duration::from_secs(3),
        ) {
            Ok(t) => break t.only(cfg.cable.as_deref()),
            Err(e) if cfg.wait => {
                info!("{e:#}; looking again");
                std::thread::sleep(Duration::from_secs(2));
            }
            Err(e) => return Err(e),
        }
    };
    // The ADB forward this run may make: to its own Android device, or to
    // whichever answers (only a run alone in its process takes any).
    let forward = match &target.cable {
        discover::Cable::Android(Some(serial)) => Some(Some(serial.clone())),
        discover::Cable::Android(None) | discover::Cable::Any => Some(None),
        _ => None,
    };
    let backend = backend(&cfg.display, cfg.resize, cfg.screen);
    info!("display: {}", backend.name());
    let mut desktop = cfg.desktop;
    if cfg.battery_saver {
        let cap = session::POWER_SAVING_FPS;
        desktop.max_fps = Some(desktop.max_fps.map_or(cap, |f| f.min(cap)));
    }
    let r = session::run(
        target,
        backend,
        session::Options {
            desktop,
            bitrate: cfg.bitrate,
            software_encoder: cfg.software_encoder,
            exit_on_close: !cfg.stay,
            status: status.clone(),
            power_saving: cfg.battery_saver,
            grace: session::GRACE,
            sizing: cfg.sizing,
        },
        stop,
    );
    if let Some(serial) = forward {
        crate::adb::shutdown(serial.as_deref());
    }
    report(Status::Stopped);
    r
}

/// Only one sender may drive a receiver (it always takes the newest
/// connection), so only one runs per user session, CLI or tray.
pub struct SingleInstance(HANDLE);

impl SingleInstance {
    pub fn acquire() -> Result<Self> {
        unsafe {
            let h = CreateMutexW(None, true, w!("Local\\OpenDisplaySender"))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(h);
                bail!(
                    "OpenDisplay is already running (see the tray icon, or another od-sender window)"
                );
            }
            Ok(Self(h))
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
