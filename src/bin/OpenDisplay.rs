//! OpenDisplay tray app: runs the sender in the background with an icon in
//! the notification area (status, options, quit) instead of a console window.

#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use opendisplay_win::app::{self, RunConfig, SingleInstance};
use opendisplay_win::session::Status;
use opendisplay_win::{discover, display, driver, usbmux};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_3DFACE, CreateFontIndirectW, DeleteObject, GetSysColorBrush, HFONT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const WM_TRAY: u32 = WM_APP + 1;
const WM_STATUS: u32 = WM_APP + 2;
/// Open the menu next to the icon (keyboard activation, scripted screenshots).
const WM_MENU_AT_ICON: u32 = WM_APP + 3;
/// A device scan finished; the result is in `SCAN_RESULT`.
const WM_DEVICES: u32 = WM_APP + 4;
/// Show the main window (tray click, menu, or a second launch of the app).
const WM_OPEN_WINDOW: u32 = WM_APP + 5;
/// A driver command started by `run_cli` finished.
const WM_CLI_DONE: u32 = WM_APP + 6;

const TRAY_CLASS: PCWSTR = w!("OpenDisplayTray");
const WINDOW_CLASS: PCWSTR = w!("OpenDisplayWindow");

// Main window controls. 1 and 2 are IDOK/IDCANCEL (Enter/Esc).
const IDC_CONNECT: usize = 1;
const IDC_CLOSE: usize = 2;
const IDC_REFRESH: usize = 201;
const IDC_DISCONNECT: usize = 203;
const IDC_LIST: usize = 204;
const IDC_CONNECT_ALL: usize = 205;
/// Rescan while the window is open.
const SCAN_TIMER: usize = 1;

const ID_STATUS: usize = 1;
const ID_OPEN: usize = 2;
const ID_TOGGLE: usize = 3;
const ID_EXTEND: usize = 10;
const ID_MIRROR: usize = 11;
/// Mirror one specific screen: ID_MIRROR_SCREEN + index into `MIRROR_CHOICES`.
const ID_MIRROR_SCREEN: usize = 100;
const ID_CONN_AUTO: usize = 20;
const ID_CONN_USB: usize = 21;
const ID_CONN_WIFI: usize = 22;
const ID_SAVER_OFF: usize = 40;
const ID_SAVER_ON: usize = 41;
const ID_SAVER_AUTO: usize = 42;
const ID_AUTOSTART: usize = 30;
const ID_LOG: usize = 31;
const ID_OPEN_LOG: usize = 32;
const ID_INSTALL_DRIVER: usize = 33;
const ID_QUIT: usize = 99;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("OpenDisplay");

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_into(dst: &mut [u16], s: &str) {
    let src: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..src.len()].copy_from_slice(&src);
    dst[src.len()] = 0;
}

// --- settings ---------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum DisplayMode {
    #[default]
    Extend,
    Mirror,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Connection {
    #[default]
    Auto,
    Usb,
    Wifi,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum BatterySaver {
    #[default]
    Off,
    On,
    /// On while the PC runs on battery or Windows' energy saver is on.
    Auto,
}

/// Running on battery, or Windows' battery/energy saver is on.
fn on_battery() -> bool {
    let mut ps = windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
    let ok = unsafe { windows::Win32::System::Power::GetSystemPowerStatus(&mut ps).is_ok() };
    ok && (ps.ACLineStatus == 0 || ps.SystemStatusFlag == 1)
}

/// The screens offered in the Mirror submenu the last time it was built
/// (monitor device paths), so a menu command can be mapped back to one.
static MIRROR_CHOICES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// The real (non-virtual) screens: (device path, label for the menu).
fn mirror_screens() -> Vec<(String, String)> {
    display::monitors()
        .into_iter()
        .filter(|m| !display::looks_virtual(m) && !m.device_path.is_empty())
        .map(|m| {
            let name = if m.friendly.is_empty() { m.device_name.trim_start_matches(r"\\.\").to_string() } else { m.friendly.clone() };
            let (w, h) = m.size();
            let main = if m.primary { ", main" } else { "" };
            (m.device_path.clone(), format!("{name} ({w}x{h}{main})"))
        })
        .collect()
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Settings {
    display: DisplayMode,
    /// With `Mirror`: the device path of the screen to mirror, or the main screen.
    mirror_screen: Option<String>,
    /// Its name for the status text.
    mirror_label: String,
    connection: Connection,
    /// The devices picked in the window, each streamed to at the same time.
    /// Empty: whichever single device is found.
    devices: Vec<SavedDevice>,
    battery_saver: BatterySaver,
    log_file: bool,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct SavedDevice {
    /// A `--to` value: `usb:<serial>`, or a receiver's Bonjour id/name.
    to: String,
    /// Its name for the status text and the device list.
    label: String,
}

/// One sender session the controller should be running.
#[derive(Clone)]
struct SessionSpec {
    /// The device's `SavedDevice::to`, or `AUTO_KEY`.
    key: String,
    /// Changes when the session has to be restarted.
    signature: String,
    config: RunConfig,
}

/// The session that takes whichever device is found.
const AUTO_KEY: &str = "auto";

fn data_dir(var: &str) -> PathBuf {
    let base = std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("OpenDisplay")
}

fn settings_path() -> PathBuf {
    data_dir("APPDATA").join("settings.json")
}

fn log_path() -> PathBuf {
    data_dir("LOCALAPPDATA").join("opendisplay.log")
}

impl Settings {
    fn load() -> Self {
        std::fs::read(settings_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self) {
        let p = settings_path();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        if let Ok(j) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(p, j);
        }
    }

    fn saver_active(&self) -> bool {
        match self.battery_saver {
            BatterySaver::Off => false,
            BatterySaver::On => true,
            BatterySaver::Auto => on_battery(),
        }
    }

    /// The sessions to run: one per picked device, or the automatic one.
    /// `address` gives a Wi-Fi device's current `ip:port`, when known.
    fn sessions(&self, address: impl Fn(&str) -> Option<String>) -> Vec<SessionSpec> {
        let base = RunConfig {
            battery_saver: self.saver_active(),
            display: match self.display {
                DisplayMode::Extend => "auto".into(),
                DisplayMode::Mirror => match &self.mirror_screen {
                    Some(path) => format!("path:{path}"),
                    None => "primary".into(),
                },
            },
            ..RunConfig::default()
        };
        let spec = |key: &str, to: Option<String>| SessionSpec {
            key: key.to_string(),
            signature: format!("{to:?} {} {}", base.display, base.battery_saver),
            config: RunConfig { to, ..base.clone() },
        };
        if self.devices.is_empty() {
            let to = match self.connection {
                Connection::Auto => None,
                Connection::Usb => Some("usb".into()),
                Connection::Wifi => Some("wifi".into()),
            };
            return vec![spec(AUTO_KEY, to)];
        }
        // By address a Wi-Fi device is dialed directly; by name the sender
        // would first try the cable, which may lead to another device.
        self.devices.iter().map(|d| spec(&d.to, Some(address(&d.to).unwrap_or_else(|| d.to.clone())))).collect()
    }

    /// Virtual screens needed: one per device that extends the desktop.
    fn screens_needed(&self) -> u32 {
        match self.display {
            DisplayMode::Extend => self.devices.len().max(1) as u32,
            DisplayMode::Mirror => 0,
        }
    }

    fn label_of(&self, key: &str) -> &str {
        self.devices.iter().find(|d| d.to == key).map_or("an iPad/iPhone", |d| d.label.as_str())
    }
}

// --- log file (off unless enabled in the menu) -------------------------------

static LOG_ON: AtomicBool = AtomicBool::new(false);
static LOG_FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);

struct GatedLog;

impl Write for GatedLog {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if LOG_ON.load(Ordering::Relaxed) {
            let mut f = LOG_FILE.lock().unwrap_or_else(|e| e.into_inner());
            if f.is_none() {
                let p = log_path();
                let _ = std::fs::create_dir_all(p.parent().unwrap());
                // Start over when it gets big.
                if std::fs::metadata(&p).is_ok_and(|m| m.len() > 5 << 20) {
                    let _ = std::fs::remove_file(&p);
                }
                *f = std::fs::OpenOptions::new().create(true).append(true).open(p).ok();
            }
            if let Some(f) = f.as_mut() {
                let _ = f.write_all(buf);
            }
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn init_logging() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new("info"))
        .with_target(false)
        .with_ansi(false)
        .with_writer(|| GatedLog)
        .init();
}

// --- the sender, on a controller thread -----------------------------------

enum Control {
    /// Run exactly these sessions: stop the others, start the missing ones,
    /// and leave unchanged ones alone unless `restart` is set (the driver
    /// was installed or changed under them).
    Set { sessions: Vec<SessionSpec>, restart: bool },
    Quit(Sender<()>),
}

#[derive(Clone, PartialEq)]
enum TrayStatus {
    Starting,
    Status(Status),
    Error(String),
}

/// The state of each running session, by `SessionSpec::key`, in start order.
static STATUS: Mutex<Vec<(String, TrayStatus)>> = Mutex::new(Vec::new());
static HWND_TRAY: AtomicIsize = AtomicIsize::new(0);

/// Record a session's state (`None`: it is gone) and tell the UI.
fn post_status(key: &str, s: Option<TrayStatus>) {
    {
        let mut all = STATUS.lock().unwrap_or_else(|e| e.into_inner());
        let at = all.iter().position(|(k, _)| k == key);
        match (at, s) {
            (Some(i), Some(s)) => all[i].1 = s,
            (None, Some(s)) => all.push((key.to_string(), s)),
            (Some(i), None) => {
                all.remove(i);
            }
            (None, None) => {}
        }
    }
    let h = HWND_TRAY.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), WM_STATUS, WPARAM(0), LPARAM(0));
        }
    }
}

