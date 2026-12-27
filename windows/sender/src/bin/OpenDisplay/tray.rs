//! The tray icon, its menu and the runs (one per device) on a controller
//! thread. The window is in `window`, the rules for devices in `devices`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use od_windows_sender::app::{self, RunConfig, SingleInstance};
use od_windows_sender::desktop::OutputMode;
use od_windows_sender::session::Status;
use od_windows_sender::size::{self, DisplaySize, Sizing};
use od_windows_sender::{adb, brightness, discover, display, driver, monitor, usbmux};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// Logged at start; windows-release.yml checks that the exe carries it.
const NAME_VERSION: &str = concat!("OpenDisplay ", env!("OD_SENDER_VERSION"));

use crate::devices::{self, Cabled, Chosen, Connection, MissingSizes, Row, Scan};
use crate::window::{self, Window};

pub(crate) const WM_TRAY: u32 = WM_APP + 1;
const WM_STATUS: u32 = WM_APP + 2;
/// Open the menu next to the icon (keyboard activation, scripted screenshots).
const WM_MENU_AT_ICON: u32 = WM_APP + 3;
/// A scan found other devices than the one before.
const WM_DEVICES: u32 = WM_APP + 4;
/// A device's backlight level, or its offer of it, changed (`brightness`).
const WM_BRIGHTNESS: u32 = WM_APP + 5;

const ID_STATUS: usize = 1;
const ID_DEVICES: usize = 2;
const ID_ADD_SCREEN: usize = 36;
const ID_REAL_SIZE: usize = 37;
/// The missing sizes have had time to settle (`Ui::check_sizes`).
const TIMER_MODES: usize = 1;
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
const ID_FORGET: usize = 34;
const ID_RECONNECT: usize = 35;
/// Pick a receiver: ID_RECEIVER + index into `RECEIVER_CHOICES`.
const ID_RECEIVER: usize = 200;
const ID_QUIT: usize = 99;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("OpenDisplay");
/// How Start with Windows starts the app: in the background, with only the
/// tray icon. Started any other way, it opens its window.
const BACKGROUND_ARG: &str = "--background";

pub(crate) fn wide(s: &str) -> Vec<u16> {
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
pub(crate) enum DisplayMode {
    #[default]
    Extend,
    Mirror,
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
            let name = od_windows_sender::monitor::label(&m);
            let (w, h) = m.size();
            let main = if m.primary { ", main" } else { "" };
            (m.device_path.clone(), format!("{name} ({w}x{h}{main})"))
        })
        .collect()
}

/// What the last scan found: the devices on the cable and the receivers on
/// the network.
static SCAN: Mutex<Option<Scan>> = Mutex::new(None);
/// The receivers offered the last time the menu was built.
static RECEIVER_CHOICES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// The cable's devices now, by `discover::cable_serials` key, and why
/// iPhones and iPads cannot be listed. Each iPhone/iPad is asked its name
/// once.
fn cabled() -> (Vec<Cabled>, Option<String>) {
    static NAMES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    let mut out = Vec::new();
    let mut error = None;
    match usbmux::list_devices() {
        Ok(list) => {
            for d in list {
                let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
                let known = names
                    .iter()
                    .find(|(s, _)| *s == d.serial)
                    .map(|(_, n)| n.clone());
                let name = known.or_else(|| match usbmux::device_name(d.device_id) {
                    Ok(name) => {
                        names.push((d.serial.clone(), name.clone()));
                        Some(name)
                    }
                    Err(e) => {
                        tracing::debug!("name of USB device {}: {e:#}", d.serial);
                        None
                    }
                });
                out.push(Cabled {
                    key: format!("usb:{}", d.serial),
                    name,
                    // Apple's USB product ids for devices in normal mode.
                    kind: match d.product_id {
                        Some(0x12AB) => "iPad",
                        Some(0x12A8) => "iPhone",
                        _ => "iPhone / iPad",
                    }
                    .into(),
                });
            }
        }
        Err(e) => error = Some(format!("{e:#}")),
    }
    for d in adb::list_devices().unwrap_or_default() {
        out.push(Cabled {
            key: format!("adb:{}", d.serial),
            name: d.model.clone(),
            kind: "Android device".into(),
        });
    }
    (out, error)
}

/// Keep `SCAN` current: the cable every few seconds (a device plugged in is
/// streamed to), the network less often.
fn watch_devices() {
    let _ = std::thread::Builder::new().name("scan".into()).spawn(|| {
        let mut net: Vec<(String, String)> = Vec::new();
        let mut round = 0u32;
        loop {
            if round.is_multiple_of(3)
                && let Ok(found) = discover::browse(Duration::from_secs(2))
            {
                net = found
                    .into_iter()
                    .filter_map(|r| Some((r.id?, r.name)))
                    .collect();
            }
            // Where the user put the virtual screens, for next time.
            display::track_layout();
            let (cable, usb_error) = cabled();
            let scan = Some(Scan {
                cable,
                net: net.clone(),
                usb_error,
            });
            let mut last = SCAN.lock().unwrap_or_else(|e| e.into_inner());
            if *last != scan {
                *last = scan;
                drop(last);
                post(WM_DEVICES);
            }
            round = round.wrapping_add(1);
            std::thread::sleep(Duration::from_secs(3));
        }
    });
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) display: DisplayMode,
    /// With `Mirror`: the device path of the screen to mirror, or the main screen.
    mirror_screen: Option<String>,
    connection: Connection,
    /// The one receiver earlier versions kept: read, and moved to `devices`.
    #[serde(skip_serializing)]
    receiver: Option<Chosen>,
    /// The receivers the user connected.
    devices: Vec<Chosen>,
    /// The receiver id each cabled device announced (`devices::rows`).
    learned: BTreeMap<String, String>,
    /// The virtual monitor each device takes (`devices::assign_slots`).
    slots: BTreeMap<String, usize>,
    /// The display size chosen for a device, by the names it goes by.
    sizes: BTreeMap<String, DisplaySize>,
    /// Virtual screens at the size they look like (`size`).
    real_size: bool,
    /// The backlight level picked here for a receiver, by its id: sent
    /// again each time it connects (`brightness`).
    brightness: BTreeMap<String, f64>,
    /// Sizes the driver was asked to add (`devices::missing_sizes`): a
    /// declined administrator prompt is not repeated on its own.
    modes_asked: Vec<(u32, u32)>,
    battery_saver: BatterySaver,
    pub(crate) log_file: bool,
}

