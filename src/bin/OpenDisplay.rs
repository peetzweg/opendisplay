//! OpenDisplay tray app: runs the sender in the background with an icon in
//! the notification area (status, options, quit) instead of a console window.

#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use opendisplay_win::app::{self, RunConfig, SingleInstance};
use opendisplay_win::desktop::{DisplaySize, ScalePolicy};
use opendisplay_win::session::Status;
use opendisplay_win::{discover, display, driver, usbmux};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontIndirectW, CreateSolidBrush, DT_END_ELLIPSIS,
    DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect, GetMonitorInfoW,
    GetStockObject, HBRUSH, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, NULL_PEN,
    PAINTSTRUCT, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT, WHITE_BRUSH,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SystemParametersInfoForDpi};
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

// Main window buttons. 2 is IDCANCEL (Esc).
const IDC_CLOSE: usize = 2;
const IDC_CONNECT_ALL: usize = 201;
const IDC_DISCONNECT_ALL: usize = 202;
const IDC_EXTEND: usize = 203;
const IDC_MIRROR: usize = 204;
const IDC_ARRANGE: usize = 205;
const IDC_LOGS: usize = 206;
const IDC_QUIT: usize = 207;
/// Connect / Disconnect of device row n: IDC_ROW + n.
const IDC_ROW: usize = 300;
/// Display size of device row n: IDC_SIZE + n.
const IDC_SIZE: usize = 400;
/// Rescans for devices.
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
const ID_REAL_SIZE: usize = 34;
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
    /// The receiver id each cabled device (by serial) announced: tells
    /// which Wi-Fi entry is the same device.
    install_ids: BTreeMap<String, String>,
    /// Which of the virtual display driver's monitors each device uses (by
    /// `SavedDevice::to` and the device's other names). Kept for good, so
    /// that a device keeps its place in Windows' display arrangement.
    screens: BTreeMap<String, usize>,
    /// The display size picked for a device (by the same names as `screens`),
    /// as in the Mac app. Without one: Default.
    sizes: BTreeMap<String, DisplaySize>,
    /// Run the devices' screens at all of their pixels: sharp, but Windows
    /// then lays them out far larger than they are. Off: at the size they
    /// look like (`ScalePolicy::Points`).
    full_resolution: bool,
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
    /// `target` says where to dial a picked device right now.
    fn sessions(&self, target: impl Fn(&str) -> String) -> Vec<SessionSpec> {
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
        let spec = |key: &str, to: Option<String>| {
            let screen = self.screens.get(key).copied();
            let size = self.sizes.get(key).copied().unwrap_or_default();
            let rule = if self.full_resolution { ScalePolicy::Mac } else { ScalePolicy::Points(DisplaySize::Default) };
            let mut desktop = base.desktop;
            desktop.scale = rule.with_size(size).unwrap_or(rule);
            SessionSpec {
                key: key.to_string(),
                signature: format!("{to:?} {} {} {screen:?} {:?}", base.display, base.battery_saver, desktop.scale),
                config: RunConfig { to, screen, desktop, ..base.clone() },
            }
        };
        if self.devices.is_empty() {
            let to = match self.connection {
                Connection::Auto => None,
                Connection::Usb => Some("usb".into()),
                Connection::Wifi => Some("wifi".into()),
            };
            return vec![spec(AUTO_KEY, to)];
        }
        self.devices.iter().map(|d| spec(&d.to, Some(target(&d.to)))).collect()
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

/// A device on the USB cable.
#[derive(Clone, PartialEq)]
struct UsbFound {
    serial: String,
    /// Its name ("Anna's iPad"), when the device told it.
    name: Option<String>,
    kind: &'static str,
}

/// A receiver advertised on the network.
#[derive(Clone, PartialEq)]
struct WifiFound {
    /// Its Bonjour id, or its name when it advertises none.
    to: String,
    name: String,
    /// `ip:port`.
    address: String,
}

#[derive(Clone, PartialEq, Default)]
struct ScanResult {
    usb: Vec<UsbFound>,
    wifi: Vec<WifiFound>,
    /// Why the cable cannot be used (Apple's USB service is missing).
    usb_error: Option<String>,
}

/// One physical device in the window. As in the Mac app, a cabled device
/// and its Wi-Fi entry are one row, and the cable is preferred.
#[derive(Clone, PartialEq)]
struct DeviceRow {
    /// `usb:<serial>` for a cabled device, else its Wi-Fi id/name.
    key: String,
    name: String,
    /// `usb:<serial>` while it is on the cable.
    usb: Option<String>,
    /// Its Wi-Fi entry while it is advertised.
    wifi: Option<WifiFound>,
}

/// The row a picked device (`SavedDevice::to`) belongs to. `ids` maps a
/// cabled device's serial to the receiver id it announced.
fn row_of(rows: &[DeviceRow], ids: &BTreeMap<String, String>, to: &str) -> Option<usize> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let id_of = |usb: &str| usb.strip_prefix("usb:").and_then(|serial| ids.get(serial));
    // Picked by its cable: also the row of its Wi-Fi entry (cable unplugged).
    let twin = id_of(to);
    rows.iter().position(|r| {
        same(&r.key, to)
            || r.usb.as_deref().is_some_and(|u| same(u, to) || id_of(u).is_some_and(|id| same(id, to)))
            || r.wifi.as_ref().is_some_and(|w| same(&w.to, to) || twin.is_some_and(|t| same(&w.to, t)))
    })
}

/// A finished scan, and the receiver ids it learned from cabled devices
/// (serial, id).
static SCAN_RESULT: Mutex<Option<(ScanResult, Vec<(String, String)>)>> = Mutex::new(None);
/// Cabled devices already asked for their id (by serial): once is enough.
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SCANNING: AtomicBool = AtomicBool::new(false);
/// Names of cabled devices by serial: asked once per device.
static NAMES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// "…" plus the last six characters: enough to tell two devices apart.
fn short_serial(serial: &str) -> String {
    let tail: String = serial.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
    format!("…{tail}")
}

