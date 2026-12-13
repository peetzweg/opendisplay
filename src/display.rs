//! The display that gets streamed: an existing monitor, or a virtual monitor
//! created for the receiver (sized from its `hello`, §6.7).

use anyhow::{Context, Result, bail};
use tracing::info;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{LPARAM, LUID, RECT};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::Graphics::Gdi::*;
use windows::core::{BOOL, PCWSTR};

use crate::desktop::OutputMode;

#[derive(Debug, Clone)]
pub struct Monitor {
    /// GDI name, `\\.\DISPLAYn`: what DXGI and ChangeDisplaySettings use.
    pub device_name: String,
    /// Desktop coordinates in physical pixels (the process is per-monitor DPI aware).
    pub rect: RECT,
    pub primary: bool,
    pub friendly: String,
    /// `\\?\DISPLAY#<PnP id>#...`, identifies virtual monitors.
    pub device_path: String,
    /// Effective DPI (96 = 100% scaling).
    pub dpi: u32,
}

impl Monitor {
    pub fn size(&self) -> (u32, u32) {
        ((self.rect.right - self.rect.left) as u32, (self.rect.bottom - self.rect.top) as u32)
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

/// One display path: a desktop source driving a monitor target.
#[derive(Debug, Clone)]
struct PathInfo {
    gdi: String,
    friendly: String,
    device_path: String,
    source: (LUID, u32),
}

/// Every target in the display configuration, raw, for diagnostics:
/// (source gdi name or error, target friendly name, device path, available, active).
pub fn debug_paths() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if let Err(e) = GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut np, &mut nm).ok() {
            return vec![format!("GetDisplayConfigBufferSizes: {e}")];
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if let Err(e) = QueryDisplayConfig(QDC_ALL_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).ok() {
            return vec![format!("QueryDisplayConfig: {e}")];
        }
        for p in &paths[..np as usize] {
            let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            src.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            src.header.size = size_of_val(&src) as u32;
            src.header.adapterId = p.sourceInfo.adapterId;
            src.header.id = p.sourceInfo.id;
            let rs = DisplayConfigGetDeviceInfo(&mut src.header);
            let mut tgt = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            tgt.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            tgt.header.size = size_of_val(&tgt) as u32;
            tgt.header.adapterId = p.targetInfo.adapterId;
            tgt.header.id = p.targetInfo.id;
            let rt = DisplayConfigGetDeviceInfo(&mut tgt.header);
            out.push(format!(
                "src {} [{:x}:{}] (rc {rs}) -> tgt [{:x}:{}] {:?} {} (rc {rt}) available={} active={}",
                from_wide(&src.viewGdiDeviceName),
                p.sourceInfo.adapterId.LowPart,
                p.sourceInfo.id,
                p.targetInfo.adapterId.LowPart,
                p.targetInfo.id,
                from_wide(&tgt.monitorFriendlyDeviceName),
                from_wide(&tgt.monitorDevicePath),
                p.targetInfo.targetAvailable.as_bool(),
                p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0,
            ));
        }
    }
    out
}

/// Paths from the display configuration (`QDC_ALL_PATHS` also lists
/// monitors that are connected but not part of the desktop).
fn display_paths(flags: QUERY_DISPLAY_CONFIG_FLAGS) -> Vec<PathInfo> {
    let mut out = Vec::new();
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(flags, &mut np, &mut nm).is_err() {
            return out;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(flags, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).is_err() {
            return out;
        }
        for p in &paths[..np as usize] {
            if p.targetInfo.targetAvailable.as_bool() == false {
                continue;
            }
            let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            src.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            src.header.size = size_of_val(&src) as u32;
            src.header.adapterId = p.sourceInfo.adapterId;
            src.header.id = p.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut src.header) != 0 {
                continue;
            }
            let mut tgt = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            tgt.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            tgt.header.size = size_of_val(&tgt) as u32;
            tgt.header.adapterId = p.targetInfo.adapterId;
            tgt.header.id = p.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut tgt.header) != 0 {
                continue;
            }
            out.push(PathInfo {
                gdi: from_wide(&src.viewGdiDeviceName),
                friendly: from_wide(&tgt.monitorFriendlyDeviceName),
                device_path: from_wide(&tgt.monitorDevicePath),
                source: (p.sourceInfo.adapterId, p.sourceInfo.id),
            });
        }
    }
    out
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn cb(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        unsafe {
            let list = &mut *(data.0 as *mut Vec<Monitor>);
            let mut mi = MONITORINFOEXW::default();
            mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(h, &mut mi.monitorInfo).as_bool() {
                list.push(Monitor {
                    device_name: from_wide(&mi.szDevice),
                    rect: mi.monitorInfo.rcMonitor,
                    primary: mi.monitorInfo.dwFlags & 1 != 0,
                    friendly: String::new(),
                    device_path: String::new(),
                    dpi: {
                        let (mut x, mut y) = (96u32, 96u32);
                        let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut x, &mut y);
                        x
                    },
                });
            }
            true.into()
        }
    }
    let mut list: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut list as *mut _ as isize));
    }
    let paths = display_paths(QDC_ONLY_ACTIVE_PATHS);
    for m in &mut list {
        if let Some(p) = paths.iter().find(|p| p.gdi.eq_ignore_ascii_case(&m.device_name)) {
            m.friendly = p.friendly.clone();
            m.device_path = p.device_path.clone();
        }
    }
    list.sort_by_key(|m| m.device_name.clone());
    list
}