struct Running {
    key: String,
    signature: String,
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

/// Stop sessions: signal all of them first, so they wind down together.
fn stop_sessions(sessions: Vec<Running>) {
    for r in &sessions {
        r.stop.store(true, Ordering::Relaxed);
    }
    for r in sessions {
        let _ = r.handle.join();
        post_status(&r.key, None);
    }
}

fn start_session(spec: SessionSpec) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let (s, key, config) = (stop.clone(), spec.key.clone(), spec.config);
    post_status(&key, Some(TrayStatus::Starting));
    let handle = std::thread::spawn(move || {
        let k = key.clone();
        let status: opendisplay_win::session::StatusFn =
            Arc::new(move |st: Status| post_status(&k, Some(TrayStatus::Status(st))));
        if let Err(e) = app::run(&config, s, Some(status)) {
            tracing::error!("{e:#}");
            post_status(&key, Some(TrayStatus::Error(format!("{e:#}"))));
        }
    });
    Running { key: spec.key, signature: spec.signature, stop, handle }
}

fn controller(rx: Receiver<Control>) {
    let mut running: Vec<Running> = Vec::new();
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Control::Set { sessions, restart } => {
                let keep = |r: &Running| !restart && sessions.iter().any(|s| s.key == r.key && s.signature == r.signature);
                let (kept, gone): (Vec<_>, Vec<_>) = running.into_iter().partition(keep);
                stop_sessions(gone);
                running = kept;
                for spec in sessions {
                    if !running.iter().any(|r| r.key == spec.key) {
                        running.push(start_session(spec));
                    }
                }
            }
            Control::Quit(ack) => {
                stop_sessions(running);
                let _ = ack.send(());
                return;
            }
        }
    }
}

// --- device scan (for the window's list) ---------------------------------------

/// One row of the device list.
#[derive(Clone, PartialEq)]
struct DeviceEntry {
    /// What identifies the device in `Settings::devices`.
    to: String,
    label: String,
    /// A Wi-Fi device's `ip:port` at the last scan.
    address: Option<String>,
    /// Seen by the last scan (picked devices stay listed when they are not).
    available: bool,
}

struct ScanResult {
    devices: Vec<DeviceEntry>,
    /// Why the cable cannot be used (Apple's USB service is missing).
    usb_error: Option<String>,
}

static SCAN_RESULT: Mutex<Option<ScanResult>> = Mutex::new(None);
static SCANNING: AtomicBool = AtomicBool::new(false);

/// "…" plus the last six characters: enough to tell two devices apart.
fn short_serial(serial: &str) -> String {
    let tail: String = serial.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
    format!("…{tail}")
}

fn usb_label(d: &usbmux::UsbDevice) -> String {
    // Apple's USB product ids for devices in normal mode.
    let kind = match d.product_id {
        Some(0x12AB) => "iPad",
        Some(0x12A8) => "iPhone",
        _ => "Apple device",
    };
    format!("{kind} on USB cable ({})", short_serial(&d.serial))
}