fn data_dir(var: &str) -> PathBuf {
    let base = std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("OpenDisplay")
}

fn settings_path() -> PathBuf {
    data_dir("APPDATA").join("settings.json")
}

pub(crate) fn log_path() -> PathBuf {
    data_dir("LOCALAPPDATA").join("opendisplay.log")
}

impl Settings {
    fn load() -> Self {
        let mut s: Self = std::fs::read(settings_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if !driver::EXTEND {
            s.display = DisplayMode::Mirror;
        }
        if let Some(r) = s.receiver.take()
            && !s.devices.iter().any(|d| d.id.eq_ignore_ascii_case(&r.id))
        {
            s.devices.push(r);
        }
        s
    }

    pub(crate) fn save(&self) {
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

    /// Wi-Fi only, and no receiver picked yet: nothing to connect to.
    fn needs_choice(&self) -> bool {
        self.connection == Connection::Wifi && self.devices.is_empty()
    }

    /// How the virtual screen of the device called `name` is sized.
    fn sizing(&self, name: &str) -> Sizing {
        Sizing {
            size: self.sizes.get(name).copied().unwrap_or_default(),
            real_size: self.real_size,
        }
    }

    fn chosen(&self, id: &str) -> bool {
        self.devices.iter().any(|d| d.id.eq_ignore_ascii_case(id))
    }

    /// The run for one device.
    fn run_config(&self, dial: &devices::Dial) -> RunConfig {
        RunConfig {
            battery_saver: self.saver_active(),
            to: dial.to.map(str::to_owned),
            receiver: dial.receiver.clone(),
            cable: dial.cable.clone(),
            screen: self.slots.get(&dial.key).copied(),
            sizing: self.sizing(&dial.key),
            display: match self.display {
                // Strict: without a virtual monitor nothing is streamed, never
                // the main screen in its place.
                DisplayMode::Extend => "virtual".into(),
                DisplayMode::Mirror => match &self.mirror_screen {
                    Some(path) => format!("path:{path}"),
                    None => "primary".into(),
                },
            },
            ..RunConfig::default()
        }
    }
}

// --- log file (off unless enabled in the menu) -------------------------------

pub(crate) static LOG_ON: AtomicBool = AtomicBool::new(false);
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
                *f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p)
                    .ok();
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

// --- the runs, on a controller thread ---------------------------------------

enum Control {
    /// The runs there should be, by key. One that runs with the same
    /// configuration is left alone, unless `restart`.
    Set {
        runs: Vec<(String, RunConfig)>,
        restart: bool,
    },
    Quit(Sender<()>),
}

#[derive(Clone, PartialEq)]
pub(crate) enum TrayStatus {
    Starting,
    Status(Status),
    Error(String),
}

/// The state of each run, by key.
static STATUS: Mutex<Vec<(String, TrayStatus)>> = Mutex::new(Vec::new());
/// Which receiver is on which cable, as runs found out: (cable key,
/// receiver id), until the UI thread files them in `Settings::learned`.
static IDENTIFIED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
pub(crate) static HWND_TRAY: AtomicIsize = AtomicIsize::new(0);

fn post(msg: u32) {
    let h = HWND_TRAY.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// `None`: the run is over.
fn post_status(key: &str, s: Option<TrayStatus>) {
    let mut all = STATUS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(k, _)| k != key);
    if let Some(s) = s {
        all.push((key.to_string(), s));
        all.sort_by(|a, b| a.0.cmp(&b.0));
    }
    drop(all);
    post(WM_STATUS);
}

struct Run {
    key: String,
    cfg: RunConfig,
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

/// Stop `runs`, all at once: each takes its virtual monitor down.
fn stop_runs(runs: Vec<Run>) {
    for r in &runs {
        r.stop.store(true, Ordering::Relaxed);
    }
    display::leave_together(|| {
        for r in runs {
            let _ = r.handle.join();
            post_status(&r.key, None);
        }
    });
}

fn controller(rx: Receiver<Control>) {
    let mut current: Vec<Run> = Vec::new();
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Control::Set { runs, restart } => {
                let (keep, stop): (Vec<Run>, Vec<Run>) = current.into_iter().partition(|r| {
                    !restart && runs.iter().any(|(k, c)| *k == r.key && *c == r.cfg)
                });
                stop_runs(stop);
                current = keep;
                for (key, cfg) in runs {
                    if current.iter().any(|r| r.key == key) {
                        continue;
                    }
                    post_status(&key, Some(TrayStatus::Starting));
                    let stop = Arc::new(AtomicBool::new(false));
                    let (s, k, c) = (stop.clone(), key.clone(), cfg.clone());
                    let handle = std::thread::spawn(move || {
                        let key = k.clone();
                        let status: od_windows_sender::session::StatusFn =
                            Arc::new(move |st: Status| match st {
                                Status::Identified { receiver, cable } => {
                                    IDENTIFIED
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .push((cable, receiver));
                                    post(WM_STATUS);
                                }
                                st => post_status(&key, Some(TrayStatus::Status(st))),
                            });
                        if let Err(e) = app::run(&c, s, Some(status)) {
                            tracing::error!("{e:#}");
                            post_status(&k, Some(TrayStatus::Error(format!("{e:#}"))));
                        }
                    });
                    current.push(Run {
                        key,
                        cfg,
                        stop,
                        handle,
                    });
                }
            }
            Control::Quit(ack) => {
                stop_runs(std::mem::take(&mut current));
                let _ = ack.send(());
                return;
            }
        }
    }
}

// --- UI state (UI thread only) ------------------------------------------------