/// Select `mode` on `device_name`; with `right_of_primary` also place it to
/// the right of the primary monitor, top-aligned.
pub fn set_mode(device_name: &str, w: u32, h: u32, hz: u32, position: Option<(i32, i32)>) -> Result<()> {
    stage_mode(device_name, w, h, hz, position)?;
    apply_staged()?;
    info!("{device_name}: mode {w}x{h}@{hz}");
    Ok(())
}

/// Apply the modes staged with `stage_mode`.
fn apply_staged() -> Result<()> {
    let r = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None) };
    if r != DISP_CHANGE_SUCCESSFUL {
        bail!("applying display settings failed: {}", r.0);
    }
    Ok(())
}

/// Record a mode for `device_name` without changing the desktop yet
/// (`apply_staged` does, for all that were staged).
fn stage_mode(device_name: &str, w: u32, h: u32, hz: u32, position: Option<(i32, i32)>) -> Result<()> {
    unsafe {
        let name = wide(device_name);
        let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        dm.dmPelsWidth = w;
        dm.dmPelsHeight = h;
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT;
        if hz > 0 {
            dm.dmDisplayFrequency = hz;
            dm.dmFields |= DM_DISPLAYFREQUENCY;
        }
        if let Some((x, y)) = position {
            dm.Anonymous1.Anonymous2.dmPosition = windows::Win32::Foundation::POINTL { x, y };
            dm.dmFields |= DM_POSITION;
        }
        let r = ChangeDisplaySettingsExW(
            PCWSTR(name.as_ptr()),
            Some(&dm),
            None,
            CDS_UPDATEREGISTRY | CDS_NORESET,
            None,
        );
        if r != DISP_CHANGE_SUCCESSFUL && hz > 0 {
            // The mode list may not carry this exact rate; take any.
            dm.dmFields &= !DM_DISPLAYFREQUENCY;
            let r2 = ChangeDisplaySettingsExW(PCWSTR(name.as_ptr()), Some(&dm), None, CDS_UPDATEREGISTRY | CDS_NORESET, None);
            if r2 != DISP_CHANGE_SUCCESSFUL {
                bail!("ChangeDisplaySettingsEx({device_name}, {w}x{h}) failed: {}", r2.0);
            }
        } else if r != DISP_CHANGE_SUCCESSFUL {
            bail!("ChangeDisplaySettingsEx({device_name}, {w}x{h}) failed: {}", r.0);
        }
        Ok(())
    }
}

/// Supported modes of a display (width, height, hz), for diagnostics.
pub fn modes(device_name: &str) -> Vec<(u32, u32, u32)> {
    let name = wide(device_name);
    let mut out = Vec::new();
    unsafe {
        for i in 0.. {
            let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            if !EnumDisplaySettingsW(PCWSTR(name.as_ptr()), ENUM_DISPLAY_SETTINGS_MODE(i), &mut dm).as_bool() {
                break;
            }
            let m = (dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency);
            if !out.contains(&m) {
                out.push(m);
            }
        }
    }
    out
}

/// Windows' scaling steps; the undocumented DPI-scale device info indexes
/// into this table relative to the monitor's recommended step.
const DPI_STEPS: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

/// The scaling Windows offers at or below `percent` (a monitor may not go
/// as high: `set_scaling` tells).
pub fn scaling_step(percent: u32) -> u32 {
    DPI_STEPS.iter().rev().copied().find(|&s| s <= percent).unwrap_or(DPI_STEPS[0])
}

#[repr(C)]
struct DpiScaleGet {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min_rel: i32,
    cur_rel: i32,
    max_rel: i32,
}

#[repr(C)]
struct DpiScaleSet {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    rel: i32,
}

/// Set a monitor's scaling (Settings > Display > Scale) to the nearest
/// supported step at or below `percent`. Uses the undocumented
/// DisplayConfig DPI-scale info (types -3/-4) that Settings itself uses.
pub fn set_scaling(device_name: &str, percent: u32) -> Result<u32> {
    let path = display_paths(QDC_ONLY_ACTIVE_PATHS)
        .into_iter()
        .find(|p| p.gdi.eq_ignore_ascii_case(device_name))
        .with_context(|| format!("{device_name} is not active"))?;
    unsafe {
        let mut get = DpiScaleGet {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(-3),
                size: size_of::<DpiScaleGet>() as u32,
                adapterId: path.source.0,
                id: path.source.1,
            },
            min_rel: 0,
            cur_rel: 0,
            max_rel: 0,
        };
        if DisplayConfigGetDeviceInfo(&mut get.header) != 0 {
            bail!("reading the scaling of {device_name} failed");
        }
        let recommended = (-get.min_rel).max(0) as usize;
        let max = (recommended as i32 + get.max_rel).clamp(0, DPI_STEPS.len() as i32 - 1) as usize;
        let want = DPI_STEPS.iter().rposition(|&s| s <= percent).unwrap_or(0).min(max);
        let current = DPI_STEPS[(recommended as i32 + get.cur_rel).clamp(0, 11) as usize];
        if DPI_STEPS[want] == current {
            return Ok(current);
        }
        let mut set = DpiScaleSet {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(-4),
                size: size_of::<DpiScaleSet>() as u32,
                adapterId: path.source.0,
                id: path.source.1,
            },
            rel: want as i32 - recommended as i32,
        };
        if DisplayConfigSetDeviceInfo(&mut set.header) != 0 {
            bail!("setting the scaling of {device_name} failed");
        }
        info!("{device_name}: scaling {current}% -> {}%", DPI_STEPS[want]);
        Ok(DPI_STEPS[want])
    }
}