fn usb_name(d: &usbmux::UsbDevice) -> Option<String> {
    let known = |names: &Vec<(String, String)>| names.iter().find(|(s, _)| *s == d.serial).map(|(_, n)| n.clone());
    if let Some(name) = known(&NAMES.lock().unwrap_or_else(|e| e.into_inner())) {
        return Some(name);
    }
    match usbmux::device_name(d.device_id) {
        Ok(name) => {
            NAMES.lock().unwrap_or_else(|e| e.into_inner()).push((d.serial.clone(), name.clone()));
            Some(name)
        }
        Err(e) => {
            tracing::debug!("name of USB device {}: {e:#}", d.serial);
            None
        }
    }
}

/// Ask a cabled device which receiver it is, so that its Wi-Fi entry can be
/// told apart from other devices'. Fails while the app is closed on it.
fn ask_id(d: &usbmux::UsbDevice) -> Option<String> {
    let stream = usbmux::connect(d.device_id, opendisplay_proto::DEFAULT_PORT).ok()?;
    // It answered: do not ask again, with or without an id.
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).push(d.serial.clone());
    match opendisplay_win::session::probe_id(stream, Duration::from_secs(2)) {
        Ok(id) => id,
        Err(e) => {
            tracing::debug!("id of USB device {}: {e:#}", d.serial);
            None
        }
    }
}

/// Look for devices. `ask`: serials of cabled devices to ask for their id.
fn scan(ask: &[String]) -> (ScanResult, Vec<(String, String)>) {
    let mut result = ScanResult::default();
    let mut learned = Vec::new();
    match usbmux::list_devices() {
        Ok(list) => {
            for d in &list {
                let asked = ASKED.lock().unwrap_or_else(|e| e.into_inner()).contains(&d.serial);
                if ask.contains(&d.serial) && !asked {
                    if let Some(id) = ask_id(d) {
                        learned.push((d.serial.clone(), id));
                    }
                }
                result.usb.push(UsbFound {
                    serial: d.serial.clone(),
                    name: usb_name(d),
                    // Apple's USB product ids for devices in normal mode.
                    kind: match d.product_id {
                        Some(0x12AB) => "iPad",
                        Some(0x12A8) => "iPhone",
                        _ => "iPhone / iPad",
                    },
                });
            }
        }
        Err(e) => result.usb_error = Some(format!("{e:#}")),
    }
    match discover::browse(Duration::from_secs(2)) {
        Ok(found) => {
            for r in found {
                result.wifi.push(WifiFound {
                    address: r.addr.to_string(),
                    to: r.id.clone().unwrap_or_else(|| r.name.clone()),
                    name: r.name,
                });
            }
        }
        Err(e) => tracing::warn!("device scan: {e:#}"),
    }
    (result, learned)
}

/// Scan in the background and tell `window` when the result is ready.
/// Call it outside `with_ui`.
fn start_scan(window: HWND) {
    if window.is_invalid() || SCANNING.swap(true, Ordering::Relaxed) {
        return;
    }
    let ask = with_ui(|ui| ui.unidentified()).unwrap_or_default();
    let target = window.0 as isize;
    std::thread::spawn(move || {
        let result = scan(&ask);
        *SCAN_RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        SCANNING.store(false, Ordering::Relaxed);
        unsafe {
            let _ = PostMessageW(Some(HWND(target as _)), WM_DEVICES, WPARAM(0), LPARAM(0));
        }
    });
}

// --- UI state (UI thread only) ------------------------------------------------

/// Device rows the window has room for.
const MAX_ROWS: usize = 6;