pub(crate) struct Ui {
    hwnd: HWND,
    pub(crate) hinst: HINSTANCE,
    pub(crate) settings: Settings,
    control: Sender<Control>,
    /// The runs and their state, by key (a copy of `STATUS`).
    runs: Vec<(String, TrayStatus)>,
    /// Battery saver state the runs were started with.
    saver_applied: bool,
    /// What the last scan found, and the device rows made of it.
    pub(crate) scan: Scan,
    pub(crate) rows: Vec<Row>,
    /// Devices the user disconnected (by cable key and receiver id), until
    /// they connect them again or the app restarts.
    off: Vec<String>,
    pub(crate) window: Window,
    pub(crate) dpi: u32,
    pub(crate) font: HFONT,
    pub(crate) font_title: HFONT,
    pub(crate) font_small: HFONT,
    pub(crate) icon_large: HICON,
    pub(crate) icon_sun: HICON,
    /// A device waits for a virtual screen and there are as many as can be
    /// (`refresh_driver`).
    pub(crate) screens_full: bool,
    /// Extend is chosen and the driver is not installed (`refresh_driver`).
    /// Never on Windows on Arm, which has no driver and no Extend.
    pub(crate) driver_missing: bool,
    /// The sizes found missing, until they have stayed the same for a while.
    modes_pending: Vec<(u32, u32)>,
    /// The receiver the open brightness slider belongs to.
    slider_of: Option<String>,
    /// The sizes the window offers to add (`check_sizes`).
    pub(crate) modes_missing: Vec<(u32, u32)>,
    /// When the user last chose a display size or real size: the one time
    /// the app asks for an administrator prompt by itself.
    size_chosen: Option<std::time::Instant>,
}