/// Whether a virtual display driver's monitor is connected, even if it is
/// not part of the desktop right now.
pub fn virtual_monitor_connected() -> bool {
    display_paths(QDC_ALL_PATHS)
        .iter()
        .any(|p| looks_virtual_path(&p.friendly, &p.device_path))
}

/// The monitors the virtual display driver provides (device paths, attached
/// or not), in a stable order: the nth is "screen n" of `VirtualMonitor::on`.
pub fn virtual_monitor_paths() -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for p in display_paths(QDC_ALL_PATHS) {
        if !p.device_path.is_empty()
            && looks_virtual_path(&p.friendly, &p.device_path)
            && !seen.iter().any(|s| s.eq_ignore_ascii_case(&p.device_path))
        {
            seen.push(p.device_path);
        }
    }
    seen.sort_by_key(|s| s.to_lowercase());
    seen
}

/// How many monitors the virtual display driver provides, attached or not.
pub fn virtual_monitor_count() -> usize {
    virtual_monitor_paths().len()
}

/// The virtual monitors that are part of the desktop.
fn attached_virtuals() -> Vec<Monitor> {
    monitors().into_iter().filter(|m| !m.primary && looks_virtual(m)).collect()
}

/// Virtual monitors in use by a session of this process, by `claim_key`:
/// with several devices connected each session streams its own.
static CLAIMED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// Attaching changes the whole display configuration: one session at a time.
static ATTACHING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn claimed() -> Vec<String> {
    CLAIMED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn is_claimed(list: &[String], key: &str) -> bool {
    list.iter().any(|c| c.eq_ignore_ascii_case(key))
}

// --- where the user put the virtual monitors -----------------------------------
//
// Windows does not keep a virtual monitor's place: attached again, it lands
// to the right of everything. So the arrangement is remembered here, per set
// of attached monitors, and put back when that set is on the desktop again.

/// Virtual monitor device path (lower case) -> top-left corner on the desktop.
type Layout = std::collections::BTreeMap<String, (i32, i32)>;

fn layouts_file() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("APPDATA")?).join("OpenDisplay").join("screens.json"))
}