/// The main window and its buttons (everything else is painted). All null
/// when it could not be created.
#[derive(Clone, Copy, Default)]
struct Window {
    hwnd: HWND,
    disconnect_all: HWND,
    connect_all: HWND,
    /// Connect / Disconnect of each device row.
    row_buttons: [HWND; MAX_ROWS],
    /// Display size of each connected device.
    size_buttons: [HWND; MAX_ROWS],
    extend: HWND,
    mirror: HWND,
    arrange: HWND,
    logs: HWND,
    quit: HWND,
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
    dpi: u32,
    font: HFONT,
    font_title: HFONT,
    font_small: HFONT,
    icon_large: HICON,
    /// What the last scan found.
    scan: ScanResult,
    /// The device rows of the window.
    rows: Vec<DeviceRow>,
    /// The last known `ip:port` of Wi-Fi receivers, by `WifiFound::to`.
    addresses: Vec<(String, String)>,
    /// The screen count the driver was last asked to provide: a declined
    /// administrator prompt is not repeated on its own.
    screens_asked: u32,
    /// The resolutions the driver was last asked to add, likewise.
    modes_asked: Vec<(u32, u32)>,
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
        let old = std::mem::replace(&mut self.sessions, new.clone());
        let was_streaming =
            |key: &str| old.iter().any(|(k, s)| k == key && matches!(s, TrayStatus::Status(Status::Streaming { .. })));
        let mut balloon = None;
        let mut learned = false;
        for (key, status) in &new {
            let TrayStatus::Status(Status::Streaming { device, id, usb, .. }) = status else { continue };
            if !was_streaming(key) {
                balloon = Some((format!("Connected to {device}"), self.session_text(key, status).0));
            }
            // Remember which receiver is on which cable: from then on its
            // Wi-Fi entry folds into the cabled device's row.
            if let (true, Some(id)) = (*usb, id) {
                let target = self.target_for(key);
                if let Some(serial) = target.strip_prefix("usb:") {
                    if self.settings.install_ids.get(serial) != Some(id) {
                        self.settings.install_ids.insert(serial.to_string(), id.clone());
                        learned = true;
                    }
                }
            }
        }
        if learned {
            self.settings.save();
        }
        self.add_missing_modes();
        self.notify(NIM_MODIFY, balloon.as_ref().map(|(t, b)| (t.as_str(), b.as_str())));
        self.rebuild();
    }

    /// A device's screen runs at a size the driver's monitors do not offer
    /// (it then gets the nearest one): add it to the driver, in both
    /// orientations. An administrator prompt; `WM_CLI_DONE` restarts the
    /// sessions on the new resolutions.
    fn add_missing_modes(&mut self) {
        let mut modes = display::missing_modes();
        for (w, h) in modes.clone() {
            if !modes.contains(&(h, w)) {
                modes.push((h, w));
            }
        }
        if modes.is_empty() || modes == self.modes_asked || !driver::installed() || driver::has_modes(&modes) {
            return;
        }
        let list: Vec<String> = modes.iter().map(|(w, h)| format!("{w}x{h}")).collect();
        if run_cli(format!("configure-driver --modes {}", list.join(","))) {
            self.modes_asked = modes;
        }
    }

    /// The picked device shown in row `i`, if any.
    fn picked(&self, i: usize) -> Option<&SavedDevice> {
        self.settings.devices.iter().find(|s| row_of(&self.rows, &self.settings.install_ids, &s.to) == Some(i))
    }

    /// Where to dial a picked device: its cable while it is plugged in,
    /// else its Wi-Fi address (the tray menu's Connection choice permitting).
    fn target_for(&self, to: &str) -> String {
        let connection = self.settings.connection;
        let ids = &self.settings.install_ids;
        let row = row_of(&self.rows, ids, to).map(|i| &self.rows[i]);
        let usb = row.and_then(|r| r.usb.clone()).filter(|_| connection != Connection::Wifi);
        let wifi = || {
            if connection == Connection::Usb {
                return None;
            }
            if let Some(w) = row.and_then(|r| r.wifi.as_ref()) {
                return Some(w.address.clone());
            }
            // Not advertised right now: by its last known address.
            let twin = to.strip_prefix("usb:").and_then(|serial| ids.get(serial));
            self.addresses
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(to) || twin.is_some_and(|t| k.eq_ignore_ascii_case(t)))
                .map(|(_, address)| address.clone())
        };
        usb.or_else(wifi).unwrap_or_else(|| to.to_string())
    }

    /// The sessions that should be running now.
    fn specs(&self) -> Vec<SessionSpec> {
        if self.paused {
            return Vec::new();
        }
        self.settings.sessions(|to| self.target_for(to))
    }

    /// Tell the controller which sessions to run. When more devices extend
    /// the desktop than the driver has screens, add screens first (an
    /// administrator prompt); `WM_CLI_DONE` then starts the sessions.
    fn send_sessions(&mut self, restart: bool) {
        if CLI_BUSY.load(Ordering::Relaxed) {
            return;
        }
        let needed = if self.paused { 0 } else { self.settings.screens_needed().min(driver::MAX_MONITORS) };
        if needed > 1 && needed > self.screens_asked && driver::installed() && needed > driver::monitor_count() {
            self.screens_asked = needed;
            if run_cli(format!("set-monitors {needed}")) {
                return;
            }
        }
        let _ = self.control.send(Control::Set { sessions: self.specs(), restart });
    }

    /// Save the settings and bring everything in line with them.
    fn apply(&mut self) {
        self.settings.save();
        self.saver_applied = self.settings.saver_active();
        LOG_ON.store(self.settings.log_file, Ordering::Relaxed);
        self.rebuild();
    }

    /// One row per physical device, cabled ones first.
    fn build_rows(&self) -> Vec<DeviceRow> {
        let ids = &self.settings.install_ids;
        let scan = &self.scan;
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let twin_of = |u: &UsbFound| -> Option<&WifiFound> {
            // Strong match: the id this device announced over the cable.
            if let Some(id) = ids.get(&u.serial) {
                return scan.wifi.iter().find(|w| same(&w.to, id));
            }
            // Never streamed over this cable: by name, when exactly one
            // cabled device and one Wi-Fi entry carry it.
            let name = u.name.as_deref()?;
            if scan.usb.iter().filter(|o| o.name.as_deref() == Some(name)).count() != 1 {
                return None;
            }
            let mut named = scan.wifi.iter().filter(|w| w.name == name && !ids.values().any(|id| same(id, &w.to)));
            let first = named.next()?;
            named.next().is_none().then_some(first)
        };
        let mut rows: Vec<DeviceRow> = Vec::new();
        let mut merged: Vec<&str> = Vec::new();
        for u in &scan.usb {
            let twin = twin_of(u);
            if let Some(w) = twin {
                merged.push(&w.to);
            }
            let usb = format!("usb:{}", u.serial);
            rows.push(DeviceRow {
                name: u.name.clone().or_else(|| twin.map(|w| w.name.clone())).unwrap_or_else(|| u.kind.to_string()),
                key: usb.clone(),
                usb: Some(usb),
                wifi: twin.cloned(),
            });
        }
        for w in &scan.wifi {
            if !merged.iter().any(|m| same(m, &w.to)) {
                rows.push(DeviceRow { key: w.to.clone(), name: w.name.clone(), usb: None, wifi: Some(w.clone()) });
            }
        }
        // Picked devices stay listed while they are away.
        for s in &self.settings.devices {
            if row_of(&rows, ids, &s.to).is_none() {
                rows.push(DeviceRow { key: s.to.clone(), name: s.label.clone(), usb: None, wifi: None });
            }
        }
        // Tell devices with the same name apart.
        let names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
        for r in &mut rows {
            if names.iter().filter(|n| **n == r.name).count() < 2 {
                continue;
            }
            let tail = match (&r.usb, &r.wifi) {
                (Some(u), _) => short_serial(u),
                (None, Some(w)) => w.address.rsplit_once(':').map_or(w.address.clone(), |(ip, _)| ip.to_string()),
                (None, None) => continue,
            };
            r.name = format!("{} ({tail})", r.name);
        }
        rows
    }

    /// Bring the rows, the picked devices, the sessions and the window in
    /// line with the settings, the last scan and the sessions' states.
    fn rebuild(&mut self) {
        self.rows = self.build_rows();
        // One session per physical device: a device picked twice (by its
        // cable and by its Wi-Fi name) keeps the first pick.
        let before = self.settings.devices.clone();
        let (rows, ids) = (&self.rows, &self.settings.install_ids);
        let mut seen: Vec<usize> = Vec::new();
        self.settings.devices.retain(|s| match row_of(rows, ids, &s.to) {
            Some(i) if seen.contains(&i) => false,
            Some(i) => {
                seen.push(i);
                true
            }
            None => true,
        });
        // Picked devices go by the name they have now.
        for s in &mut self.settings.devices {
            if let Some(r) = row_of(rows, ids, &s.to).map(|i| &rows[i]).filter(|r| r.usb.is_some() || r.wifi.is_some()) {
                if s.label != r.name {
                    s.label = r.name.clone();
                }
            }
        }
        // Nothing picked yet: take the first device found (cabled ones are
        // listed first).
        if !self.paused && self.settings.devices.is_empty() {
            if let Some(r) = self.rows.iter().find(|r| r.usb.is_some() || r.wifi.is_some()) {
                self.settings.devices.push(SavedDevice { to: r.key.clone(), label: r.name.clone() });
            }
        }
        if self.settings.devices != before {
            self.settings.save();
        }
        self.assign_screens();
        self.send_sessions(false);
        self.notify(NIM_MODIFY, None);
        self.update_window();
    }

    /// Give every picked device one of the driver's monitors for good.
    /// Otherwise each takes whichever is free, and two devices swap places
    /// on the desktop depending on which connects first.
    fn assign_screens(&mut self) {
        let mut changed = false;
        for s in self.settings.devices.clone() {
            if self.settings.screens.contains_key(&s.to) {
                continue;
            }
            // Known under another of its names (its cable, its Wi-Fi id)?
            let row = row_of(&self.rows, &self.settings.install_ids, &s.to).map(|i| self.rows[i].clone());
            let names: Vec<String> = row
                .iter()
                .flat_map(|r| [Some(r.key.clone()), r.usb.clone(), r.wifi.as_ref().map(|w| w.to.clone())])
                .flatten()
                .collect();
            let known = names.iter().find_map(|n| self.settings.screens.get(n).copied());
            let screen = known.unwrap_or_else(|| {
                // One no device has, else one no connected device has.
                let all: Vec<usize> = self.settings.screens.values().copied().collect();
                let connected: Vec<usize> =
                    self.settings.devices.iter().filter_map(|d| self.settings.screens.get(&d.to).copied()).collect();
                let max = driver::MAX_MONITORS as usize;
                (0..max).find(|n| !all.contains(n)).or_else(|| (0..max).find(|n| !connected.contains(n))).unwrap_or(0)
            });
            self.settings.screens.insert(s.to.clone(), screen);
            for n in names {
                self.settings.screens.entry(n).or_insert(screen);
            }
            changed = true;
        }
        if changed {
            self.settings.save();
        }
    }

    /// A scan finished: show what it found.
    fn on_devices(&mut self) {
        let Some((result, learned)) = SCAN_RESULT.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        let news = !learned.is_empty();
        for (serial, id) in learned {
            self.settings.install_ids.insert(serial, id);
        }
        if news {
            self.settings.save();
        }
        for w in &result.wifi {
            match self.addresses.iter_mut().find(|(k, _)| *k == w.to) {
                Some(known) => known.1 = w.address.clone(),
                None => self.addresses.push((w.to.clone(), w.address.clone())),
            }
        }
        if result == self.scan && !news {
            return;
        }
        self.scan = result;
        self.rebuild();
    }

    /// Cabled devices (serials) whose receiver id is not known and that no
    /// session of this app streams to: the next scan asks them (asking
    /// cuts off whoever is streaming to the device).
    fn unidentified(&self) -> Vec<String> {
        // The automatic session may be on any of them.
        if self.session(AUTO_KEY).is_some() {
            return Vec::new();
        }
        let ids = &self.settings.install_ids;
        self.scan
            .usb
            .iter()
            .filter(|u| !ids.contains_key(&u.serial))
            .filter(|u| {
                let row = row_of(&self.rows, ids, &format!("usb:{}", u.serial));
                self.paused || !row.is_some_and(|i| self.picked(i).is_some())
            })
            .map(|u| u.serial.clone())
            .collect()
    }

    /// Every name the device of a picked entry goes by: what it was picked
    /// as, its cable, its Wi-Fi id.
    fn names_of(&self, to: &str) -> Vec<String> {
        let mut names = vec![to.to_string()];
        if let Some(r) = row_of(&self.rows, &self.settings.install_ids, to).map(|i| &self.rows[i]) {
            for n in [Some(r.key.clone()), r.usb.clone(), r.wifi.as_ref().map(|w| w.to.clone())].into_iter().flatten() {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        names
    }

    /// The display size picked for the device in row `i`.
    fn display_size(&self, i: usize) -> DisplaySize {
        let Some(saved) = self.picked(i) else { return DisplaySize::Default };
        self.names_of(&saved.to).iter().find_map(|n| self.settings.sizes.get(n).copied()).unwrap_or_default()
    }

    fn set_size(&mut self, i: usize, size: DisplaySize) {
        let Some(to) = self.picked(i).map(|s| s.to.clone()) else { return };
        for n in self.names_of(&to) {
            if size == DisplaySize::Default {
                self.settings.sizes.remove(&n);
            } else {
                self.settings.sizes.insert(n, size);
            }
        }
        self.apply();
    }

    /// What a display size gives on the device in row `i` while it is
    /// streaming: (Windows scaling in percent, desktop it looks like).
    fn size_outcome(&self, i: usize, size: DisplaySize) -> Option<(u32, (u32, u32))> {
        let saved = self.picked(i)?;
        let Some(TrayStatus::Status(Status::Streaming { extended: true, sizes, .. })) = self.session(&saved.to) else {
            return None;
        };
        let (_, percent, (width, height)) = sizes.iter().find(|(s, ..)| *s == size)?;
        let percent = display::scaling_step(*percent);
        Some((percent, (width * 100 / percent, height * 100 / percent)))
    }

    /// The button of row `i`: disconnect a connected device, else connect it.
    fn toggle_row(&mut self, i: usize) {
        let Some(row) = self.rows.get(i).cloned() else { return };
        if !self.paused && self.picked(i).is_some() {
            let (rows, ids) = (&self.rows, &self.settings.install_ids);
            self.settings.devices.retain(|s| row_of(rows, ids, &s.to) != Some(i));
            // With nothing picked the first device found would be taken again.
            self.paused = self.settings.devices.is_empty();
        } else {
            if self.paused {
                self.settings.devices.clear();
                self.paused = false;
            }
            self.settings.devices.push(SavedDevice { to: row.key, label: row.name });
            self.screens_asked = 0;
        }
        self.apply();
    }

    /// Connect to every device found, each as its own screen.
    fn connect_all(&mut self) {
        self.settings.devices = self
            .rows
            .iter()
            .filter(|r| r.usb.is_some() || r.wifi.is_some())
            .map(|r| SavedDevice { to: r.key.clone(), label: r.name.clone() })
            .collect();
        self.paused = false;
        self.screens_asked = 0;
        self.apply();
    }

    fn disconnect_all(&mut self) {
        self.settings.devices.clear();
        self.paused = true;
        self.apply();
    }

    fn set_mode(&mut self, mode: DisplayMode) {
        if self.settings.display != mode {
            self.settings.display = mode;
            self.apply();
        } else {
            self.update_window();
        }
    }

    // --- main window ---

    fn scaled(&self, v: i32) -> i32 {
        v * self.dpi as i32 / 96
    }

    /// Rows shown (the window has room for `MAX_ROWS`).
    fn shown_rows(&self) -> usize {
        self.rows.len().min(MAX_ROWS)
    }

    /// Where the part below the device rows starts, in 96-dpi units.
    fn body_top(&self) -> i32 {
        let note = if self.scan.usb_error.is_some() { USB_NOTE_H } else { 0 };
        ROWS_TOP + self.shown_rows().max(1) as i32 * ROW_H + note + 6
    }

    /// Status dot colour, caption and button text of row `i`.
    fn row_view(&self, i: usize) -> (COLORREF, String, &'static str) {
        let row = &self.rows[i];
        let transport = match (row.usb.is_some(), row.wifi.is_some()) {
            (true, true) => "USB · Wi-Fi",
            (true, false) => "USB",
            (false, true) => "Wi-Fi",
            (false, false) => "Not found",
        };
        let Some(saved) = self.picked(i).filter(|_| !self.paused) else {
            return (DOT_IDLE, transport.to_string(), "Connect");
        };
        let (dot, caption) = match self.session(&saved.to) {
            Some(TrayStatus::Status(Status::Streaming { usb, extended, width, height, .. })) => {
                let link = if *usb { "USB" } else { "Wi-Fi" };
                if *extended {
                    (DOT_ON, format!("{link} · Extending, {width}x{height}"))
                } else if self.settings.display == DisplayMode::Mirror {
                    (DOT_ON, format!("{link} · Mirroring"))
                } else {
                    (DOT_WAIT, format!("{link} · Mirroring: no free virtual screen"))
                }
            }
            Some(TrayStatus::Status(Status::DeviceAsleep)) => (DOT_WAIT, format!("{transport} · Device locked")),
            Some(TrayStatus::Status(Status::AppClosed)) => (DOT_WAIT, format!("{transport} · OpenDisplay is closed on it")),
            Some(TrayStatus::Error(e)) => (DOT_FAILED, format!("{transport} · Failed: {e}")),
            _ => (DOT_WAIT, format!("{transport} · Waiting: open OpenDisplay on it")),
        };
        (dot, caption, "Disconnect")
    }

    /// The footer: (dot colour, text).
    fn footer(&self) -> (COLORREF, String) {
        match self.streaming() {
            0 if self.paused => (DOT_IDLE, "Idle".to_string()),
            0 => (DOT_WAIT, self.status_text().0),
            1 => (DOT_ON, "1 device connected".to_string()),
            n => (DOT_ON, format!("{n} devices connected")),
        }
    }

    /// Place and label the buttons for the current rows, size the window to
    /// them and repaint it.
    fn update_window(&mut self) {
        let w = self.window;
        if w.hwnd.is_invalid() {
            return;
        }
        let s = |v: i32| self.scaled(v);
        let place = |c: HWND, x: i32, y: i32, cx: i32, cy: i32| unsafe {
            let _ = SetWindowPos(c, None, s(x), s(y), s(cx), s(cy), SWP_NOZORDER | SWP_NOACTIVATE);
        };
        let show = |c: HWND, on: bool| unsafe {
            let _ = ShowWindow(c, if on { SW_SHOWNA } else { SW_HIDE });
        };
        let right = WIN_W - PAD;
        for (i, &button) in w.row_buttons.iter().enumerate() {
            if i < self.shown_rows() {
                let t = wide(self.row_view(i).2);
                unsafe {
                    let _ = SetWindowTextW(button, PCWSTR(t.as_ptr()));
                }
                place(button, right - BUTTON_W, ROWS_TOP + i as i32 * ROW_H + 10, BUTTON_W, 28);
                place(w.size_buttons[i], right - BUTTON_W - 8 - SIZE_W, ROWS_TOP + i as i32 * ROW_H + 10, SIZE_W, 28);
            }
            show(button, i < self.shown_rows());
            // The size is a connected device's.
            show(w.size_buttons[i], i < self.shown_rows() && !self.paused && self.picked(i).is_some());
        }
        let running = !self.paused && (!self.settings.devices.is_empty() || !self.sessions.is_empty());
        let unconnected = (0..self.rows.len()).any(|i| {
            let r = &self.rows[i];
            (r.usb.is_some() || r.wifi.is_some()) && (self.paused || self.picked(i).is_none())
        });
        place(w.disconnect_all, right - 116, 24, 116, 28);
        show(w.disconnect_all, running);
        place(w.connect_all, right - BUTTON_W, HEADER_H + 8, BUTTON_W, 24);
        show(w.connect_all, unconnected);

        let top = self.body_top();
        place(w.extend, right - 176, top + 11, 88, 28);
        place(w.mirror, right - 88, top + 11, 88, 28);
        place(w.arrange, right - 150, top + 49, 150, 28);
        place(w.logs, right - 64 - 8 - 64, top + BODY_H + 9, 64, 26);
        place(w.quit, right - 64, top + BODY_H + 9, 64, 26);
        let mirror = self.settings.display == DisplayMode::Mirror;
        unsafe {
            SendMessageW(w.extend, BM_SETCHECK, Some(WPARAM(!mirror as usize)), None);
            SendMessageW(w.mirror, BM_SETCHECK, Some(WPARAM(mirror as usize)), None);
            let mut r = RECT { left: 0, top: 0, right: s(WIN_W), bottom: s(top + BODY_H + FOOTER_H) };
            let _ = AdjustWindowRectExForDpi(&mut r, WINDOW_STYLE_MAIN, false, WINDOW_EX_STYLE_MAIN, self.dpi);
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            // It sits above the taskbar: grow and shrink upwards.
            let mut now = RECT::default();
            if GetWindowRect(w.hwnd, &mut now).is_ok() && now.bottom - now.top != height && IsWindowVisible(w.hwnd).as_bool() {
                let _ = SetWindowPos(w.hwnd, None, now.left, now.bottom - height, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
            } else {
                let _ = SetWindowPos(w.hwnd, None, 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let _ = InvalidateRect(Some(w.hwnd), None, false);
        }
    }

    /// Fonts and the header icon for `dpi`, then lay the window out.
    fn layout(&mut self, dpi: u32) {
        let w = self.window;
        if w.hwnd.is_invalid() {
            return;
        }
        self.dpi = dpi;
        unsafe {
            let mut ncm = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
            if SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, ncm.cbSize, Some(&mut ncm as *mut _ as _), 0, dpi).is_ok() {
                let base = ncm.lfMessageFont;
                let mut title = base;
                title.lfHeight = base.lfHeight * 3 / 2;
                title.lfWeight = 700;
                let mut small = base;
                small.lfHeight = base.lfHeight * 9 / 10;
                for (slot, lf) in [(&mut self.font, base), (&mut self.font_title, title), (&mut self.font_small, small)] {
                    let font = CreateFontIndirectW(&lf);
                    if !font.is_invalid() {
                        if !slot.is_invalid() {
                            let _ = DeleteObject((*slot).into());
                        }
                        *slot = font;
                    }
                }
            }
            let buttons = [w.disconnect_all, w.connect_all, w.extend, w.mirror, w.arrange, w.logs, w.quit];
            for c in buttons.iter().chain(w.row_buttons.iter()).chain(w.size_buttons.iter()) {
                SendMessageW(*c, WM_SETFONT, Some(WPARAM(self.font.0 as usize)), Some(LPARAM(1)));
            }
            let size = self.scaled(44);
            if let Ok(icon) = LoadImageW(Some(self.hinst), PCWSTR(1 as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR) {
                if !self.icon_large.is_invalid() {
                    let _ = DestroyIcon(self.icon_large);
                }
                self.icon_large = HICON(icon.0);
            }
        }
        self.update_window();
    }

    /// Draw everything that is not a button.
    fn paint(&self, hdc: HDC) {
        let s = |v: i32| self.scaled(v);
        let text = |font: HFONT, color: COLORREF, t: &str, l: i32, top: i32, r: i32, b: i32, wrap: bool| unsafe {
            let mut t: Vec<u16> = t.encode_utf16().collect();
            let mut rect = RECT { left: s(l), top: s(top), right: s(r), bottom: s(b) };
            SelectObject(hdc, font.into());
            SetTextColor(hdc, color);
            let format = if wrap { DT_WORDBREAK } else { DT_SINGLELINE | DT_END_ELLIPSIS };
            DrawTextW(hdc, &mut t, &mut rect, format | DT_NOPREFIX);
        };
        let line = |y: i32, from: i32| unsafe {
            let brush = CreateSolidBrush(DIVIDER);
            FillRect(hdc, &RECT { left: s(from), top: s(y), right: s(WIN_W), bottom: s(y) + 1 }, brush);
            let _ = DeleteObject(brush.into());
        };
        let dot = |color: COLORREF, x: i32, y: i32| unsafe {
            let brush = CreateSolidBrush(color);
            let old_brush = SelectObject(hdc, brush.into());
            let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
            let _ = Ellipse(hdc, s(x), s(y), s(x + 10) + 1, s(y + 10) + 1);
            SelectObject(hdc, old_pen);
            SelectObject(hdc, old_brush);
            let _ = DeleteObject(brush.into());
        };
        let right = WIN_W - PAD;
        unsafe {
            SetBkMode(hdc, TRANSPARENT);
            let _ = DrawIconEx(hdc, s(PAD), s(16), self.icon_large, s(44), s(44), 0, None, DI_NORMAL);
        }
        // Header.
        text(self.font_title, TEXT, "OpenDisplay", 72, 15, right - 124, 43, false);
        text(self.font_small, SECONDARY, "Your iPads and iPhones as extra displays", 72, 44, right - 124, 62, false);
        line(HEADER_H, 0);

        // Devices.
        text(self.font, SECONDARY, "Devices", PAD, HEADER_H + 11, 200, HEADER_H + 31, false);
        let text_right = right - BUTTON_W - 8 - SIZE_W - 10;
        for i in 0..self.shown_rows() {
            let y = ROWS_TOP + i as i32 * ROW_H;
            let (color, caption, _) = self.row_view(i);
            dot(color, PAD + 2, y + 9);
            text(self.font, TEXT, &self.rows[i].name, 38, y + 3, text_right, y + 24, false);
            text(self.font_small, SECONDARY, &caption, 38, y + 25, text_right, y + 44, false);
            if i + 1 < self.shown_rows() {
                line(y + ROW_H - 1, 38);
            }
        }
        if self.rows.is_empty() {
            let hint = "No devices found. Plug one in via USB, or open the OpenDisplay app on a device on this Wi-Fi network.";
            text(self.font_small, SECONDARY, hint, PAD, ROWS_TOP + 6, right, ROWS_TOP + ROW_H, true);
        }
        if self.scan.usb_error.is_some() {
            let y = ROWS_TOP + self.shown_rows().max(1) as i32 * ROW_H;
            let note = "USB needs the Apple Devices app from the Microsoft Store.";
            text(self.font_small, SECONDARY, note, PAD, y + 4, right, y + USB_NOTE_H, false);
        }

        // Mode, display layout.
        let top = self.body_top();
        line(top, 0);
        text(self.font, TEXT, "Mode", PAD, top + 15, 200, top + 37, false);
        text(self.font, TEXT, "Display layout", PAD, top + 53, 200, top + 75, false);
        line(top + BODY_H, 0);

        // Footer.
        let (color, status) = self.footer();
        dot(color, PAD + 2, top + BODY_H + 17);
        text(self.font, TEXT, &status, 38, top + BODY_H + 12, right - 64 - 8 - 64 - 10, top + BODY_H + 34, false);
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
            add(
                menu,
                MF_STRING | check(!self.settings.full_resolution),
                ID_REAL_SIZE,
                "Screens at their &real size (softer picture)",
            );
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
            ID_REAL_SIZE => {
                s.full_resolution = !s.full_resolution;
                self.apply();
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

const WINDOW_STYLE_MAIN: WINDOW_STYLE =
    WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0);
const WINDOW_EX_STYLE_MAIN: WINDOW_EX_STYLE = WS_EX_CONTROLPARENT;

// The layout follows the Mac app's window: a header, one row per device,
// the mode and display layout, a status footer. In 96-dpi units.
const WIN_W: i32 = 460;
const PAD: i32 = 16;
const HEADER_H: i32 = 76;
const ROWS_TOP: i32 = HEADER_H + 38;
const ROW_H: i32 = 50;
const USB_NOTE_H: i32 = 24;
/// Mode and display layout.
const BODY_H: i32 = 90;
const FOOTER_H: i32 = 44;
const BUTTON_W: i32 = 96;
const SIZE_W: i32 = 52;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}
const TEXT: COLORREF = rgb(28, 28, 30);
const SECONDARY: COLORREF = rgb(110, 110, 115);
const DIVIDER: COLORREF = rgb(229, 229, 234);
const DOT_ON: COLORREF = rgb(52, 199, 89);
const DOT_WAIT: COLORREF = rgb(255, 159, 10);
const DOT_FAILED: COLORREF = rgb(255, 69, 58);
const DOT_IDLE: COLORREF = rgb(190, 190, 195);

fn white_brush() -> HBRUSH {
    HBRUSH(unsafe { GetStockObject(WHITE_BRUSH) }.0)
}

/// Create the (hidden) main window with its buttons.
fn create_window(hinst: HINSTANCE) -> Window {
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_wndproc),
            hInstance: hinst,
            lpszClassName: WINDOW_CLASS,
            hIcon: LoadIconW(Some(hinst), PCWSTR(1 as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: white_brush(),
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
            400,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            tracing::warn!("could not create the main window");
            return Window::default();
        };
        let button = |text: PCWSTR, style: u32, id: usize| {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("BUTTON"),
                text,
                WINDOW_STYLE(WS_CHILD.0 | WS_TABSTOP.0 | style),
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
        let visible = WS_VISIBLE.0;
        // A segmented control: two push-like radio buttons.
        let segment = visible | (BS_AUTORADIOBUTTON | BS_PUSHLIKE) as u32;
        let disconnect_all = button(w!("Disconnect All"), 0, IDC_DISCONNECT_ALL);
        let connect_all = button(w!("Connect All"), 0, IDC_CONNECT_ALL);
        let mut row_buttons = [HWND::default(); MAX_ROWS];
        let mut size_buttons = [HWND::default(); MAX_ROWS];
        for i in 0..MAX_ROWS {
            size_buttons[i] = button(w!("Size"), 0, IDC_SIZE + i);
            row_buttons[i] = button(w!("Connect"), 0, IDC_ROW + i);
        }
        Window {
            hwnd,
            disconnect_all,
            connect_all,
            row_buttons,
            size_buttons,
            extend: button(w!("Extend"), segment | WS_GROUP.0, IDC_EXTEND),
            mirror: button(w!("Mirror"), segment, IDC_MIRROR),
            arrange: button(w!("Arrange Displays..."), visible | WS_GROUP.0, IDC_ARRANGE),
            logs: button(w!("Logs"), visible, IDC_LOGS),
            quit: button(w!("Quit"), visible, IDC_QUIT),
        }
    }
}

/// Put the window next to the notification area, like a flyout: above the
/// tray icon when Windows tells where it is (not while it sits in the
/// overflow), else in the corner of the main screen next to the taskbar.
fn place_near_tray(window: HWND) {
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(window, &mut rect).is_err() {
            return;
        }
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let icon = icon_anchor(HWND(HWND_TRAY.load(Ordering::Relaxed) as _));
        let monitor = MonitorFromPoint(icon.unwrap_or_default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        // The work area leaves the taskbar out, wherever it is docked.
        let work = info.rcWork;
        let at = icon.unwrap_or(POINT { x: work.right, y: work.bottom });
        let margin = 12 * GetDpiForWindow(window) as i32 / 96;
        let x = (at.x - w / 2).min(work.right - w - margin).max(work.left + margin);
        let y = (at.y - h - margin).min(work.bottom - h - margin).max(work.top + margin);
        let _ = SetWindowPos(window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Show the main window and look for devices.
fn open_window() {
    let Some(window) = with_ui(|ui| {
        ui.update_window();
        ui.window
    }) else {
        return;
    };
    if window.hwnd.is_invalid() {
        return;
    }
    unsafe {
        if !IsWindowVisible(window.hwnd).as_bool() {
            place_near_tray(window.hwnd);
        }
        // Shows, or restores a minimised window.
        let _ = ShowWindow(window.hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(window.hwnd);
    }
    start_scan(window.hwnd);
}

fn hide_window(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Paint into a memory bitmap first, so updates do not flicker.
fn paint_window(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let mem = CreateCompatibleDC(Some(hdc));
        let bitmap = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
        let old = SelectObject(mem, bitmap.into());
        FillRect(mem, &rc, white_brush());
        with_ui(|ui| ui.paint(mem));
        let _ = BitBlt(hdc, 0, 0, rc.right, rc.bottom, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(mem);
        let _ = EndPaint(hwnd, &ps);
    }
}

/// The "Size" button of row `i`: the Mac app's display size choices for
/// that device, each with the desktop it gives.
fn choose_size(window: HWND, i: usize) {
    let Some((current, button, outcomes)) = with_ui(|ui| {
        let outcomes: Vec<_> = DisplaySize::ALL.iter().map(|&s| ui.size_outcome(i, s)).collect();
        (ui.display_size(i), ui.window.size_buttons[i], outcomes)
    }) else {
        return;
    };
    let default = outcomes[DisplaySize::ALL.iter().position(|&s| s == DisplaySize::Default).unwrap_or(0)];
    let choice = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (n, (&size, outcome)) in DisplaySize::ALL.iter().zip(&outcomes).enumerate() {
            // As macOS labels its display sizes; the tab puts it in a second column.
            let caption = match outcome {
                Some((percent, (w, h))) => {
                    let same = size != DisplaySize::Default && default == Some((*percent, (*w, *h)));
                    format!("\tLooks like {w} × {h}{}", if same { " (same as Default)" } else { "" })
                }
                None => String::new(),
            };
            let t = wide(&format!("{}{caption}", size.title()));
            let checked = if size == current { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(menu, MF_STRING | checked, 1 + n, PCWSTR(t.as_ptr()));
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(button, &mut r);
        let _ = SetForegroundWindow(window);
        // Modal: pumps messages, so no UI borrow may be held here.
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, r.left, r.bottom, Some(0), window, None);
        let _ = DestroyMenu(menu);
        cmd.0 as usize
    };
    if let Some(&size) = choice.checked_sub(1).and_then(|n| DisplaySize::ALL.get(n)) {
        with_ui(|ui| ui.set_size(i, size));
    }
}

/// Scans since the app started (they are less frequent while the window is hidden).
static SCAN_TICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn window_handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_COMMAND => {
            let id = wparam.0 & 0xffff;
            let code = ((wparam.0 >> 16) & 0xffff) as u32;
            if code != BN_CLICKED {
                return Some(LRESULT(0));
            }
            match id {
                IDC_CLOSE => hide_window(hwnd),
                IDC_CONNECT_ALL => {
                    with_ui(|ui| ui.connect_all());
                }
                IDC_DISCONNECT_ALL => {
                    with_ui(|ui| ui.disconnect_all());
                }
                IDC_EXTEND => {
                    with_ui(|ui| ui.set_mode(DisplayMode::Extend));
                }
                IDC_MIRROR => {
                    with_ui(|ui| ui.set_mode(DisplayMode::Mirror));
                }
                IDC_ARRANGE => unsafe {
                    ShellExecuteW(None, w!("open"), w!("ms-settings:display"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                },
                // Logs are off by default: turn them on, and show where they go.
                IDC_LOGS => {
                    with_ui(|ui| {
                        if !ui.settings.log_file {
                            ui.settings.log_file = true;
                            ui.settings.save();
                            LOG_ON.store(true, Ordering::Relaxed);
                            tracing::info!("log file turned on from the window");
                        }
                    });
                    if let Some(dir) = log_path().parent() {
                        let _ = std::fs::create_dir_all(dir);
                        open_path(dir);
                    }
                }
                IDC_QUIT => quit(),
                id if (IDC_SIZE..IDC_SIZE + MAX_ROWS).contains(&id) => choose_size(hwnd, id - IDC_SIZE),
                id if (IDC_ROW..IDC_ROW + MAX_ROWS).contains(&id) => {
                    with_ui(|ui| ui.toggle_row(id - IDC_ROW));
                }
                _ => {}
            }
            Some(LRESULT(0))
        }
        WM_DEVICES => {
            with_ui(|ui| ui.on_devices());
            Some(LRESULT(0))
        }
        // Keep the device list current: a cable plugged in takes over from
        // Wi-Fi, and the other way round. Less often while the window is hidden.
        WM_TIMER => {
            let tick = SCAN_TICKS.fetch_add(1, Ordering::Relaxed);
            let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
            let paused = with_ui(|ui| ui.paused).unwrap_or(false);
            if visible || (!paused && tick % 3 == 0) {
                start_scan(hwnd);
            }
            Some(LRESULT(0))
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_PAINT => {
            paint_window(hwnd);
            Some(LRESULT(0))
        }
        // The corners around the themed buttons.
        WM_CTLCOLORBTN => Some(LRESULT(white_brush().0 as isize)),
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
            with_ui(|ui| ui.layout(dpi));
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
                dpi: 96,
                font: HFONT::default(),
                font_title: HFONT::default(),
                font_small: HFONT::default(),
                icon_large: HICON::default(),
                scan: ScanResult::default(),
                rows: Vec::new(),
                addresses: Vec::new(),
                screens_asked: 0,
                modes_asked: Vec::new(),
            })
        });
        // Created after the UI state exists: its messages look the state up.
        let window = create_window(hinst);
        with_ui(|ui| {
            ui.window = window;
            ui.notify(NIM_ADD, None);
            ui.saver_applied = ui.settings.saver_active();
            let dpi = if window.hwnd.is_invalid() { GetDpiForSystem() } else { GetDpiForWindow(window.hwnd) };
            ui.layout(dpi);
            ui.rebuild();
        });
        if !window.hwnd.is_invalid() {
            SetTimer(Some(window.hwnd), SCAN_TIMER, 5000, None);
            start_scan(window.hwnd);
        }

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