fn scan() -> ScanResult {
    let mut devices = Vec::new();
    let usb_error = match usbmux::list_devices() {
        Ok(list) => {
            for d in &list {
                devices.push(DeviceEntry { to: format!("usb:{}", d.serial), label: usb_label(d), address: None, available: true });
            }
            None
        }
        Err(e) => Some(format!("{e:#}")),
    };
    match discover::browse(Duration::from_secs(2)) {
        Ok(found) => {
            for r in found {
                devices.push(DeviceEntry {
                    label: format!("{} on Wi-Fi ({})", r.name, r.addr.ip()),
                    address: Some(r.addr.to_string()),
                    to: r.id.unwrap_or(r.name),
                    available: true,
                });
            }
        }
        Err(e) => tracing::warn!("device scan: {e:#}"),
    }
    ScanResult { devices, usb_error }
}

/// Scan in the background and tell `window` when the result is ready.
fn start_scan(window: HWND) {
    if window.is_invalid() || SCANNING.swap(true, Ordering::Relaxed) {
        return;
    }
    let target = window.0 as isize;
    std::thread::spawn(move || {
        let result = scan();
        *SCAN_RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        SCANNING.store(false, Ordering::Relaxed);
        unsafe {
            let _ = PostMessageW(Some(HWND(target as _)), WM_DEVICES, WPARAM(0), LPARAM(0));
        }
    });
}

// --- UI state (UI thread only) ------------------------------------------------

/// The main window and its controls. All null when it could not be created.
#[derive(Clone, Copy, Default)]
struct Window {
    hwnd: HWND,
    status: HWND,
    list_title: HWND,
    list: HWND,
    hint: HWND,
    refresh: HWND,
    connect: HWND,
    disconnect: HWND,
    connect_all: HWND,
    close: HWND,
}

struct Ui {
    hwnd: HWND,
    hinst: HINSTANCE,
    settings: Settings,
    control: Sender<Control>,
    /// The running sessions and their state, by key (a copy of `STATUS`).
    sessions: Vec<(String, TrayStatus)>,
    /// Battery saver state the running sessions were started with.
    saver_applied: bool,
    /// Disconnected by the user: nothing streams until Connect.
    paused: bool,
    window: Window,
    font: HFONT,
    /// What the last scan found.
    scanned: Vec<DeviceEntry>,
    /// The device rows of the list, after its "Automatic" row.
    devices: Vec<DeviceEntry>,
    usb_error: Option<String>,
}