/// The saved arrangements, by `topology`.
fn load_layouts() -> std::collections::BTreeMap<String, Layout> {
    layouts_file()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The set of monitors on the desktop, as a key.
fn topology(all: &[Monitor]) -> String {
    let mut paths: Vec<String> = all.iter().map(|m| m.device_path.to_lowercase()).collect();
    paths.sort();
    paths.join("|")
}

fn virtual_positions(all: &[Monitor]) -> Layout {
    all.iter()
        .filter(|m| !m.primary && looks_virtual(m) && !m.device_path.is_empty())
        .map(|m| (m.device_path.to_lowercase(), (m.rect.left, m.rect.top)))
        .collect()
}

/// What `track_layout` saw last: (topology, positions).
static LAST_LAYOUT: std::sync::Mutex<Option<(String, Layout)>> = std::sync::Mutex::new(None);

/// Remember where the virtual monitors are when the user moved one
/// (Settings > Display). Call it now and then while streaming, with the
/// monitors as they are (`monitors()`). A change
/// that comes with a monitor joining or leaving the desktop is Windows'
/// doing and is not remembered.
pub fn track_layout(all: &[Monitor]) {
    // Not while a monitor is being attached and put back in place.
    let _guard = match ATTACHING.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    let now = (topology(all), virtual_positions(all));
    let mut last = LAST_LAYOUT.lock().unwrap_or_else(|e| e.into_inner());
    let moved = matches!(&*last, Some((t, p)) if *t == now.0 && *p != now.1);
    if moved && !now.1.is_empty() {
        let mut layouts = load_layouts();
        layouts.insert(now.0.clone(), now.1.clone());
        if let (Some(file), Ok(json)) = (layouts_file(), serde_json::to_vec_pretty(&layouts)) {
            let _ = std::fs::create_dir_all(file.parent().unwrap_or(std::path::Path::new(".")));
            match std::fs::write(&file, json) {
                Ok(()) => info!("remembered the arrangement of the virtual monitors"),
                Err(e) => tracing::warn!("saving {}: {e}", file.display()),
            }
        }
    }
    *last = Some(now);
}

/// Put the virtual monitors back where the user arranged them for the set
/// of monitors now on the desktop. Call it with `ATTACHING` held.
fn restore_layout() {
    let all = monitors();
    let Some(saved) = load_layouts().remove(&topology(&all)) else { return };
    let mut staged = false;
    for m in all.iter().filter(|m| !m.primary && looks_virtual(m)) {
        let Some(&(x, y)) = saved.get(&m.device_path.to_lowercase()) else { continue };
        if (m.rect.left, m.rect.top) == (x, y) {
            continue;
        }
        unsafe {
            let name = wide(&m.device_name);
            let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            dm.Anonymous1.Anonymous2.dmPosition = windows::Win32::Foundation::POINTL { x, y };
            dm.dmFields = DM_POSITION;
            let r = ChangeDisplaySettingsExW(PCWSTR(name.as_ptr()), Some(&dm), None, CDS_UPDATEREGISTRY | CDS_NORESET, None);
            if r == DISP_CHANGE_SUCCESSFUL {
                staged = true;
            } else {
                tracing::warn!("moving {} back to ({x}, {y}) failed: {}", m.device_name, r.0);
            }
        }
    }
    if staged {
        // All of them at once: one at a time they could overlap on the way.
        let r = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None) };
        if r == DISP_CHANGE_SUCCESSFUL {
            info!("virtual monitors put back where they were arranged");
        } else {
            tracing::warn!("putting the virtual monitors back in place failed: {}", r.0);
        }
    }
    // The next `track_layout` starts over from what is on the desktop now.
    *LAST_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The mode each claimed virtual monitor is to have: claim key -> (width,
/// height, hz).
static WANTED_MODES: std::sync::Mutex<Vec<(String, (u32, u32, u32))>> = std::sync::Mutex::new(Vec::new());

fn want_mode(key: &str, mode: Option<(u32, u32, u32)>) {
    let mut list = WANTED_MODES.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
    if let Some(mode) = mode {
        list.push((key.to_string(), mode));
    }
}

/// Give every claimed virtual monitor its mode, all in one display change.
/// One at a time does not hold: the driver's monitors look alike to Windows,
/// and applying one's mode puts the others back to their default.
fn apply_wanted_modes() -> Result<()> {
    let wanted = WANTED_MODES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let targets: Vec<(Monitor, (u32, u32, u32))> = attached_virtuals()
        .into_iter()
        .filter_map(|m| {
            let key = claim_key(&m);
            let mode = wanted.iter().find(|(k, _)| k.eq_ignore_ascii_case(&key))?.1;
            Some((m, mode))
        })
        .collect();
    if targets.iter().all(|(m, (w, h, _))| m.size() == (*w, *h)) {
        return Ok(());
    }
    for (m, (w, h, hz)) in &targets {
        stage_mode(&m.device_name, *w, *h, *hz, None)?;
    }
    apply_staged()
}

/// Give the claimed virtual monitors the sizes they are streamed at again,
/// after Windows put one back to its default mode. `false`: not now, a
/// monitor is being attached.
pub fn restore_modes() -> Result<bool> {
    let _guard = match ATTACHING.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return Ok(false),
    };
    apply_wanted_modes()?;
    Ok(true)
}

/// Output sizes that sessions asked for and the driver's monitors do not
/// offer. `driver::configure` can add them.
static MISSING_MODES: std::sync::Mutex<Vec<(u32, u32)>> = std::sync::Mutex::new(Vec::new());

fn note_missing_mode(mode: (u32, u32), missing: bool) {
    let mut list = MISSING_MODES.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|m| *m != mode);
    if missing {
        list.push(mode);
    }
}

/// See `MISSING_MODES`.
pub fn missing_modes() -> Vec<(u32, u32)> {
    MISSING_MODES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What identifies a virtual monitor across display changes: its device
/// path, or the GDI name when Windows reports no path.
fn claim_key(m: &Monitor) -> String {
    if m.device_path.is_empty() { m.device_name.clone() } else { m.device_path.clone() }
}

/// Take a monitor off the desktop (windows on it move to the others).
pub fn detach(device_name: &str) -> Result<()> {
    unsafe {
        let name = wide(device_name);
        let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        dm.dmFields = DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT;
        let r = ChangeDisplaySettingsExW(PCWSTR(name.as_ptr()), Some(&dm), None, CDS_UPDATEREGISTRY | CDS_NORESET, None);
        if r != DISP_CHANGE_SUCCESSFUL {
            bail!("detaching {device_name} failed: {}", r.0);
        }
        let r = ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None);
        if r != DISP_CHANGE_SUCCESSFUL {
            bail!("applying display settings failed: {}", r.0);
        }
        info!("{device_name}: detached from the desktop");
        Ok(())
    }
}