thread_local! {
    static UI: std::cell::RefCell<Option<Ui>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` on the UI state. Never call Win32 functions that pump messages
/// (TrackPopupMenu, MessageBox, waiting for the controller) inside `f`: the
/// window procedure re-enters and would find the state borrowed. A nested
/// call gets `None` instead of a panic.
pub(crate) fn with_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    UI.with(|u| match u.try_borrow_mut() {
        Ok(mut ui) => ui.as_mut().map(f),
        Err(_) => {
            tracing::warn!("UI state busy; event dropped");
            None
        }
    })
}

static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A device's screen at another size than wanted: (row, size wanted, size
/// it has).
pub(crate) type SizeGap = (usize, (u32, u32), (u32, u32));

/// What a menu command asks for beyond changing settings; done by the caller
/// after the UI state is released.
enum Action {
    None,
    OpenWindow,
    Quit,
}

fn streaming(s: &TrayStatus) -> bool {
    matches!(s, TrayStatus::Status(Status::Streaming { .. }))
}

/// A run that waits because every virtual screen is another device's.
fn wants_screen(s: &TrayStatus) -> bool {
    matches!(s, TrayStatus::Status(Status::NoScreen(why)) if why.contains(monitor::ALL_IN_USE))
}

impl Ui {
    /// How many devices are streamed to.
    pub(crate) fn streaming(&self) -> usize {
        self.runs.iter().filter(|(_, s)| streaming(s)).count()
    }

    /// Whether a device waits for a virtual screen of its own.
    pub(crate) fn wants_screen(&self) -> bool {
        driver::EXTEND && self.runs.iter().any(|(_, s)| wants_screen(s))
    }

    /// What the brightness slider of row `i` shows; `None`: the device
    /// does not offer its backlight now, and the row has no sun button.
    pub(crate) fn brightness_of(&self, i: usize) -> Option<f64> {
        brightness::desk().shown(self.rows.get(i)?.id.as_deref()?)
    }

    /// The sun button of row `i` was pressed: the slider is that device's
    /// from now on. Its level, to open the slider at.
    pub(crate) fn open_brightness(&mut self, i: usize) -> Option<f64> {
        let level = self.brightness_of(i)?;
        self.slider_of = self.rows[i].id.clone();
        Some(level)
    }

    /// The level of the device the open slider belongs to.
    pub(crate) fn open_level(&self) -> Option<f64> {
        brightness::desk().shown(self.slider_of.as_deref()?)
    }

    /// The slider was moved.
    pub(crate) fn pick_brightness(&mut self, level: f64) {
        let Some(id) = self.slider_of.clone() else {
            return;
        };
        let now = std::time::Instant::now();
        if let Some(level) = brightness::desk().pick(&id, level, now) {
            self.settings.brightness.insert(id, level);
        }
    }

    /// The slider closed: keep the level for the next connection.
    pub(crate) fn close_brightness(&mut self) {
        if self.slider_of.take().is_some() {
            self.settings.save();
        }
    }

    /// What the window and the menu say about the driver, asked of Windows
    /// once for each change rather than on every paint.
    pub(crate) fn refresh_driver(&mut self) {
        self.screens_full = self.wants_screen() && driver::screens() >= driver::MAX_SCREENS;
        self.driver_missing =
            driver::EXTEND && self.settings.display == DisplayMode::Extend && !driver::installed();
    }

    /// The runs there should be now.
    fn dials(&self) -> Vec<devices::Dial> {
        let s = &self.settings;
        devices::dials(&self.rows, &s.learned, &s.devices, &self.off, s.connection)
    }

    /// The state of the run for the device in row `i`, if it has one.
    pub(crate) fn run_of(&self, i: usize) -> Option<&TrayStatus> {
        let row = self.rows.get(i)?;
        self.runs.iter().find(|(k, _)| row.is(k)).map(|(_, s)| s)
    }

    /// Whether the device in row `i` is to be streamed to (the row's button
    /// then disconnects it).
    pub(crate) fn connected(&self, i: usize) -> bool {
        self.rows.get(i).is_some_and(|r| {
            r.id.as_deref().is_some_and(|id| self.settings.chosen(id))
                || self.dials().iter().any(|d| r.is(&d.key))
        })
    }

    /// What a run is called: its device's name.
    fn name_of(&self, key: &str) -> Option<&str> {
        self.rows
            .iter()
            .find(|r| r.is(key))
            .map(|r| r.name.as_str())
    }

    pub(crate) fn status_text(&self) -> (String, u16) {
        let (text, icon) = self.base_status_text();
        if self.saver_applied && self.streaming() > 0 {
            (format!("{text} (battery saver)"), icon)
        } else {
            (text, icon)
        }
    }

    fn base_status_text(&self) -> (String, u16) {
        if self.settings.needs_choice() {
            return ("Wi-Fi only: choose a receiver under Receiver".into(), 1);
        }
        match self.runs.as_slice() {
            [] => (
                match self.settings.connection {
                    Connection::Usb => "Waiting for an iPad, iPhone or Android device on USB",
                    Connection::Wifi => "Looking for an iPad, iPhone or Android device on Wi-Fi",
                    Connection::Auto => "Waiting for a device on USB, or choose one under Receiver",
                }
                .into(),
                1,
            ),
            [(key, status)] => self.run_text(key, status),
            all => {
                let icons: Vec<u16> = all.iter().map(|(k, s)| self.run_text(k, s).1).collect();
                let on = self.streaming();
                let icon = match on {
                    0 if icons.contains(&3) => 3,
                    0 => 1,
                    _ => 2,
                };
                (format!("{on} of {} devices connected", all.len()), icon)
            }
        }
    }

    /// One run's state in words, and its icon (1 waiting, 2 active, 3 warning).
    fn run_text(&self, key: &str, status: &TrayStatus) -> (String, u16) {
        let mirror_chosen = self.settings.display == DisplayMode::Mirror;
        let name = self.name_of(key);
        match status {
            TrayStatus::Starting
            | TrayStatus::Status(Status::Searching | Status::Identified { .. }) => (
                match (self.settings.connection, name) {
                    (Connection::Usb, Some(name)) => format!("Waiting for {name} on USB"),
                    (_, Some(name)) => format!("Looking for {name}"),
                    (_, None) => "Looking for the device".into(),
                },
                1,
            ),
            TrayStatus::Status(Status::Streaming {
                device,
                usb,
                extended,
                source,
                width,
                height,
                ..
            }) => {
                let link = if *usb { "USB" } else { "Wi-Fi" };
                if *extended && !mirror_chosen {
                    (
                        format!("{device} over {link}: second screen {width}x{height}"),
                        2,
                    )
                } else {
                    // The screen actually streamed, as Windows names it now.
                    (format!("{device} over {link}: mirroring {source}"), 2)
                }
            }
            // The window and the menu offer the install.
            TrayStatus::Status(Status::NoScreen(why)) if why.starts_with(monitor::NO_DRIVER) => {
                ("Not streaming: needs the display driver".into(), 3)
            }
            TrayStatus::Status(Status::NoScreen(why)) => (format!("Not streaming: {why}"), 3),
            TrayStatus::Status(Status::DeviceAsleep) => {
                ("Device locked; reconnects when unlocked".into(), 1)
            }
            TrayStatus::Status(Status::AppClosed) => (
                "OpenDisplay app closed on the device; connects when it reopens".into(),
                1,
            ),
            TrayStatus::Status(Status::Stopped) => ("Stopped".into(), 1),
            TrayStatus::Error(e) => (format!("Error: {e}"), 3),
        }
    }

    /// The tray icon for a state: 1 waiting, 2 active, 3 warning, in the
    /// colour that shows on the taskbar (assets/opendisplay.rc).
    fn icon(&self, id: u16) -> HICON {
        let id = match (id, light_taskbar()) {
            (1, false) => 4,
            (1, true) => 6,
            (2, true) => 5,
            (id, _) => id,
        };
        unsafe {
            LoadIconMetric(
                Some(self.hinst),
                PCWSTR(id as usize as *const u16),
                LIM_SMALL,
            )
            .unwrap_or_default()
        }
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
        let old = std::mem::replace(&mut self.runs, new.clone());
        let was_streaming = |key: &str| old.iter().any(|(k, s)| k == key && streaming(s));
        let mut balloon = None;
        // Which receiver is on which cable: from now on its network entry
        // and its cable are one device, and a chosen receiver's run takes
        // its cable (a Wi-Fi run moves onto it).
        let mut learned = false;
        let found = std::mem::take(&mut *IDENTIFIED.lock().unwrap_or_else(|e| e.into_inner()));
        for (cable, id) in found {
            if self.settings.learned.get(&cable) != Some(&id) {
                tracing::info!("{cable} is receiver {id}");
                self.settings.learned.insert(cable, id);
                learned = true;
            }
        }
        for (key, status) in &new {
            let TrayStatus::Status(Status::Streaming {
                device,
                receiver,
                cable,
                ..
            }) = status
            else {
                continue;
            };
            if !was_streaming(key) {
                balloon = Some((
                    format!("Connected to {device}"),
                    self.run_text(key, status).0,
                ));
            }
            if let (Some(id), Some(cable)) = (receiver, cable)
                && self.settings.learned.get(cable) != Some(id)
            {
                self.settings.learned.insert(cable.clone(), id.clone());
                learned = true;
            }
        }
        if learned {
            self.settings.save();
            self.rebuild(false);
        }
        self.check_sizes(false);
        self.notify(
            NIM_MODIFY,
            balloon.as_ref().map(|(t, b)| (t.as_str(), b.as_str())),
        );
        self.update_window();
    }

    /// The default desktop of the device in row `i` while it extends the
    /// desktop on a virtual screen, and the size chosen for it. Not while it
    /// mirrors, whatever the mirrored screen looks like.
    pub(crate) fn size_of(&self, i: usize) -> Option<(OutputMode, Sizing)> {
        if !(driver::EXTEND && self.settings.display == DisplayMode::Extend) {
            return None;
        }
        let Some(TrayStatus::Status(Status::Streaming {
            extended: true,
            desktop: (width, height, scale),
            ..
        })) = self.run_of(i)
        else {
            return None;
        };
        let default = OutputMode {
            width: *width,
            height: *height,
            hz: 60,
            scale: *scale,
        };
        let name = self.rows[i]
            .names()
            .find(|n| self.settings.sizes.contains_key(*n));
        Some((default, self.settings.sizing(name.unwrap_or_default())))
    }

    /// Choose a display size for the device in row `i`.
    pub(crate) fn set_size(&mut self, i: usize, size: DisplaySize) {
        let Some(row) = self.rows.get(i).cloned() else {
            return;
        };
        for name in row.names() {
            if size == DisplaySize::Default {
                self.settings.sizes.remove(name);
            } else {
                self.settings.sizes.insert(name.to_string(), size);
            }
        }
        self.chose_size();
        self.apply();
    }

    /// The user chose a size: the sizes the screens lack are judged again
    /// once the runs restarted with it, not by the runs before.
    fn chose_size(&mut self) {
        self.size_chosen = Some(std::time::Instant::now());
        self.modes_pending.clear();
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_MODES);
        }
    }

    /// The devices whose virtual screen runs at another size than the one
    /// chosen for them, because the driver does not offer that size and
    /// Windows took the nearest.
    pub(crate) fn size_gaps(&self) -> Vec<SizeGap> {
        let mut gaps = Vec::new();
        for i in 0..self.rows.len() {
            let Some((default, sizing)) = self.size_of(i) else {
                continue;
            };
            let want = size::output(&default, sizing);
            if let Some(TrayStatus::Status(Status::Streaming { width, height, .. })) =
                self.run_of(i)
                && (want.width, want.height) != (*width, *height)
            {
                gaps.push((i, (want.width, want.height), (*width, *height)));
            }
        }
        gaps
    }

    /// The sizes the driver lacks, in both orientations; none when it has
    /// them already (Windows has not caught up yet).
    fn missing_modes(&self) -> Vec<(u32, u32)> {
        let mut modes: Vec<(u32, u32)> = Vec::new();
        for (_, (w, h), _) in self.size_gaps() {
            for mode in [(w, h), (h, w)] {
                if !modes.contains(&mode) {
                    modes.push(mode);
                }
            }
        }
        if !modes.is_empty() && driver::has_modes(&modes) {
            modes.clear();
        }
        modes
    }

    /// Offer the sizes the driver lacks (`devices::missing_sizes`): a note
    /// with a button, or the administrator prompt right after the user
    /// chose a size. Every device reports on its own, so this waits until
    /// the sizes stayed the same for a while (`WM_TIMER` calls it again
    /// with `settled`).
    fn check_sizes(&mut self, settled: bool) {
        let missing = self.missing_modes();
        if missing.is_empty() {
            self.modes_pending.clear();
            self.modes_missing.clear();
            return;
        }
        if missing != self.modes_pending {
            self.modes_pending = missing;
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_MODES, 3000, None);
            }
            return;
        }
        if !settled {
            return;
        }
        let just_chosen = self
            .size_chosen
            .take()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60));
        let room = driver::room_for_modes(&missing);
        let asked = &self.settings.modes_asked;
        let what = devices::missing_sizes(&missing, room, just_chosen, asked);
        self.modes_missing = match what {
            MissingSizes::Nothing => Vec::new(),
            MissingSizes::Note | MissingSizes::Ask => missing,
        };
        if what == MissingSizes::Ask {
            self.add_sizes();
        }
        self.update_window();
    }

    /// Add the sizes the screens lack to the driver: `install-driver
    /// --modes` (an administrator prompt; it restarts the virtual screens).
    pub(crate) fn add_sizes(&mut self) {
        let modes = self.modes_missing.clone();
        if modes.is_empty() {
            return;
        }
        for mode in &modes {
            if !self.settings.modes_asked.contains(mode) {
                self.settings.modes_asked.push(*mode);
            }
        }
        self.settings.save();
        let list: Vec<String> = modes.iter().map(|(w, h)| format!("{w}x{h}")).collect();
        tracing::info!(
            "the virtual screens lack {}; asking to add them",
            list.join(", ")
        );
        run_cli(&format!("install-driver --modes {}", list.join(",")));
    }

    /// A scan found other devices.
    fn on_devices(&mut self) {
        let Some(scan) = SCAN.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
            return;
        };
        // A device that left the cable is streamed to again when it is
        // plugged back in: that is a choice like the first time.
        for row in &self.rows {
            let gone = |c: &String| !scan.cable.iter().any(|now| now.key == *c);
            if row.cable.as_ref().is_some_and(gone) {
                self.off.retain(|o| !row.is(o));
            }
        }
        self.scan = scan;
        self.rebuild(false);
    }

    /// Save the settings and bring every run in line with them.
    fn apply(&mut self) {
        self.settings.save();
        self.saver_applied = self.settings.saver_active();
        LOG_ON.store(self.settings.log_file, Ordering::Relaxed);
        self.rebuild(false);
    }

    /// Bring the rows, the runs and the window in line with the settings
    /// and the last scan. `restart`: also runs that would stay as they are.
    fn rebuild(&mut self, restart: bool) {
        let s = &self.settings;
        self.rows = devices::rows(&self.scan, &s.learned, &s.devices);
        // Chosen receivers go by the name they have now.
        let mut changed = false;
        for d in &mut self.settings.devices {
            let seen = self
                .rows
                .iter()
                .find(|r| r.is(&d.id) && (r.on_net || r.cable.is_some()));
            if let Some(r) = seen.filter(|r| r.name != d.name) {
                d.name = r.name.clone();
                changed = true;
            }
        }
        let dials = self.dials();
        let streamed: Vec<Row> = self
            .rows
            .iter()
            .filter(|r| dials.iter().any(|d| r.is(&d.key)))
            .cloned()
            .collect();
        changed |= devices::assign_slots(&streamed, &mut self.settings.slots);
        if changed {
            self.settings.save();
        }
        let runs = dials
            .iter()
            .map(|d| (d.key.clone(), self.settings.run_config(d)))
            .collect();
        let _ = self.control.send(Control::Set { runs, restart });
        self.notify(NIM_MODIFY, None);
        self.update_window();
    }

    /// The button of row `i`: disconnect a connected device, else connect it.
    pub(crate) fn toggle_row(&mut self, i: usize) {
        let Some(row) = self.rows.get(i).cloned() else {
            return;
        };
        let is = |name: &String| row.is(name);
        if self.connected(i) {
            self.settings.devices.retain(|d| !row.is(&d.id));
            self.off.extend(row.names().map(str::to_owned));
        } else {
            self.off.retain(|o| !is(o));
            if let Some(id) = row.id.clone().filter(|id| !self.settings.chosen(id)) {
                self.settings.devices.push(Chosen { id, name: row.name });
            }
        }
        self.apply();
    }

    pub(crate) fn disconnect_all(&mut self) {
        self.settings.devices.clear();
        self.off = self
            .rows
            .iter()
            .flat_map(|r| r.names())
            .map(str::to_owned)
            .collect();
        self.apply();
    }

    pub(crate) fn set_mode(&mut self, mode: DisplayMode) {
        let s = &mut self.settings;
        match mode {
            DisplayMode::Extend if driver::EXTEND && s.display != mode => {
                s.display = mode;
                self.apply();
            }
            DisplayMode::Mirror if s.display != mode => {
                s.display = mode;
                self.apply();
            }
            _ => self.update_window(),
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
            add(
                menu,
                MF_STRING | MF_GRAYED,
                ID_STATUS,
                &self.status_text().0,
            );
            // A run stopped, or waits for the app to reopen: retry now.
            if self.runs.iter().any(|(_, s)| stopped(s)) {
                add(menu, MF_STRING, ID_RECONNECT, "&Connect again");
            }
            if self.wants_screen() && !self.screens_full {
                add(
                    menu,
                    MF_STRING,
                    ID_ADD_SCREEN,
                    "&Add a virtual screen for another device...",
                );
            }
            if !self.window.hwnd.is_invalid() {
                add(menu, MF_STRING, ID_DEVICES, "&Devices...");
                let _ = SetMenuDefaultItem(menu, ID_DEVICES as u32, 0);
            }
            add(menu, MF_SEPARATOR, 0, "");

            if driver::EXTEND {
                add(
                    menu,
                    MF_STRING | check(self.settings.display == DisplayMode::Extend),
                    ID_EXTEND,
                    "&Extend: use as a second screen",
                );
            } else {
                add(
                    menu,
                    MF_STRING | MF_GRAYED,
                    ID_EXTEND,
                    "Extend: not on Windows on Arm yet (driver refused)",
                );
            }
            if let Ok(mirror) = CreatePopupMenu() {
                let mirroring = self.settings.display == DisplayMode::Mirror;
                let chosen = self.settings.mirror_screen.as_deref();
                add(
                    mirror,
                    MF_STRING | check(mirroring && chosen.is_none()),
                    ID_MIRROR,
                    "Mirror the &main screen",
                );
                let screens = mirror_screens();
                for (i, (path, label)) in screens.iter().enumerate() {
                    let on = mirroring && chosen.is_some_and(|c| c.eq_ignore_ascii_case(path));
                    add(
                        mirror,
                        MF_STRING | check(on),
                        ID_MIRROR_SCREEN + i,
                        &label.to_string(),
                    );
                }
                *MIRROR_CHOICES.lock().unwrap_or_else(|e| e.into_inner()) = screens;
                let label = if mirroring {
                    "&Mirror a screen (active)"
                } else {
                    "&Mirror a screen"
                };
                let t = wide(label);
                let _ = AppendMenuW(menu, MF_POPUP, mirror.0 as usize, PCWSTR(t.as_ptr()));
            }
            if driver::EXTEND {
                add(
                    menu,
                    MF_STRING | check(self.settings.real_size),
                    ID_REAL_SIZE,
                    "Screens at their &real size (softer picture)",
                );
            }
            add(menu, MF_SEPARATOR, 0, "");

            if let Ok(conn) = CreatePopupMenu() {
                let c = self.settings.connection;
                add(
                    conn,
                    MF_STRING | check(c == Connection::Auto),
                    ID_CONN_AUTO,
                    "&Automatic (USB, else Wi-Fi)",
                );
                add(
                    conn,
                    MF_STRING | check(c == Connection::Usb),
                    ID_CONN_USB,
                    "&USB cable only",
                );
                add(
                    conn,
                    MF_STRING | check(c == Connection::Wifi),
                    ID_CONN_WIFI,
                    "&Wi-Fi only",
                );
                let t = wide("&Connection");
                let _ = AppendMenuW(menu, MF_POPUP, conn.0 as usize, PCWSTR(t.as_ptr()));
            }
            if let Ok(rx) = CreatePopupMenu() {
                // Every receiver seen on the network or chosen, checked
                // while it is chosen: several can be.
                let picked = &self.settings.devices;
                let mut offered: Vec<(String, String)> = Vec::new();
                for r in self.rows.iter().filter(|r| r.on_net || r.cable.is_none()) {
                    let Some(id) = &r.id else { continue };
                    let name = if r.on_net || r.cable.is_some() {
                        r.name.clone()
                    } else {
                        format!("{} (not seen right now)", r.name)
                    };
                    let on = self.settings.chosen(id);
                    add(
                        rx,
                        MF_STRING | check(on),
                        ID_RECEIVER + offered.len(),
                        &name,
                    );
                    offered.push((id.clone(), r.name.clone()));
                }
                if offered.is_empty() {
                    add(
                        rx,
                        MF_STRING | MF_GRAYED,
                        0,
                        "No receiver seen on Wi-Fi yet",
                    );
                }
                if !picked.is_empty() {
                    add(rx, MF_SEPARATOR, 0, "");
                    let what = match picked.as_slice() {
                        [p] => format!("&Forget {}", p.name),
                        _ => "&Forget all".into(),
                    };
                    add(rx, MF_STRING, ID_FORGET, &what);
                }
                *RECEIVER_CHOICES.lock().unwrap_or_else(|e| e.into_inner()) = offered;
                let label = match picked.as_slice() {
                    [] => "&Receiver".into(),
                    [p] => format!("&Receiver: {}", p.name),
                    several => format!("&Receivers: {}", several.len()),
                };
                let t = wide(&label);
                let _ = AppendMenuW(menu, MF_POPUP, rx.0 as usize, PCWSTR(t.as_ptr()));
            }
            if let Ok(saver) = CreatePopupMenu() {
                let b = self.settings.battery_saver;
                add(
                    saver,
                    MF_STRING | check(b == BatterySaver::Off),
                    ID_SAVER_OFF,
                    "O&ff: smoothest (up to 60 fps)",
                );
                add(
                    saver,
                    MF_STRING | check(b == BatterySaver::On),
                    ID_SAVER_ON,
                    "&On: 30 fps, less GPU and battery use",
                );
                add(
                    saver,
                    MF_STRING | check(b == BatterySaver::Auto),
                    ID_SAVER_AUTO,
                    "&Automatic: on when running on battery",
                );
                let label = if self.settings.saver_active() {
                    "&Battery saver (active)"
                } else {
                    "&Battery saver"
                };
                let t = wide(label);
                let _ = AppendMenuW(menu, MF_POPUP, saver.0 as usize, PCWSTR(t.as_ptr()));
            }
            add(
                menu,
                MF_STRING | check(autostart_enabled()),
                ID_AUTOSTART,
                "&Start with Windows",
            );
            add(
                menu,
                MF_STRING | check(self.settings.log_file),
                ID_LOG,
                "Write &log file",
            );
            if log_path().exists() {
                add(menu, MF_STRING, ID_OPEN_LOG, "O&pen log file");
            }
            if driver::EXTEND && !driver::installed() {
                add(menu, MF_SEPARATOR, 0, "");
                add(
                    menu,
                    MF_STRING,
                    ID_INSTALL_DRIVER,
                    "&Install virtual display driver...",
                );
            }
            add(menu, MF_SEPARATOR, 0, "");
            add(menu, MF_STRING, ID_QUIT, "&Quit OpenDisplay");

            Some(menu)
        }
    }

    fn command(&mut self, id: usize) -> Action {
        let s = &mut self.settings;
        match id {
            ID_EXTEND if driver::EXTEND && s.display != DisplayMode::Extend => {
                s.display = DisplayMode::Extend;
                self.apply();
            }
            ID_MIRROR if s.display != DisplayMode::Mirror || s.mirror_screen.is_some() => {
                s.display = DisplayMode::Mirror;
                s.mirror_screen = None;
                self.apply();
            }
            id if (ID_MIRROR_SCREEN..ID_MIRROR_SCREEN + 64).contains(&id) => {
                let choice = MIRROR_CHOICES
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(id - ID_MIRROR_SCREEN)
                    .cloned();
                if let Some((path, _)) = choice
                    && (s.display != DisplayMode::Mirror
                        || s.mirror_screen.as_deref() != Some(path.as_str()))
                {
                    s.display = DisplayMode::Mirror;
                    s.mirror_screen = Some(path);
                    self.apply();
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
            id if (ID_RECEIVER..ID_RECEIVER + 64).contains(&id) => {
                let choice = RECEIVER_CHOICES
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(id - ID_RECEIVER)
                    .cloned();
                // Choosing a chosen receiver again lets it go.
                if let Some((id, name)) = choice {
                    if s.chosen(&id) {
                        s.devices.retain(|d| !d.id.eq_ignore_ascii_case(&id));
                    } else {
                        self.off.retain(|o| !o.eq_ignore_ascii_case(&id));
                        s.devices.push(Chosen { id, name });
                    }
                    self.apply();
                }
            }
            ID_FORGET if !s.devices.is_empty() => {
                s.devices.clear();
                self.apply();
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
            ID_REAL_SIZE if driver::EXTEND => {
                s.real_size = !s.real_size;
                self.chose_size();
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
            ID_RECONNECT => {
                self.settings.save();
                self.rebuild(true);
            }
            ID_OPEN_LOG => open_path(&log_path()),
            ID_INSTALL_DRIVER => install_driver(None),
            ID_ADD_SCREEN if !self.screens_full => install_driver(Some(driver::screens() + 1)),
            ID_DEVICES => return Action::OpenWindow,
            ID_QUIT => return Action::Quit,
            _ => {}
        }
        Action::None
    }
}

/// A run that stays as it is until Connect again: it failed, or the app was
/// closed on its device.
fn stopped(s: &TrayStatus) -> bool {
    matches!(
        s,
        TrayStatus::Error(_) | TrayStatus::Status(Status::AppClosed)
    )
}

pub(crate) fn open_path(p: &std::path::Path) {
    let p = wide(&p.to_string_lossy());
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(p.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Run `od-sender install-driver` (it asks for admin rights itself and
/// shows the result). A running session sees the monitor within 2 s; a
/// restart here would bypass the settings checks in `Ui::rebuild`.
/// `screens`: have that many virtual screens (a device waits for its own).
pub(crate) fn install_driver(screens: Option<usize>) {
    run_cli(&match screens {
        Some(n) => format!("install-driver --screens {}", n.min(driver::MAX_SCREENS)),
        None => "install-driver".into(),
    });
}

/// Start `od-sender <args>` in a window of its own.
fn run_cli(args: &str) {
    let Some(cli) = std::env::current_exe()
        .ok()
        .and_then(|e| Some(e.parent()?.join("od-sender.exe")))
    else {
        return;
    };
    let exe = wide(&cli.to_string_lossy());
    let args = wide(args);
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(exe.as_ptr()),
            PCWSTR(args.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Whether the taskbar is light (Settings > Personalization > Colors):
/// the tray symbol is then drawn dark.
fn light_taskbar() -> bool {
    personalize(w!("SystemUsesLightTheme")) == Some(1)
}

/// Whether apps are in dark mode (the same page of Settings): the window
/// then is too. Light where Windows does not say.
pub(crate) fn dark_apps() -> bool {
    personalize(w!("AppsUseLightTheme")) == Some(0)
}

/// A value of Windows' light and dark mode settings.
fn personalize(name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut len = size_of::<u32>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as _),
            Some(&mut len),
        )
    };
    read.is_ok().then_some(value)
}

fn autostart_enabled() -> bool {
    unsafe {
        let mut len = 0u32;
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut len),
        )
        .is_ok()
    }
}

fn set_autostart(on: bool) {
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            let cmd = wide(&format!("\"{}\" {BACKGROUND_ARG}", exe.display()));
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

/// Stop streaming (taking the virtual monitors down), remove the icon, exit.
pub(crate) fn quit() {
    let control = with_ui(|ui| {
        for (_, s) in &mut ui.runs {
            *s = TrayStatus::Status(Status::Stopped);
        }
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
pub(crate) fn icon_anchor(hwnd: HWND) -> Option<POINT> {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    let r = unsafe { Shell_NotifyIconGetRect(&id).ok()? };
    Some(POINT {
        x: (r.left + r.right) / 2,
        y: r.top,
    })
}

/// Show the tray menu (at the cursor, or above the icon) and run the chosen command.
fn show_menu(hwnd: HWND, at_icon: bool) {
    let Some(menu) = with_ui(|ui| ui.build_menu()).flatten() else {
        return;
    };
    let cmd = unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        if at_icon && let Some(p) = icon_anchor(hwnd) {
            pt = p;
        }
        // Required so the menu closes when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        // Modal: pumps messages, so no UI borrow may be held here.
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            pt.x,
            pt.y,
            Some(0),
            hwnd,
            None,
        );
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
        Some(Action::OpenWindow) => window::open(),
        _ => {}
    }
}

fn handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        // A click opens the window, as the Mac app's menu bar icon does; the
        // menu is on the right button (and on the left one where the window
        // could not be created).
        WM_TRAY => {
            let event = lparam.0 as u32;
            let has_window = with_ui(|ui| !ui.window.hwnd.is_invalid()).unwrap_or(false);
            if event == WM_LBUTTONUP && has_window {
                window::open();
            } else if event == WM_LBUTTONUP || event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                show_menu(hwnd, false);
            }
            Some(LRESULT(0))
        }
        WM_BRIGHTNESS => {
            window::sync_slider();
            Some(LRESULT(0))
        }
        WM_DEVICES => {
            with_ui(|ui| ui.on_devices());
            Some(LRESULT(0))
        }
        WM_TIMER if wparam.0 == TIMER_MODES => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_MODES);
            }
            with_ui(|ui| ui.check_sizes(true));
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
        // Charger plugged in/out or energy saver toggled: follow it in
        // Automatic. A run that stopped (an error, the app closed on the
        // device) stays stopped until Connect again.
        WM_POWERBROADCAST => {
            if wparam.0 == PBT_APMPOWERSTATUSCHANGE as usize {
                with_ui(|ui| {
                    let stopped = ui.runs.iter().any(|(_, s)| stopped(s));
                    if ui.settings.battery_saver == BatterySaver::Auto
                        && ui.settings.saver_active() != ui.saver_applied
                        && !stopped
                    {
                        tracing::info!(
                            "power source changed; battery saver {}",
                            if on_battery() { "on" } else { "off" }
                        );
                        ui.apply();
                    }
                });
            }
            Some(LRESULT(1))
        }
        // The taskbar may have changed colour: draw the symbol to match.
        WM_SETTINGCHANGE => {
            with_ui(|ui| ui.notify(NIM_MODIFY, None));
            None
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
        MessageBoxW(
            None,
            PCWSTR(t.as_ptr()),
            w!("OpenDisplay"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// Asks a running OpenDisplay to show its window, as a click on its tray
/// icon does. False when none runs (the lock is the CLI's).
fn show_running() -> bool {
    unsafe {
        let Ok(hwnd) = FindWindowW(w!("OpenDisplayTray"), PCWSTR::null()) else {
            return false;
        };
        if hwnd.is_invalid() {
            return false;
        }
        // Lets it bring its window to the front.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        PostMessageW(
            Some(hwnd),
            WM_TRAY,
            WPARAM(0),
            LPARAM(WM_LBUTTONUP as isize),
        )
        .is_ok()
    }
}

pub fn main() {
    app::set_dpi_awareness();
    // Windows 11 hides a new tray icon behind the ^ button, so a start by
    // hand opens the window (a second start shows the running app's), as
    // opening the app on the Mac does. Start with Windows passes
    // BACKGROUND_ARG and stays in the tray.
    let background = std::env::args().any(|a| a == BACKGROUND_ARG);
    let _instance = match SingleInstance::acquire() {
        Ok(i) => i,
        Err(e) => {
            if !(background || show_running()) {
                message_box(&format!("{e:#}"));
            }
            return;
        }
    };
    init_logging();
    let settings = Settings::load();
    LOG_ON.store(settings.log_file, Ordering::Relaxed);
    // The levels picked here before, for each receiver's next connection,
    // and word of every change a session sees.
    for (id, level) in &settings.brightness {
        brightness::desk().remember(id, *level);
    }
    brightness::desk().watch(|| post(WM_BRIGHTNESS));
    tracing::info!("{NAME_VERSION} starting");

    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class = w!("OpenDisplayTray");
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
        TASKBAR_CREATED.store(
            RegisterWindowMessageW(w!("TaskbarCreated")),
            Ordering::Relaxed,
        );

        // No session runs yet: a virtual monitor on the desktop is a leftover.
        if driver::EXTEND {
            display::detach_idle();
        }
        let (tx, rx) = mpsc::channel();
        let ctl = std::thread::Builder::new()
            .name("controller".into())
            .spawn(move || controller(rx))
            .expect("controller thread");

        let window = window::create(hinst);
        UI.with(|u| {
            *u.borrow_mut() = Some(Ui {
                hwnd,
                hinst,
                settings,
                control: tx,
                runs: Vec::new(),
                saver_applied: false,
                scan: Scan::default(),
                rows: Vec::new(),
                off: Vec::new(),
                window,
                dpi: 96,
                font: HFONT::default(),
                font_title: HFONT::default(),
                font_small: HFONT::default(),
                icon_large: HICON::default(),
                icon_sun: HICON::default(),
                screens_full: false,
                driver_missing: false,
                modes_pending: Vec::new(),
                slider_of: None,
                modes_missing: Vec::new(),
                size_chosen: None,
            })
        });
        with_ui(|ui| {
            ui.notify(NIM_ADD, None);
            ui.saver_applied = ui.settings.saver_active();
            if !window.hwnd.is_invalid() {
                ui.layout(windows::Win32::UI::HiDpi::GetDpiForWindow(window.hwnd));
            }
            // Chosen receivers start now; cabled devices with the first scan.
            ui.rebuild(false);
        });
        watch_devices();
        // An entry from before BACKGROUND_ARG, or for a folder the app has
        // moved from, is written again.
        if autostart_enabled() {
            set_autostart(true);
        }
        if !background {
            window::open();
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        UI.with(|u| *u.borrow_mut() = None);
        let _ = ctl.join();
    }
}