thread_local! {
    static UI: std::cell::RefCell<Option<Ui>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` on the UI state. Never call Win32 functions that pump messages
/// (TrackPopupMenu, MessageBox, waiting for the controller) inside `f`: the
/// window procedure re-enters and would find the state borrowed. A nested
/// call gets `None` instead of a panic.
fn with_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    UI.with(|u| match u.try_borrow_mut() {
        Ok(mut ui) => ui.as_mut().map(f),
        Err(_) => {
            tracing::warn!("UI state busy; event dropped");
            None
        }
    })
}

static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// What a menu command asks for beyond changing settings; done by the caller
/// after the UI state is released.
enum Action {
    None,
    OpenWindow,
    Quit,
}

impl Ui {
    /// The state of the session for `key`, if one is running.
    fn session(&self, key: &str) -> Option<&TrayStatus> {
        self.sessions.iter().find(|(k, _)| k == key).map(|(_, s)| s)
    }

    /// How many devices are being streamed to.
    fn streaming(&self) -> usize {
        self.sessions.iter().filter(|(_, s)| matches!(s, TrayStatus::Status(Status::Streaming { .. }))).count()
    }

    /// Text and icon (1 waiting, 2 active, 3 warning) for the tray and the window.
    fn status_text(&self) -> (String, u16) {
        let (text, icon) = self.base_status_text();
        if self.saver_applied && self.streaming() > 0 {
            (format!("{text} (battery saver)"), icon)
        } else {
            (text, icon)
        }
    }

    fn base_status_text(&self) -> (String, u16) {
        if self.paused {
            return ("Disconnected".into(), 1);
        }
        match self.sessions.as_slice() {
            [] => (self.waiting_text(AUTO_KEY), 1),
            [(key, status)] => self.session_text(key, status),
            all => {
                let warning = all.iter().any(|(k, s)| self.session_text(k, s).1 == 3);
                let on = self.streaming();
                let icon = if warning { 3 } else if on > 0 { 2 } else { 1 };
                (format!("{on} of {} devices connected", all.len()), icon)
            }
        }
    }

    fn waiting_text(&self, key: &str) -> String {
        if key != AUTO_KEY {
            return format!("Waiting for {} (open OpenDisplay on it)", self.settings.label_of(key));
        }
        match self.settings.connection {
            Connection::Usb => "Waiting for an iPad/iPhone on USB".into(),
            Connection::Wifi => "Looking for an iPad/iPhone on Wi-Fi".into(),
            Connection::Auto => "Waiting for an iPad/iPhone (open OpenDisplay on it)".into(),
        }
    }

    /// One session's state in words, and its icon.
    fn session_text(&self, key: &str, status: &TrayStatus) -> (String, u16) {
        let mirror_chosen = self.settings.display == DisplayMode::Mirror;
        match status {
            TrayStatus::Starting | TrayStatus::Status(Status::Searching) => (self.waiting_text(key), 1),
            TrayStatus::Status(Status::Streaming { device, usb, extended, width, height, .. }) => {
                let link = if *usb { "USB" } else { "Wi-Fi" };
                if *extended {
                    (format!("{device} over {link}: second screen {width}x{height}"), 2)
                } else {
                    let what = match (&self.settings.mirror_screen, mirror_chosen) {
                        (Some(_), true) if !self.settings.mirror_label.is_empty() => self.settings.mirror_label.clone(),
                        _ => "the main screen".into(),
                    };
                    (format!("{device} over {link}: mirroring {what}"), if mirror_chosen { 2 } else { 3 })
                }
            }
            TrayStatus::Status(Status::DeviceAsleep) => ("Device locked; reconnects when unlocked".into(), 1),
            TrayStatus::Status(Status::AppClosed) => ("OpenDisplay app closed on the device; waiting".into(), 1),
            TrayStatus::Status(Status::Stopped) => ("Stopped".into(), 1),
            TrayStatus::Error(e) => (format!("Error: {e}"), 3),
        }
    }

    fn icon(&self, id: u16) -> HICON {
        unsafe { LoadIconMetric(Some(self.hinst), PCWSTR(id as usize as *const u16), LIM_SMALL).unwrap_or_default() }
    }

    fn notify(&self, msg: NOTIFY_ICON_MESSAGE, balloon: Option<(&str, &str)>) {
        let (text, icon) = self.status_text();
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icon(icon),
            ..Default::default()
        };
        copy_into(&mut nid.szTip, &format!("OpenDisplay\n{text}"));
        if let Some((title, body)) = balloon {
            nid.uFlags |= NIF_INFO;
            nid.dwInfoFlags = NIIF_INFO;
            copy_into(&mut nid.szInfoTitle, title);
            copy_into(&mut nid.szInfo, body);
        }
        unsafe {
            let _ = Shell_NotifyIconW(msg, &nid);
            let _ = DestroyIcon(nid.hIcon);
        }
    }

    fn on_status(&mut self) {
        let new = STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let old = std::mem::replace(&mut self.sessions, new);
        let was_streaming =
            |key: &str| old.iter().any(|(k, s)| k == key && matches!(s, TrayStatus::Status(Status::Streaming { .. })));
        let mut balloon = None;
        let mut twins: Vec<String> = Vec::new();
        for (key, status) in &self.sessions {
            let TrayStatus::Status(Status::Streaming { device, id, usb, .. }) = status else { continue };
            if !was_streaming(key) {
                balloon = Some((format!("Connected to {device}"), self.session_text(key, status).0));
            }
            // The device on this cable was also picked by its Wi-Fi name. A
            // receiver takes one sender connection: keep the cable.
            if let (true, Some(id)) = (*usb, id) {
                if !key.eq_ignore_ascii_case(id) && self.settings.devices.iter().any(|d| d.to.eq_ignore_ascii_case(id)) {
                    twins.push(id.clone());
                }
            }
        }
        if !twins.is_empty() {
            self.settings.devices.retain(|d| !twins.iter().any(|t| t.eq_ignore_ascii_case(&d.to)));
            self.apply();
        }
        self.notify(NIM_MODIFY, balloon.as_ref().map(|(t, b)| (t.as_str(), b.as_str())));
        self.rebuild_devices();
        self.refresh_window();
    }

    /// The sessions that should be running now.
    fn specs(&self) -> Vec<SessionSpec> {
        if self.paused {
            return Vec::new();
        }
        let address = |to: &str| self.scanned.iter().find(|d| d.to == to).and_then(|d| d.address.clone());
        self.settings.sessions(address)
    }

    /// Tell the controller which sessions to run. When more devices extend
    /// the desktop than the driver has screens, add screens first (an
    /// administrator prompt); `WM_CLI_DONE` then starts the sessions.
    fn send_sessions(&self, restart: bool) {
        let needed = if self.paused { 0 } else { self.settings.screens_needed().min(driver::MAX_MONITORS) };
        if needed > 1 && driver::installed() && needed > driver::monitor_count() && run_cli(format!("set-monitors {needed}")) {
            return;
        }
        let _ = self.control.send(Control::Set { sessions: self.specs(), restart });
    }

    /// Save the settings and bring the running sessions in line with them.
    fn apply(&mut self) {
        self.settings.save();
        self.saver_applied = self.settings.saver_active();
        LOG_ON.store(self.settings.log_file, Ordering::Relaxed);
        self.send_sessions(false);
        self.notify(NIM_MODIFY, None);
        self.refresh_window();
    }

    /// Also connect to the device of a list row (`None`: the "Automatic"
    /// row, a single session with whichever device is found).
    fn connect(&mut self, row: Option<DeviceEntry>) {
        if self.paused {
            self.settings.devices.clear();
        }
        match row {
            None => self.settings.devices.clear(),
            Some(d) if self.settings.devices.iter().any(|s| s.to == d.to) => {}
            Some(d) => self.settings.devices.push(SavedDevice { to: d.to, label: d.label }),
        }
        self.paused = false;
        self.apply();
        self.rebuild_devices();
    }

    /// Connect to every device found, each as its own screen. A cabled
    /// device with the app open is usually listed on Wi-Fi as well, and
    /// which Wi-Fi entry is which cable is only known once it streams: with
    /// devices on the cable, take those (Wi-Fi ones can be added with Connect).
    fn connect_all(&mut self) {
        let cabled = self.devices.iter().any(|d| d.available && d.to.starts_with("usb:"));
        self.settings.devices = self
            .devices
            .iter()
            .filter(|d| d.available && (!cabled || d.to.starts_with("usb:")))
            .map(|d| SavedDevice { to: d.to.clone(), label: d.label.clone() })
            .collect();
        self.paused = false;
        self.apply();
        self.rebuild_devices();
    }

    /// Disconnect the device of a list row; with the "Automatic" row, a row
    /// that is not connected, or the last device: disconnect everything.
    fn disconnect(&mut self, row: Option<DeviceEntry>) {
        let picked = row.filter(|d| self.settings.devices.iter().any(|s| s.to == d.to));
        match picked {
            Some(d) if self.settings.devices.len() > 1 => self.settings.devices.retain(|s| s.to != d.to),
            _ => self.paused = true,
        }
        self.apply();
        self.rebuild_devices();
    }

    // --- main window ---

    fn set_text(&self, control: HWND, text: &str) {
        if !control.is_invalid() {
            let t = wide(text);
            unsafe {
                let _ = SetWindowTextW(control, PCWSTR(t.as_ptr()));
            }
        }
    }

    /// Status line, hint and button states.
    fn refresh_window(&self) {
        let w = &self.window;
        if w.hwnd.is_invalid() {
            return;
        }
        self.set_text(w.status, &self.status_text().0);
        let hint = match &self.usb_error {
            Some(_) => "To use the USB cable, install Apple Devices from the Microsoft Store.",
            None => "Open the OpenDisplay app on each iPad or iPhone so it shows up here. Every connected device becomes its own screen.",
        };
        self.set_text(w.hint, hint);
        unsafe {
            let _ = EnableWindow(w.disconnect, !self.paused);
        }
    }

    /// The selected list row: `None` when nothing is selected, `Some(None)`
    /// for the "Automatic" row.
    fn selected(&self) -> Option<Option<DeviceEntry>> {
        let i = unsafe { SendMessageW(self.window.list, LB_GETCURSEL, None, None).0 };
        match i {
            i if i < 0 => None,
            0 => Some(None),
            i => self.devices.get(i as usize - 1).cloned().map(Some),
        }
    }

    /// What a picked device's session is doing, for its list row.
    fn row_state(&self, key: &str) -> &'static str {
        match self.session(key) {
            Some(TrayStatus::Status(Status::Streaming { .. })) => "connected",
            Some(TrayStatus::Status(Status::DeviceAsleep)) => "locked",
            Some(TrayStatus::Status(Status::AppClosed)) => "app closed on the device",
            Some(TrayStatus::Error(_)) => "error",
            _ => "waiting",
        }
    }

    /// Rebuild the list from `self.devices`, selecting the row for `keep`
    /// (a device's `to`; `Some(None)`: the "Automatic" row) or else a
    /// connected device.
    fn fill_list(&self, keep: Option<Option<String>>) {
        let list = self.window.list;
        if list.is_invalid() {
            return;
        }
        let picked = &self.settings.devices;
        let state = |key: &str, on: bool| match on && !self.paused {
            true => format!("  \u{2014}  {}", self.row_state(key)),
            false => String::new(),
        };
        let add = |text: &str| {
            let t = wide(text);
            unsafe {
                SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(t.as_ptr() as isize)));
            }
        };
        unsafe {
            SendMessageW(list, WM_SETREDRAW, Some(WPARAM(0)), None);
            SendMessageW(list, LB_RESETCONTENT, None, None);
        }
        add(&format!("Automatic: the first device found (USB cable, else Wi-Fi){}", state(AUTO_KEY, picked.is_empty())));
        for d in &self.devices {
            let missing = if d.available { "" } else { "  (not found)" };
            add(&format!("{}{missing}{}", d.label, state(&d.to, picked.iter().any(|s| s.to == d.to))));
        }
        let want = keep.unwrap_or_else(|| picked.first().map(|s| s.to.clone()));
        let row = match want {
            None => 0,
            Some(to) => self.devices.iter().position(|d| d.to == to).map_or(0, |i| i + 1),
        };
        unsafe {
            SendMessageW(list, LB_SETCURSEL, Some(WPARAM(row)), None);
            SendMessageW(list, WM_SETREDRAW, Some(WPARAM(1)), None);
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(list), None, true);
        }
    }

    /// Work out the device rows from the last scan and the picked devices,
    /// and show them.
    fn rebuild_devices(&mut self) {
        // A device streaming over the cable is the same one as its Wi-Fi entry.
        let on_cable: Vec<String> = self
            .sessions
            .iter()
            .filter_map(|(_, s)| match s {
                TrayStatus::Status(Status::Streaming { usb: true, id: Some(id), .. }) => Some(id.clone()),
                _ => None,
            })
            .collect();
        let picked = |to: &str| self.settings.devices.iter().any(|s| s.to == to);
        let mut devices: Vec<DeviceEntry> = self
            .scanned
            .iter()
            .filter(|d| picked(&d.to) || !on_cable.iter().any(|id| id.eq_ignore_ascii_case(&d.to)))
            .cloned()
            .collect();
        // Keep picked devices listed while they are away.
        for s in &self.settings.devices {
            if !devices.iter().any(|d| d.to == s.to) {
                devices.push(DeviceEntry { to: s.to.clone(), label: s.label.clone(), address: None, available: false });
            }
        }
        let keep = self.selected().map(|row| row.map(|d| d.to));
        self.devices = devices;
        self.fill_list(keep);
    }

    /// A scan finished: show what it found.
    fn on_devices(&mut self) {
        let Some(result) = SCAN_RESULT.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        if result.devices == self.scanned && result.usb_error == self.usb_error {
            return;
        }
        self.scanned = result.devices;
        self.usb_error = result.usb_error;
        self.rebuild_devices();
        self.refresh_window();
    }

    /// Place the controls and size the window for `dpi`.
    fn layout(&mut self, dpi: u32, resize: bool) {
        let w = self.window;
        if w.hwnd.is_invalid() {
            return;
        }
        let s = |v: i32| v * dpi as i32 / 96;
        unsafe {
            let mut ncm = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
            if SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, ncm.cbSize, Some(&mut ncm as *mut _ as _), 0, dpi).is_ok() {
                let font = CreateFontIndirectW(&ncm.lfMessageFont);
                if !font.is_invalid() {
                    for c in [w.status, w.list_title, w.list, w.hint, w.refresh, w.connect, w.disconnect, w.connect_all, w.close] {
                        SendMessageW(c, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
                    }
                    if !self.font.is_invalid() {
                        let _ = DeleteObject(self.font.into());
                    }
                    self.font = font;
                }
            }
            const WIDTH: i32 = 580;
            const HEIGHT: i32 = 348;
            let place = |c: HWND, x: i32, y: i32, cx: i32, cy: i32| {
                let _ = MoveWindow(c, s(x), s(y), s(cx), s(cy), true);
            };
            place(w.status, 14, 12, WIDTH - 28, 36);
            place(w.list_title, 14, 56, WIDTH - 28, 18);
            place(w.list, 14, 76, WIDTH - 28, 168);
            place(w.hint, 14, 250, WIDTH - 28, 36);
            // Refresh on the left; the others right-aligned, 8 apart.
            const BUTTON: i32 = 100;
            let right = |n: i32| WIDTH - 14 - n * BUTTON - (n - 1) * 8;
            place(w.refresh, 14, 304, BUTTON, 30);
            place(w.connect, right(4), 304, BUTTON, 30);
            place(w.disconnect, right(3), 304, BUTTON, 30);
            place(w.connect_all, right(2), 304, BUTTON, 30);
            place(w.close, right(1), 304, BUTTON, 30);
            if resize {
                let mut r = RECT { left: 0, top: 0, right: s(WIDTH), bottom: s(HEIGHT) };
                let _ = AdjustWindowRectExForDpi(&mut r, WINDOW_STYLE_MAIN, false, WINDOW_EX_STYLE_MAIN, dpi);
                let _ = SetWindowPos(w.hwnd, None, 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }

    /// The tray menu for the current state; the caller tracks and destroys it.
    fn build_menu(&self) -> Option<HMENU> {
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
            let add = |m: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str| {
                let t = wide(text);
                let _ = AppendMenuW(m, flags, id, PCWSTR(t.as_ptr()));
            };
            add(menu, MF_STRING | MF_GRAYED, ID_STATUS, &self.status_text().0);
            add(menu, MF_SEPARATOR, 0, "");
            if !self.window.hwnd.is_invalid() {
                add(menu, MF_STRING, ID_OPEN, "&Devices...");
                let _ = SetMenuDefaultItem(menu, ID_OPEN as u32, 0);
            }
            add(menu, MF_STRING, ID_TOGGLE, if self.paused { "Co&nnect" } else { "Disc&onnect" });
            add(menu, MF_SEPARATOR, 0, "");

            add(menu, MF_STRING | check(self.settings.display == DisplayMode::Extend), ID_EXTEND, "&Extend: use as a second screen");
            if let Ok(mirror) = CreatePopupMenu() {
                let mirroring = self.settings.display == DisplayMode::Mirror;
                let chosen = self.settings.mirror_screen.as_deref();
                add(mirror, MF_STRING | check(mirroring && chosen.is_none()), ID_MIRROR, "&Main screen");
                let screens = mirror_screens();
                for (i, (path, label)) in screens.iter().enumerate() {
                    let on = mirroring && chosen.is_some_and(|c| c.eq_ignore_ascii_case(path));
                    add(mirror, MF_STRING | check(on), ID_MIRROR_SCREEN + i, &format!("{label}"));
                }
                *MIRROR_CHOICES.lock().unwrap_or_else(|e| e.into_inner()) = screens;
                let label = if mirroring { "&Mirror a screen (active)" } else { "&Mirror a screen" };
                let t = wide(label);
                let _ = AppendMenuW(menu, MF_POPUP, mirror.0 as usize, PCWSTR(t.as_ptr()));
            }
            add(menu, MF_SEPARATOR, 0, "");

            if let Ok(conn) = CreatePopupMenu() {
                let c = self.settings.connection;
                add(conn, MF_STRING | check(c == Connection::Auto), ID_CONN_AUTO, "&Automatic (USB, else Wi-Fi)");
                add(conn, MF_STRING | check(c == Connection::Usb), ID_CONN_USB, "&USB cable only");
                add(conn, MF_STRING | check(c == Connection::Wifi), ID_CONN_WIFI, "&Wi-Fi only");
                let t = wide("&Connection");
                let _ = AppendMenuW(menu, MF_POPUP, conn.0 as usize, PCWSTR(t.as_ptr()));
            }
            if let Ok(saver) = CreatePopupMenu() {
                let b = self.settings.battery_saver;
                add(saver, MF_STRING | check(b == BatterySaver::Off), ID_SAVER_OFF, "O&ff: smoothest (up to 60 fps)");
                add(saver, MF_STRING | check(b == BatterySaver::On), ID_SAVER_ON, "&On: 30 fps, less GPU and battery use");
                add(saver, MF_STRING | check(b == BatterySaver::Auto), ID_SAVER_AUTO, "&Automatic: on when running on battery");
                let label = if self.settings.saver_active() { "&Battery saver (active)" } else { "&Battery saver" };
                let t = wide(label);
                let _ = AppendMenuW(menu, MF_POPUP, saver.0 as usize, PCWSTR(t.as_ptr()));
            }
            add(menu, MF_STRING | check(autostart_enabled()), ID_AUTOSTART, "&Start with Windows");
            add(menu, MF_STRING | check(self.settings.log_file), ID_LOG, "Write &log file");
            if log_path().exists() {
                add(menu, MF_STRING, ID_OPEN_LOG, "O&pen log file");
            }
            if !driver::installed() {
                add(menu, MF_SEPARATOR, 0, "");
                add(menu, MF_STRING, ID_INSTALL_DRIVER, "&Install virtual display driver...");
            }
            add(menu, MF_SEPARATOR, 0, "");
            add(menu, MF_STRING, ID_QUIT, "&Quit OpenDisplay");

            Some(menu)
        }
    }

    fn command(&mut self, id: usize) -> Action {
        match id {
            ID_OPEN => return Action::OpenWindow,
            ID_TOGGLE => {
                self.paused = !self.paused;
                self.apply();
                self.rebuild_devices();
                return Action::None;
            }
            _ => {}
        }
        let s = &mut self.settings;
        match id {
            ID_EXTEND if s.display != DisplayMode::Extend => {
                s.display = DisplayMode::Extend;
                self.apply();
            }
            ID_MIRROR if s.display != DisplayMode::Mirror || s.mirror_screen.is_some() => {
                s.display = DisplayMode::Mirror;
                s.mirror_screen = None;
                s.mirror_label.clear();
                self.apply();
            }
            id if id >= ID_MIRROR_SCREEN && id < ID_MIRROR_SCREEN + 64 => {
                let choice = MIRROR_CHOICES
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(id - ID_MIRROR_SCREEN)
                    .cloned();
                if let Some((path, label)) = choice {
                    if s.display != DisplayMode::Mirror || s.mirror_screen.as_deref() != Some(path.as_str()) {
                        s.display = DisplayMode::Mirror;
                        s.mirror_screen = Some(path);
                        s.mirror_label = label;
                        self.apply();
                    }
                }
            }
            ID_CONN_AUTO | ID_CONN_USB | ID_CONN_WIFI => {
                let c = match id {
                    ID_CONN_USB => Connection::Usb,
                    ID_CONN_WIFI => Connection::Wifi,
                    _ => Connection::Auto,
                };
                if s.connection != c {
                    s.connection = c;
                    self.apply();
                }
            }
            ID_SAVER_OFF | ID_SAVER_ON | ID_SAVER_AUTO => {
                let b = match id {
                    ID_SAVER_ON => BatterySaver::On,
                    ID_SAVER_AUTO => BatterySaver::Auto,
                    _ => BatterySaver::Off,
                };
                if s.battery_saver != b {
                    s.battery_saver = b;
                    if self.settings.saver_active() != self.saver_applied {
                        self.apply();
                    } else {
                        self.settings.save();
                    }
                }
            }
            ID_AUTOSTART => set_autostart(!autostart_enabled()),
            ID_LOG => {
                s.log_file = !s.log_file;
                s.save();
                LOG_ON.store(s.log_file, Ordering::Relaxed);
                if !s.log_file {
                    *LOG_FILE.lock().unwrap_or_else(|e| e.into_inner()) = None;
                }
            }
            ID_OPEN_LOG => open_path(&log_path()),
            ID_INSTALL_DRIVER => {
                run_cli("install-driver".into());
            }
            ID_QUIT => return Action::Quit,
            _ => {}
        }
        Action::None
    }
}

fn open_path(p: &std::path::Path) {
    let p = wide(&p.to_string_lossy());
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// A driver command is running (one administrator prompt at a time).
static CLI_BUSY: AtomicBool = AtomicBool::new(false);

/// Run a driver command of `opendisplay-win` (`install-driver`,
/// `set-monitors <n>`): it asks for admin rights itself and shows the
/// result. `WM_CLI_DONE` then restarts the sessions to pick the change up.
/// Returns false when it could not be started (one is running already).
fn run_cli(args: String) -> bool {
    let Some(cli) = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("opendisplay-win.exe"))) else {
        return false;
    };
    if !cli.exists() || CLI_BUSY.swap(true, Ordering::Relaxed) {
        return false;
    }
    std::thread::spawn(move || {
        let exe = wide(&cli.to_string_lossy());
        let args = wide(&args);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("open"),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe {
            if ShellExecuteExW(&mut info).is_ok() && !info.hProcess.is_invalid() {
                windows::Win32::System::Threading::WaitForSingleObject(info.hProcess, u32::MAX);
                let _ = windows::Win32::Foundation::CloseHandle(info.hProcess);
            }
        }
        CLI_BUSY.store(false, Ordering::Relaxed);
        let h = HWND_TRAY.load(Ordering::Relaxed);
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), WM_CLI_DONE, WPARAM(0), LPARAM(0));
        }
    });
    true
}

fn autostart_enabled() -> bool {
    unsafe {
        let mut len = 0u32;
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, RRF_RT_REG_SZ, None, None, Some(&mut len)).is_ok()
    }
}

fn set_autostart(on: bool) {
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let cmd = wide(&format!("\"{}\"", exe.display()));
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ.0,
                Some(cmd.as_ptr() as _),
                (cmd.len() * 2) as u32,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
        }
    }
}

/// Stop streaming (taking the virtual monitor down), remove the icon, exit.
fn quit() {
    let control = with_ui(|ui| {
        ui.paused = true;
        ui.notify(NIM_MODIFY, None);
        ui.control.clone()
    });
    if let Some(control) = control {
        let (ack, done) = mpsc::channel();
        if control.send(Control::Quit(ack)).is_ok() {
            let _ = done.recv_timeout(Duration::from_secs(8));
        }
    }
    with_ui(|ui| ui.notify(NIM_DELETE, None));
    unsafe { PostQuitMessage(0) };
}

/// Where the tray icon is on screen, if it is visible.
fn icon_anchor(hwnd: HWND) -> Option<POINT> {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    let r = unsafe { Shell_NotifyIconGetRect(&id).ok()? };
    Some(POINT { x: (r.left + r.right) / 2, y: r.top })
}

/// Show the tray menu (at the cursor, or above the icon) and run the chosen command.
fn show_menu(hwnd: HWND, at_icon: bool) {
    let Some(menu) = with_ui(|ui| ui.build_menu()).flatten() else { return };
    let cmd = unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        if at_icon {
            if let Some(p) = icon_anchor(hwnd) {
                pt = p;
            }
        }
        // Required so the menu closes when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        // Modal: pumps messages, so no UI borrow may be held here.
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, Some(0), hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        cmd.0 as usize
    };
    run_command(cmd);
}

fn run_command(id: usize) {
    if id == 0 {
        return;
    }
    match with_ui(|ui| ui.command(id)) {
        Some(Action::Quit) => quit(),
        Some(Action::OpenWindow) => open_window(),
        _ => {}
    }
}

// --- main window ----------------------------------------------------------------

const WINDOW_STYLE_MAIN: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);
const WINDOW_EX_STYLE_MAIN: WINDOW_EX_STYLE = WS_EX_CONTROLPARENT;

/// Create the (hidden) main window with its controls.
fn create_window(hinst: HINSTANCE) -> Window {
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_wndproc),
            hInstance: hinst,
            lpszClassName: WINDOW_CLASS,
            hIcon: LoadIconW(Some(hinst), PCWSTR(1 as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: GetSysColorBrush(COLOR_3DFACE),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE_MAIN,
            WINDOW_CLASS,
            w!("OpenDisplay"),
            WINDOW_STYLE_MAIN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            480,
            380,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            tracing::warn!("could not create the main window");
            return Window::default();
        };
        let child = |class: PCWSTR, text: PCWSTR, style: u32, id: usize| {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                text,
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | style),
                0,
                0,
                0,
                0,
                Some(hwnd),
                Some(HMENU(id as _)),
                Some(hinst),
                None,
            )
            .unwrap_or_default()
        };
        let tab = WS_TABSTOP.0;
        let list_style = tab | WS_VSCROLL.0 | WS_BORDER.0 | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32;
        Window {
            hwnd,
            status: child(w!("STATIC"), w!(""), 0, 0),
            list_title: child(w!("STATIC"), w!("Devices"), 0, 0),
            list: child(w!("LISTBOX"), w!(""), list_style, IDC_LIST),
            hint: child(w!("STATIC"), w!(""), 0, 0),
            refresh: child(w!("BUTTON"), w!("&Refresh"), tab, IDC_REFRESH),
            connect: child(w!("BUTTON"), w!("&Connect"), tab | BS_DEFPUSHBUTTON as u32, IDC_CONNECT),
            disconnect: child(w!("BUTTON"), w!("&Disconnect"), tab, IDC_DISCONNECT),
            connect_all: child(w!("BUTTON"), w!("Connect &all"), tab, IDC_CONNECT_ALL),
            close: child(w!("BUTTON"), w!("Close"), tab, IDC_CLOSE),
        }
    }
}

/// Show the main window and start looking for devices.
fn open_window() {
    let Some(window) = with_ui(|ui| {
        ui.refresh_window();
        ui.fill_list(None);
        ui.window
    }) else {
        return;
    };
    if window.hwnd.is_invalid() {
        return;
    }
    unsafe {
        // Shows, or restores a minimised window.
        let _ = ShowWindow(window.hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(window.hwnd);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(window.list));
        SetTimer(Some(window.hwnd), SCAN_TIMER, 5000, None);
    }
    start_scan(window.hwnd);
}

fn hide_window(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), SCAN_TIMER);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

fn window_handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_COMMAND => {
            let id = wparam.0 & 0xffff;
            let code = ((wparam.0 >> 16) & 0xffff) as u32;
            match id {
                IDC_REFRESH => start_scan(hwnd),
                IDC_CLOSE => hide_window(hwnd),
                IDC_DISCONNECT => {
                    with_ui(|ui| {
                        let row = ui.selected().unwrap_or(None);
                        ui.disconnect(row);
                    });
                }
                IDC_CONNECT_ALL => {
                    with_ui(|ui| ui.connect_all());
                }
                IDC_LIST if code != LBN_DBLCLK => {}
                IDC_CONNECT | IDC_LIST => {
                    with_ui(|ui| {
                        let row = ui.selected().unwrap_or(None);
                        ui.connect(row);
                    });
                }
                _ => {}
            }
            Some(LRESULT(0))
        }
        WM_DEVICES => {
            with_ui(|ui| ui.on_devices());
            Some(LRESULT(0))
        }
        WM_TIMER => {
            start_scan(hwnd);
            Some(LRESULT(0))
        }
        // The close button (and Alt+F4) keep the app running in the
        // notification area.
        WM_SYSCOMMAND if (wparam.0 & 0xfff0) == SC_CLOSE as usize => {
            hide_window(hwnd);
            Some(LRESULT(0))
        }
        // `taskkill` without /F, uninstallers: quit cleanly like the menu item.
        WM_CLOSE => {
            quit();
            Some(LRESULT(0))
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xffff) as u32;
            let suggested = lparam.0 as *const RECT;
            if !suggested.is_null() {
                let r = unsafe { *suggested };
                unsafe {
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
            with_ui(|ui| ui.layout(dpi, false));
            Some(LRESULT(0))
        }
        _ => None,
    }
}

unsafe extern "system" fn window_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match std::panic::catch_unwind(|| window_handle(hwnd, msg, wparam, lparam)) {
        Ok(Some(r)) => r,
        Ok(None) => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        Err(_) => {
            tracing::error!("internal error handling window message {msg:#x}");
            LRESULT(0)
        }
    }
}

fn handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_TRAY => {
            let event = lparam.0 as u32;
            if event == WM_LBUTTONUP {
                // Without a window (it could not be created) the menu is all there is.
                if with_ui(|ui| ui.window.hwnd.is_invalid()).unwrap_or(true) {
                    show_menu(hwnd, false);
                } else {
                    open_window();
                }
            } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                show_menu(hwnd, false);
            }
            Some(LRESULT(0))
        }
        WM_OPEN_WINDOW => {
            open_window();
            Some(LRESULT(0))
        }
        // The driver was installed or got more screens: start over on it.
        WM_CLI_DONE => {
            with_ui(|ui| {
                let _ = ui.control.send(Control::Set { sessions: ui.specs(), restart: true });
            });
            Some(LRESULT(0))
        }
        WM_MENU_AT_ICON => {
            show_menu(hwnd, true);
            Some(LRESULT(0))
        }
        // Menu commands also arrive this way (e.g. posted by tests or scripts).
        WM_COMMAND => {
            run_command(wparam.0 & 0xffff);
            Some(LRESULT(0))
        }
        WM_STATUS => {
            with_ui(|ui| ui.on_status());
            Some(LRESULT(0))
        }
        // `taskkill` without /F, uninstallers: quit cleanly like the menu item.
        WM_CLOSE => {
            quit();
            Some(LRESULT(0))
        }
        // Charger plugged in/out or energy saver toggled: follow it in Automatic.
        WM_POWERBROADCAST => {
            if wparam.0 == PBT_APMPOWERSTATUSCHANGE as usize {
                with_ui(|ui| {
                    if ui.settings.battery_saver == BatterySaver::Auto && ui.settings.saver_active() != ui.saver_applied {
                        tracing::info!("power source changed; battery saver {}", if on_battery() { "on" } else { "off" });
                        ui.apply();
                    }
                });
            }
            Some(LRESULT(1))
        }
        WM_QUERYENDSESSION => Some(LRESULT(1)),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                quit();
            }
            Some(LRESULT(0))
        }
        // Explorer restarted: put the icon back.
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            with_ui(|ui| ui.notify(NIM_ADD, None));
            Some(LRESULT(0))
        }
        _ => None,
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // A panic must not unwind into Windows (that aborts the process).
    match std::panic::catch_unwind(|| handle(hwnd, msg, wparam, lparam)) {
        Ok(Some(r)) => r,
        Ok(None) => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        Err(_) => {
            tracing::error!("internal error handling window message {msg:#x}");
            LRESULT(0)
        }
    }
}

fn message_box(text: &str) {
    let t = wide(text);
    unsafe {
        MessageBoxW(None, PCWSTR(t.as_ptr()), w!("OpenDisplay"), MB_OK | MB_ICONINFORMATION);
    }
}

fn main() {
    app::set_dpi_awareness();
    let _instance = match SingleInstance::acquire() {
        Ok(i) => i,
        Err(e) => {
            // Started a second time: bring the running app's window up.
            match unsafe { FindWindowW(TRAY_CLASS, PCWSTR::null()) } {
                Ok(running) if !running.is_invalid() => unsafe {
                    let _ = PostMessageW(Some(running), WM_OPEN_WINDOW, WPARAM(0), LPARAM(0));
                },
                _ => message_box(&format!("{e:#}")),
            }
            return;
        }
    };
    init_logging();
    let settings = Settings::load();
    LOG_ON.store(settings.log_file, Ordering::Relaxed);
    tracing::info!("OpenDisplay {} starting", env!("CARGO_PKG_VERSION"));

    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class = TRAY_CLASS;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("OpenDisplay"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            message_box("Could not create the tray window.");
            return;
        };
        HWND_TRAY.store(hwnd.0 as isize, Ordering::Relaxed);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);

        let (tx, rx) = mpsc::channel();
        let ctl = std::thread::Builder::new()
            .name("controller".into())
            .spawn(move || controller(rx))
            .expect("controller thread");

        UI.with(|u| {
            *u.borrow_mut() = Some(Ui {
                hwnd,
                hinst,
                settings,
                control: tx,
                sessions: Vec::new(),
                saver_applied: false,
                paused: false,
                window: Window::default(),
                font: HFONT::default(),
                scanned: Vec::new(),
                devices: Vec::new(),
                usb_error: None,
            })
        });
        // Created after the UI state exists: its messages look the state up.
        let window = create_window(hinst);
        with_ui(|ui| {
            ui.window = window;
            let dpi = if window.hwnd.is_invalid() { GetDpiForSystem() } else { GetDpiForWindow(window.hwnd) };
            ui.layout(dpi, true);
            ui.notify(NIM_ADD, None);
            ui.saver_applied = ui.settings.saver_active();
            ui.send_sessions(false);
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // Tab, Enter and Esc in the main window.
            if !window.hwnd.is_invalid() && IsDialogMessageW(window.hwnd, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        UI.with(|u| *u.borrow_mut() = None);
        let _ = ctl.join();
    }
}