fn target_path_of(p: &DISPLAYCONFIG_PATH_INFO) -> (String, String) {
    unsafe {
        let mut tgt = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        tgt.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
        tgt.header.size = size_of_val(&tgt) as u32;
        tgt.header.adapterId = p.targetInfo.adapterId;
        tgt.header.id = p.targetInfo.id;
        if DisplayConfigGetDeviceInfo(&mut tgt.header) != 0 {
            return (String::new(), String::new());
        }
        (from_wide(&tgt.monitorFriendlyDeviceName), from_wide(&tgt.monitorDevicePath))
    }
}

fn source_name_of(p: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    unsafe {
        let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        src.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        src.header.size = size_of_val(&src) as u32;
        src.header.adapterId = p.sourceInfo.adapterId;
        src.header.id = p.sourceInfo.id;
        (DisplayConfigGetDeviceInfo(&mut src.header) == 0).then(|| from_wide(&src.viewGdiDeviceName))
    }
}

/// Add the virtual monitor to the desktop next to the current monitors.
/// Tries, in order: an explicit configuration (the current active paths plus
/// the virtual one on a free source, which also undoes a duplicate/clone),
/// the legacy attach (giving its source a size and position), and the
/// "Extend" topology from the database. Failures are logged (`loud`: as
/// warnings); the caller polls for the monitor.
///
/// `want`: the virtual monitor to attach (a device path), else any that is
/// not in `taken`. The monitors in `taken` (other sessions') stay attached.
fn attach_virtual(mode: &OutputMode, loud: bool, want: Option<&str>, taken: &[String]) {
    let report = |what: &str, r: String| {
        if loud {
            tracing::warn!("{what}: {r}");
        } else {
            tracing::debug!("{what}: {r}");
        }
    };
    let (paths, modes) = unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut np, &mut nm).is_err() {
            return;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ALL_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).is_err() {
            return;
        }
        paths.truncate(np as usize);
        modes.truncate(nm as usize);
        (paths, modes)
    };
    let virt = |p: &DISPLAYCONFIG_PATH_INFO| {
        let (f, d) = target_path_of(p);
        looks_virtual_path(&f, &d)
    };
    let same_source = |a: &DISPLAYCONFIG_PATH_INFO, b: &DISPLAYCONFIG_PATH_INFO| {
        a.sourceInfo.adapterId.LowPart == b.sourceInfo.adapterId.LowPart
            && a.sourceInfo.adapterId.HighPart == b.sourceInfo.adapterId.HighPart
            && a.sourceInfo.id == b.sourceInfo.id
    };
    let device_path = |p: &DISPLAYCONFIG_PATH_INFO| target_path_of(p).1;
    // A virtual monitor this call may attach: the wanted one, or a free one.
    let eligible = |p: &DISPLAYCONFIG_PATH_INFO| {
        let path = device_path(p);
        match want {
            Some(w) => path.eq_ignore_ascii_case(w),
            None => !is_claimed(taken, &path),
        }
    };
    // Everything on the desktop stays as it is: the real monitors, other
    // sessions' virtual ones, and virtual displays of other software.
    // All but a virtual monitor this call may take, which is attached anew
    // below (it is there, but duplicating another screen).
    let active: Vec<DISPLAYCONFIG_PATH_INFO> = paths
        .iter()
        .filter(|p| p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0 && !(virt(p) && eligible(p)))
        .copied()
        .collect();
    let free = paths
        .iter()
        .find(|p| {
            p.targetInfo.targetAvailable.as_bool() && virt(p) && eligible(p) && !active.iter().any(|a| same_source(a, p))
        })
        .copied();
    // Duplicate mode: the virtual monitor shares another monitor's source and
    // Windows lists no other path for it. Move it to a free source of the same
    // adapter, which turns "duplicate" into "extend".
    let cloned = || {
        let p = *paths.iter().find(|p| p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0 && virt(p) && eligible(p))?;
        let used: Vec<u32> = active
            .iter()
            .filter(|a| a.sourceInfo.adapterId.LowPart == p.sourceInfo.adapterId.LowPart
                && a.sourceInfo.adapterId.HighPart == p.sourceInfo.adapterId.HighPart)
            .map(|a| a.sourceInfo.id)
            .collect();
        let mut ids: Vec<u32> = paths
            .iter()
            .filter(|q| q.sourceInfo.adapterId.LowPart == p.sourceInfo.adapterId.LowPart
                && q.sourceInfo.adapterId.HighPart == p.sourceInfo.adapterId.HighPart)
            .map(|q| q.sourceInfo.id)
            .filter(|id| !used.contains(id))
            .collect();
        ids.sort_unstable();
        let mut q = p;
        q.sourceInfo.id = *ids.first()?;
        info!(
            "the virtual monitor is duplicated with another screen (a Windows \"Mirror\" setting); \
             switching it to extend. To mirror a screen on the device, choose it under Mirror in the tray menu"
        );
        Some(q)
    };
    let Some(candidate) = free.or_else(cloned) else {
        report("attach", "Windows does not list the virtual monitor as available yet".into());
        return;
    };
    let candidate = &candidate;

    // 1. Explicit configuration.
    let mut v = *candidate;
    v.flags = DISPLAYCONFIG_PATH_ACTIVE;
    v.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    v.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    let mut config = active.clone();
    config.push(v);
    let r = unsafe {
        SetDisplayConfig(
            Some(&config),
            Some(&modes),
            SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | SDC_SAVE_TO_DATABASE,
        )
    };
    if r == 0 {
        info!("virtual monitor attached");
        return;
    }
    report("attach (supplied configuration)", format!("SetDisplayConfig error {r}"));

    // 2. Legacy attach: give the virtual source a size and a position.
    if let Some(gdi) = source_name_of(candidate) {
        let right = monitors().iter().map(|m| m.rect.right).max().unwrap_or(0);
        match set_mode(&gdi, mode.width, mode.height, 0, Some((right, 0))) {
            Ok(()) => return,
            Err(e) => report("attach (ChangeDisplaySettingsEx)", format!("{e:#}")),
        }
    }

    // 3. "Extend" from the topology database.
    let r = unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND) };
    if r != 0 {
        report("attach (extend topology)", format!("SetDisplayConfig error {r}"));
    }
}

/// A virtual display driver's monitor (MTT Virtual Display Driver,
/// parsec-vdd, ...), attached to the desktop for the session: extended
/// (Win+P "Extend"), sized to the receiver's desktop and scaled like it, and
/// taken off the desktop again when the session ends.
pub struct VirtualMonitor {
    /// GDI name of the monitor while it is attached.
    attached: Option<String>,
    /// The virtual monitor this session holds (see `CLAIMED`).
    claim: Option<String>,
    /// Which of the driver's monitors to take when it is free (an index
    /// into `virtual_monitor_paths`).
    screen: Option<usize>,
}

impl VirtualMonitor {
    pub fn new() -> Self {
        Self { attached: None, claim: None, screen: None }
    }

    /// Use the driver's nth monitor when it is free. A device that always
    /// gets the same monitor keeps the place the user gave it in Windows'
    /// display arrangement.
    pub fn on(screen: Option<usize>) -> Self {
        Self { attached: None, claim: None, screen }
    }

    /// This session's virtual monitor if it is on the desktop; without a
    /// claim yet, take its own screen or else one that no other session uses.
    fn find(&mut self) -> Option<Monitor> {
        let attached = attached_virtuals();
        if let Some(key) = &self.claim {
            return attached.into_iter().find(|m| claim_key(m).eq_ignore_ascii_case(key));
        }
        let mut list = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
        let own = self.screen.and_then(|n| virtual_monitor_paths().into_iter().nth(n)).filter(|p| !is_claimed(&list, p));
        if let Some(path) = own {
            // Claimed even while detached: `ensure` then attaches this one.
            list.push(path.clone());
            self.claim = Some(path.clone());
            return attached.into_iter().find(|m| claim_key(m).eq_ignore_ascii_case(&path));
        }
        let m = attached.into_iter().find(|m| !is_claimed(&list, &claim_key(m)))?;
        list.push(claim_key(&m));
        self.claim = Some(claim_key(&m));
        Some(m)
    }

    fn unclaim(&mut self) {
        if let Some(key) = self.claim.take() {
            want_mode(&key, None);
            CLAIMED.lock().unwrap_or_else(|e| e.into_inner()).retain(|c| !c.eq_ignore_ascii_case(&key));
        }
    }
}

impl Drop for VirtualMonitor {
    fn drop(&mut self) {
        self.unclaim();
    }
}

impl DisplayBackend for VirtualMonitor {
    fn ensure(&mut self, mode: &OutputMode) -> Result<Monitor> {
        let _one_at_a_time = ATTACHING.lock().unwrap_or_else(|e| e.into_inner());
        let mut fresh = false;
        let m = match self.find() {
            Some(m) => m,
            None => {
                fresh = true;
                let mine = self.claim.clone();
                let others: Vec<String> =
                    claimed().into_iter().filter(|c| !mine.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(c))).collect();
                if self.claim.is_none() && virtual_monitor_count() <= others.len() {
                    bail!(
                        "all {} virtual monitor(s) are in use by other devices; add screens to the virtual \
                         display driver (`opendisplay-win set-monitors <count>`)",
                        others.len()
                    );
                }
                // Right after a driver (re)install the monitor can take a few
                // seconds to become available: keep trying.
                info!("attaching the virtual monitor");
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
                let mut round = 0;
                loop {
                    attach_virtual(mode, round == 0, self.claim.as_deref(), &others);
                    round += 1;
                    let settle = std::time::Instant::now() + std::time::Duration::from_secs(2);
                    let found = loop {
                        if let Some(m) = self.find() {
                            break Some(m);
                        }
                        if std::time::Instant::now() > settle {
                            break None;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    };
                    if let Some(m) = found {
                        break m;
                    }
                    if std::time::Instant::now() > deadline {
                        bail!(
                            "the virtual monitor did not join the desktop within 15 s. Try Win+P > Extend, \
                             then check Settings > Display; `opendisplay-win monitors` lists what Windows sees"
                        );
                    }
                }
            }
        };
        self.attached = Some(m.device_name.clone());
        let Some((w, h)) = best_mode(&modes(&m.device_name), mode.width, mode.height) else {
            bail!("{} reports no modes", m.device_name);
        };
        note_missing_mode((mode.width, mode.height), (w, h) != (mode.width, mode.height));
        if (w, h) != (mode.width, mode.height) {
            tracing::warn!(
                "{} has no {}x{} mode; using {w}x{h}. Add <resolution> {}x{} to C:\\VirtualDisplayDriver\\vdd_settings.xml for a pixel-exact desktop",
                m.device_name, mode.width, mode.height, mode.width, mode.height
            );
        }
        want_mode(&claim_key(&m), Some((w, h, mode.hz)));
        apply_wanted_modes()?;
        if fresh {
            // Windows put it to the right of everything: back where it was.
            std::thread::sleep(std::time::Duration::from_millis(200));
            restore_layout();
        }
        // After the move: Windows picks a scaling of its own for a moved monitor.
        if let Err(e) = set_scaling(&m.device_name, (mode.scale * 100.0).round() as u32) {
            tracing::warn!("{e:#}");
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        let find = || monitors().into_iter().find(|x| x.device_name == m.device_name);
        let mut found = find().context("the virtual monitor went away")?;
        if found.size() != (w, h) {
            // Another display change came in between (a second virtual
            // monitor joining puts this one back to its default mode).
            apply_wanted_modes()?;
            std::thread::sleep(std::time::Duration::from_millis(300));
            found = find().context("the virtual monitor went away")?;
        }
        Ok(found)
    }
    fn release(&mut self) {
        if let Some(name) = self.attached.take() {
            let _one_at_a_time = ATTACHING.lock().unwrap_or_else(|e| e.into_inner());
            // Its GDI name can change while other monitors come and go.
            let name = match self.claim {
                Some(_) => self.find().map_or(name, |m| m.device_name),
                None => name,
            };
            if let Err(e) = detach(&name) {
                tracing::warn!("{e:#}");
            }
        }
        self.unclaim();
    }
    fn name(&self) -> &'static str {
        "virtual monitor (extended desktop)"
    }
    fn follows_plan(&self) -> bool {
        false
    }
}

/// `--display auto`: the virtual monitor whenever its driver is installed,
/// decided per connection; mirror the primary monitor when there is none or
/// it cannot be brought up (then retried on the next connection).
pub struct AutoDisplay {
    virt: VirtualMonitor,
    mirror: ExistingMonitor,
    driver_installed: fn() -> bool,
    using_virtual: bool,
}

impl AutoDisplay {
    /// `screen`: see `VirtualMonitor::on`.
    pub fn new(driver_installed: fn() -> bool, screen: Option<usize>) -> Self {
        Self {
            virt: VirtualMonitor::on(screen),
            mirror: ExistingMonitor::new(None, false),
            driver_installed,
            using_virtual: false,
        }
    }
}

impl DisplayBackend for AutoDisplay {
    fn ensure(&mut self, mode: &OutputMode) -> Result<Monitor> {
        if (self.driver_installed)() || virtual_monitor_connected() {
            match self.virt.ensure(mode) {
                Ok(m) => {
                    self.using_virtual = true;
                    return Ok(m);
                }
                Err(e) => {
                    tracing::warn!("virtual monitor unavailable ({e:#}); mirroring the primary monitor this time");
                    if !virtual_monitor_connected() {
                        tracing::warn!(
                            "the virtual display driver is installed but provides no monitor; run \
                             `Install virtual display.cmd` (opendisplay-win install-driver) again to \
                             repair its settings and restart it"
                        );
                    }
                }
            }
        } else {
            tracing::warn!(
                "no virtual display driver installed; mirroring the primary monitor. \
                 Run `opendisplay-win install-driver` to use the device as a second screen"
            );
        }
        self.using_virtual = false;
        self.mirror.ensure(mode)
    }
    fn release(&mut self) {
        self.virt.release();
        self.mirror.release();
    }
    fn name(&self) -> &'static str {
        "virtual monitor when available, else mirror"
    }
    fn follows_plan(&self) -> bool {
        false
    }
}

/// Something that provides the monitor to stream.
pub trait DisplayBackend: Send {
    /// Make sure a monitor for `mode` exists and return it. Called on every
    /// (debounced) plan change; must be cheap when nothing changed.
    fn ensure(&mut self, mode: &OutputMode) -> Result<Monitor>;
    /// Remove whatever was created (session over, or exit).
    fn release(&mut self);
    fn name(&self) -> &'static str;
    /// Whether the stream raster follows `mode` (a virtual monitor) or the
    /// monitor's own size (an existing monitor).
    fn follows_plan(&self) -> bool;
}

/// Heuristic: monitors created by virtual display drivers (IddCx samples,
/// MTT Virtual Display Driver, parsec-vdd, ...) rather than real panels.
pub fn looks_virtual(m: &Monitor) -> bool {
    looks_virtual_path(&m.friendly, &m.device_path)
}

fn looks_virtual_path(friendly: &str, device_path: &str) -> bool {
    let hay = format!("{friendly} {device_path}").to_lowercase();
    ["virtual", "vdd", "mtt1337", "idd", "parsec", "psccdd"].iter().any(|k| hay.contains(k))
}

/// Stream an existing monitor. With `resize`, switch it to the planned
/// desktop size first (the way to use a virtual display driver's monitor as
/// an extended display) and put the original mode back on release.
pub struct ExistingMonitor {
    pub device_name: Option<String>,
    /// Pick the monitor by its device interface path instead (it survives
    /// the `\\.\DISPLAYn` numbers changing); falls back to the primary one.
    device_path: Option<String>,
    pub resize: bool,
    original: Option<(String, u32, u32)>,
}

impl ExistingMonitor {
    pub fn new(device_name: Option<String>, resize: bool) -> Self {
        Self { device_name, device_path: None, resize, original: None }
    }

    pub fn by_path(device_path: String) -> Self {
        Self { device_name: None, device_path: Some(device_path), resize: false, original: None }
    }

    fn find(&self) -> Result<Monitor> {
        let all = monitors();
        if let Some(path) = &self.device_path {
            if let Some(m) = all.iter().find(|m| m.device_path.eq_ignore_ascii_case(path)) {
                return Ok(m.clone());
            }
            tracing::warn!("the chosen screen is not connected; mirroring the main screen instead");
            return all.into_iter().find(|m| m.primary).context("no primary monitor");
        }
        match &self.device_name {
            Some(n) => all
                .into_iter()
                .find(|m| m.device_name.eq_ignore_ascii_case(n))
                .with_context(|| format!("no monitor {n}")),
            None => all.into_iter().find(|m| m.primary).context("no primary monitor"),
        }
    }
}

/// The supported mode closest to `w`x`h`: exact if offered, else the largest
/// mode with the same orientation that fits inside it, else the largest.
fn best_mode(modes: &[(u32, u32, u32)], w: u32, h: u32) -> Option<(u32, u32)> {
    if modes.iter().any(|&(mw, mh, _)| (mw, mh) == (w, h)) {
        return Some((w, h));
    }
    let landscape = w >= h;
    modes
        .iter()
        .filter(|&&(mw, mh, _)| (mw >= mh) == landscape)
        .map(|&(mw, mh, _)| (mw, mh))
        .max_by_key(|&(mw, mh)| {
            let fits = mw <= w && mh <= h;
            let aspect_err = ((mw as f64 / mh as f64) - (w as f64 / h as f64)).abs();
            (fits, -(aspect_err * 1000.0) as i64, mw as u64 * mh as u64)
        })
}

impl DisplayBackend for ExistingMonitor {
    fn ensure(&mut self, mode: &OutputMode) -> Result<Monitor> {
        let m = self.find()?;
        if !self.resize {
            return Ok(m);
        }
        let Some((w, h)) = best_mode(&modes(&m.device_name), mode.width, mode.height) else {
            return Ok(m);
        };
        if m.size() != (w, h) {
            if self.original.is_none() {
                let (ow, oh) = m.size();
                self.original = Some((m.device_name.clone(), ow, oh));
            }
            if (w, h) != (mode.width, mode.height) {
                tracing::warn!(
                    "{} has no {}x{} mode; using {w}x{h} (add the mode to the virtual display driver's settings for a pixel-exact desktop)",
                    m.device_name, mode.width, mode.height
                );
            }
            set_mode(&m.device_name, w, h, mode.hz, None)?;
            std::thread::sleep(std::time::Duration::from_millis(500));
            return self.find();
        }
        Ok(m)
    }
    fn release(&mut self) {
        if let Some((name, w, h)) = self.original.take() {
            if let Err(e) = set_mode(&name, w, h, 0, None) {
                tracing::warn!("restoring {name}: {e:#}");
            }
        }
    }
    fn name(&self) -> &'static str {
        if self.resize { "monitor resized to the receiver" } else { "existing monitor (mirror)" }
    }
    fn follows_plan(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{ExistingMonitor, best_mode, monitors};

    #[test]
    fn mirror_by_path_picks_that_screen_or_falls_back_to_primary() {
        let all = monitors();
        if all.is_empty() {
            return; // no desktop (service session)
        }
        for m in all.iter().filter(|m| !m.device_path.is_empty()) {
            let found = ExistingMonitor::by_path(m.device_path.to_uppercase()).find().unwrap();
            assert_eq!(found.device_name, m.device_name);
        }
        let fallback = ExistingMonitor::by_path(r"\\?\DISPLAY#NOPE#1".into()).find().unwrap();
        assert!(fallback.primary);
    }

    #[test]
    fn picks_exact_then_same_aspect_that_fits() {
        let modes = [(1920, 1080, 60), (1600, 1200, 60), (2224, 1668, 60), (1024, 768, 60)];
        assert_eq!(best_mode(&modes, 2224, 1668), Some((2224, 1668)));
        assert_eq!(best_mode(&modes[..2], 2224, 1668), Some((1600, 1200)));
        assert_eq!(best_mode(&[(1920, 1080, 60), (1080, 1920, 60)], 1668, 2224), Some((1080, 1920)));
    }
}
