//! The display that gets streamed: an existing monitor, or a virtual monitor
//! created for the receiver (sized from its `hello`, §6.7).

use anyhow::{Context, Result, bail};
use tracing::info;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{LPARAM, LUID, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::{BOOL, PCWSTR};

use crate::desktop::OutputMode;
use crate::layout;
pub use crate::monitor::{DisplayBackend, Monitor, Rect, Source, looks_virtual};
use crate::monitor::{Screens, best_mode, is_ours, pick};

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
        if let Err(e) = QueryDisplayConfig(
            QDC_ALL_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            None,
        )
        .ok()
        {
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
        if QueryDisplayConfig(
            flags,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            None,
        )
        .is_err()
        {
            return out;
        }
        for p in &paths[..np as usize] {
            if !p.targetInfo.targetAvailable.as_bool() {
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
                    rect: {
                        let r = mi.monitorInfo.rcMonitor;
                        Rect {
                            left: r.left,
                            top: r.top,
                            right: r.right,
                            bottom: r.bottom,
                        }
                    },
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
        if let Some(p) = paths
            .iter()
            .find(|p| p.gdi.eq_ignore_ascii_case(&m.device_name))
        {
            m.friendly = p.friendly.clone();
            m.device_path = p.device_path.clone();
        }
    }
    list.sort_by_key(|m| m.device_name.clone());
    list
}

/// Select a mode on `device_name`, with `position` also its place on the
/// desktop.
pub fn set_mode(
    device_name: &str,
    w: u32,
    h: u32,
    hz: u32,
    position: Option<(i32, i32)>,
) -> Result<()> {
    stage_mode(device_name, w, h, hz, position)?;
    apply_staged()?;
    info!("{device_name}: mode {w}x{h}@{hz}");
    Ok(())
}

/// Select modes on several monitors in one change of the display
/// configuration: (name, (width, height, hz)). Each also gets the place
/// the user gave it among the monitors now on the desktop (`layout`), if
/// they gave it one at this size.
pub fn set_modes(modes: &[(String, (u32, u32, u32))]) -> Result<()> {
    let all = monitors();
    let topology = layout::topology(all.iter().map(|m| m.device_path.as_str()));
    let saved = layout::load();
    let place = |name: &str, size: (u32, u32)| {
        let m = all
            .iter()
            .find(|m| m.device_name.eq_ignore_ascii_case(name))?;
        saved.place(&topology, &m.device_path, size)
    };
    changed();
    let mut placed = Vec::new();
    for (name, (w, h, hz)) in modes {
        let at = place(name, (*w, *h));
        stage_mode(name, *w, *h, *hz, at)?;
        placed.extend(at.map(|at| (name, at)));
    }
    apply_staged()?;
    for (name, (w, h, hz)) in modes {
        info!("{name}: mode {w}x{h}@{hz}");
    }
    for (name, (x, y)) in placed {
        info!("{name}: back at ({x}, {y}), where it was put");
    }
    Ok(())
}

/// When this app last changed the display configuration.
static CHANGED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Windows rearranges for a moment after a change; what moves meanwhile is
/// not the user's doing.
const SETTLING: std::time::Duration = std::time::Duration::from_secs(6);

fn changed() {
    *CHANGED.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
}

/// Look where the virtual screens are, and remember their places when the
/// user moved them (`layout`). Call it every few seconds while the app runs.
pub fn track_layout() {
    static TRACKER: std::sync::Mutex<Option<layout::Tracker>> = std::sync::Mutex::new(None);
    let all = monitors();
    if all.is_empty() {
        return;
    }
    let topology = layout::topology(all.iter().map(|m| m.device_path.as_str()));
    let places: layout::Places = all
        .iter()
        .filter(|m| !m.primary && is_ours(&m.device_path))
        .map(|m| {
            let (width, height) = m.size();
            let place = layout::Place {
                x: m.rect.left,
                y: m.rect.top,
                width,
                height,
            };
            (m.device_path.to_ascii_lowercase(), place)
        })
        .collect();
    let settling = CHANGED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|t| t.elapsed() < SETTLING);
    let mut tracker = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    let moved = tracker
        .get_or_insert_with(Default::default)
        .observe(&topology, &places, settling);
    if let Some(places) = moved {
        let mut saved = layout::load();
        if saved.keep(&topology, &places) {
            layout::save(&saved);
            info!("the virtual screens were moved; their places are remembered");
        }
    }
}

/// Apply the modes staged with `stage_mode`.
fn apply_staged() -> Result<()> {
    let r = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None) };
    if r != DISP_CHANGE_SUCCESSFUL {
        bail!("applying display settings failed: {}", r.0);
    }
    Ok(())
}

/// Write a mode for `device_name` to the registry without applying it.
fn stage_mode(
    device_name: &str,
    w: u32,
    h: u32,
    hz: u32,
    position: Option<(i32, i32)>,
) -> Result<()> {
    unsafe {
        let name = wide(device_name);
        let mut dm = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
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
            let r2 = ChangeDisplaySettingsExW(
                PCWSTR(name.as_ptr()),
                Some(&dm),
                None,
                CDS_UPDATEREGISTRY | CDS_NORESET,
                None,
            );
            if r2 != DISP_CHANGE_SUCCESSFUL {
                bail!(
                    "ChangeDisplaySettingsEx({device_name}, {w}x{h}) failed: {}",
                    r2.0
                );
            }
        } else if r != DISP_CHANGE_SUCCESSFUL {
            bail!(
                "ChangeDisplaySettingsEx({device_name}, {w}x{h}) failed: {}",
                r.0
            );
        }
        Ok(())
    }
}

/// The refresh rate `device_name` runs at now, if Windows says (it reports
/// 0 or 1 for "hardware default").
pub fn refresh_hz(device_name: &str) -> Option<u32> {
    let name = wide(device_name);
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR(name.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm) };
    (ok.as_bool() && dm.dmDisplayFrequency > 1).then_some(dm.dmDisplayFrequency)
}

/// Supported modes of a display (width, height, hz), for diagnostics.
pub fn modes(device_name: &str) -> Vec<(u32, u32, u32)> {
    let name = wide(device_name);
    let mut out = Vec::new();
    unsafe {
        for i in 0.. {
            let mut dm = DEVMODEW {
                dmSize: size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            if !EnumDisplaySettingsW(
                PCWSTR(name.as_ptr()),
                ENUM_DISPLAY_SETTINGS_MODE(i),
                &mut dm,
            )
            .as_bool()
            {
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
        let want = DPI_STEPS
            .iter()
            .rposition(|&s| s <= percent)
            .unwrap_or(0)
            .min(max);
        let current = DPI_STEPS[(recommended as i32 + get.cur_rel).clamp(0, 11) as usize];
        if DPI_STEPS[want] == current {
            return Ok(current);
        }
        let set = DpiScaleSet {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(-4),
                size: size_of::<DpiScaleSet>() as u32,
                adapterId: path.source.0,
                id: path.source.1,
            },
            rel: want as i32 - recommended as i32,
        };
        if DisplayConfigSetDeviceInfo(&set.header) != 0 {
            bail!("setting the scaling of {device_name} failed");
        }
        info!("{device_name}: scaling {current}% -> {}%", DPI_STEPS[want]);
        Ok(DPI_STEPS[want])
    }
}

/// The device paths of the bundled driver's connected monitors, part of
/// the desktop right now or not.
pub fn virtual_monitors() -> Vec<String> {
    let mut ours: Vec<String> = display_paths(QDC_ALL_PATHS)
        .into_iter()
        .map(|p| p.device_path)
        .filter(|p| is_ours(p))
        .collect();
    ours.sort();
    ours.dedup();
    ours
}

/// Take a monitor off the desktop (windows on it move to the others).
pub fn detach(device_name: &str) -> Result<()> {
    unsafe {
        let name = wide(device_name);
        let mut dm = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        dm.dmFields = DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT;
        let r = ChangeDisplaySettingsExW(
            PCWSTR(name.as_ptr()),
            Some(&dm),
            None,
            CDS_UPDATEREGISTRY | CDS_NORESET,
            None,
        );
        if r != DISP_CHANGE_SUCCESSFUL {
            bail!("detaching {device_name} failed: {}", r.0);
        }
        let mut leaving = LEAVING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(staged) = leaving.as_mut() {
            *staged += 1;
            info!("{device_name}: leaves the desktop with the others");
            return Ok(());
        }
        drop(leaving);
        apply_staged()?;
        info!("{device_name}: detached from the desktop");
        Ok(())
    }
}

/// Take OpenDisplay's own virtual monitors off the desktop: those of the
/// devices it installed, never another app's. For an app that is about to
/// start its sessions and has none yet. A monitor left on the desktop (the
/// app was killed, the driver was reinstalled) is a screen nobody sees,
/// where windows get lost; and a session that finds its monitor there
/// already does not take it off when it ends.
pub fn detach_idle() {
    let idle: Vec<Monitor> = monitors()
        .into_iter()
        .filter(|m| !m.primary && is_ours(&m.device_path))
        .filter(|m| crate::driver::owner_of(&m.device_path).is_some())
        .collect();
    if idle.is_empty() {
        return;
    }
    info!(
        "{} virtual monitor(s) were left on the desktop; taking them off",
        idle.len()
    );
    leave_together(|| {
        for m in &idle {
            if let Err(e) = detach(&m.device_name) {
                tracing::warn!("{e:#}");
            }
        }
    });
}

/// Monitors taken off the desktop while this is `Some` leave together
/// (how many are staged so far), see `leave_together`.
static LEAVING: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);

/// Run `stop`, which ends several sessions, and take their monitors off
/// the desktop in one change. One at a time, Windows moves the windows of
/// the first monitor onto the next one that is still there, and that is
/// where it puts them back when both return: a window comes back on
/// another device than the one it was on.
pub fn leave_together(stop: impl FnOnce()) {
    *LEAVING.lock().unwrap_or_else(|e| e.into_inner()) = Some(0);
    stop();
    let staged = LEAVING.lock().unwrap_or_else(|e| e.into_inner()).take();
    if staged.is_some_and(|n| n > 0) {
        changed();
        match apply_staged() {
            Ok(()) => info!("the virtual monitors left the desktop together"),
            Err(e) => tracing::warn!("{e:#}"),
        }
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
        (
            from_wide(&tgt.monitorFriendlyDeviceName),
            from_wide(&tgt.monitorDevicePath),
        )
    }
}

fn source_name_of(p: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    unsafe {
        let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        src.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        src.header.size = size_of_val(&src) as u32;
        src.header.adapterId = p.sourceInfo.adapterId;
        src.header.id = p.sourceInfo.id;
        (DisplayConfigGetDeviceInfo(&mut src.header) == 0)
            .then(|| from_wide(&src.viewGdiDeviceName))
    }
}

/// Add our virtual monitor (the one at `device_path`) to the desktop next
/// to the current monitors.
/// Tries, in order: an explicit configuration (the current active paths plus
/// the virtual one on a free source, which also undoes a duplicate/clone),
/// then the legacy attach (giving its source a size and position). Never
/// the global "Extend" topology: it also turns on monitors that are not
/// ours. Failures are logged (`loud`: as warnings); the caller polls for
/// the monitor.
fn attach_virtual(device_path: &str, mode: &OutputMode, loud: bool) {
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
        if QueryDisplayConfig(
            QDC_ALL_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            None,
        )
        .is_err()
        {
            return;
        }
        paths.truncate(np as usize);
        modes.truncate(nm as usize);
        (paths, modes)
    };
    // Only our monitor: every other path, virtual or not, stays as it is.
    let virt = |p: &DISPLAYCONFIG_PATH_INFO| target_path_of(p).1.eq_ignore_ascii_case(device_path);
    let same_source = |a: &DISPLAYCONFIG_PATH_INFO, b: &DISPLAYCONFIG_PATH_INFO| {
        a.sourceInfo.adapterId.LowPart == b.sourceInfo.adapterId.LowPart
            && a.sourceInfo.adapterId.HighPart == b.sourceInfo.adapterId.HighPart
            && a.sourceInfo.id == b.sourceInfo.id
    };
    let active: Vec<DISPLAYCONFIG_PATH_INFO> = paths
        .iter()
        .filter(|p| p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0 && !virt(p))
        .copied()
        .collect();
    let free = paths
        .iter()
        .find(|p| {
            p.targetInfo.targetAvailable.as_bool()
                && virt(p)
                && !active.iter().any(|a| same_source(a, p))
        })
        .copied();
    // Duplicate mode: the virtual monitor shares another monitor's source and
    // Windows lists no other path for it. Move it to a free source of the same
    // adapter, which turns "duplicate" into "extend".
    let cloned = || {
        let p = *paths
            .iter()
            .find(|p| p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0 && virt(p))?;
        let used: Vec<u32> = active
            .iter()
            .filter(|a| {
                a.sourceInfo.adapterId.LowPart == p.sourceInfo.adapterId.LowPart
                    && a.sourceInfo.adapterId.HighPart == p.sourceInfo.adapterId.HighPart
            })
            .map(|a| a.sourceInfo.id)
            .collect();
        let mut ids: Vec<u32> = paths
            .iter()
            .filter(|q| {
                q.sourceInfo.adapterId.LowPart == p.sourceInfo.adapterId.LowPart
                    && q.sourceInfo.adapterId.HighPart == p.sourceInfo.adapterId.HighPart
            })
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
        report(
            "attach",
            "Windows does not list the virtual monitor as available yet".into(),
        );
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
    report(
        "attach (supplied configuration)",
        format!("SetDisplayConfig error {r}"),
    );

    // 2. Legacy attach: give the virtual source a size and a position.
    if let Some(gdi) = source_name_of(candidate) {
        let right = monitors().iter().map(|m| m.rect.right).max().unwrap_or(0);
        if let Err(e) = set_mode(&gdi, mode.width, mode.height, 0, Some((right, 0))) {
            report("attach (ChangeDisplaySettingsEx)", format!("{e:#}"));
        }
    }
}

/// The Win32 side of `monitor::VirtualMonitor`.
pub struct Win32;

impl Screens for Win32 {
    fn monitors(&self) -> Vec<Monitor> {
        monitors()
    }
    fn connected(&self) -> Vec<String> {
        virtual_monitors()
    }
    fn attach(&self, device_path: &str, mode: &OutputMode, loud: bool) {
        changed();
        attach_virtual(device_path, mode, loud)
    }
    fn modes(&self, device_name: &str) -> Vec<(u32, u32, u32)> {
        modes(device_name)
    }
    fn set_mode(&self, device_name: &str, w: u32, h: u32, hz: u32) -> Result<()> {
        set_modes(&[(device_name.to_string(), (w, h, hz))])
    }
    fn set_modes(&self, modes: &[(String, (u32, u32, u32))]) -> Result<()> {
        set_modes(modes)
    }
    fn set_scaling(&self, device_name: &str, percent: u32) -> Result<u32> {
        set_scaling(device_name, percent)
    }
    fn detach(&self, device_name: &str) -> Result<()> {
        changed();
        detach(device_name)
    }
    fn owner(&self, device_path: &str) -> Option<String> {
        crate::driver::owner_of(device_path)
    }
    fn gate(&self) -> Result<()> {
        let connected = virtual_monitors();
        let owned = connected.iter().all(|p| self.owner(p).is_some());
        crate::monitor::virtual_gate(crate::driver::EXTEND, connected.len(), owned)
    }
}

pub type VirtualMonitor = crate::monitor::VirtualMonitor<Win32>;

/// A virtual monitor for one of this process's sessions: no two take the
/// same one. `prefer`: see `monitor::VirtualMonitor::sharing`.
pub fn virtual_monitor(prefer: Option<usize>) -> VirtualMonitor {
    static CLAIMS: std::sync::LazyLock<std::sync::Arc<crate::monitor::Claims>> =
        std::sync::LazyLock::new(Default::default);
    VirtualMonitor::sharing(Win32, CLAIMS.clone(), prefer)
}

/// `--display auto`: the virtual monitor whenever it may be used, decided
/// per connection; mirror the primary monitor when it may not or cannot be
/// brought up (then retried on the next connection).
pub struct AutoDisplay {
    virt: VirtualMonitor,
    mirror: ExistingMonitor,
}

impl Default for AutoDisplay {
    fn default() -> Self {
        Self {
            virt: virtual_monitor(None),
            mirror: ExistingMonitor::new(Source::Primary, false),
        }
    }
}

impl DisplayBackend for AutoDisplay {
    fn ensure(&mut self, mode: &OutputMode) -> Result<Monitor> {
        // `ensure` asks the same gate as `--display virtual`.
        match self.virt.ensure(mode) {
            Ok(m) => return Ok(m),
            Err(e) => tracing::warn!("{e:#}; mirroring the primary monitor this time"),
        }
        self.mirror.ensure(mode)
    }
    fn release(&mut self) {
        self.virt.release();
        self.mirror.release();
    }
    fn name(&self) -> &'static str {
        "virtual monitor when available, else mirror"
    }
}

/// Stream an existing monitor. With `resize`, switch it to the planned
/// desktop size first and put the original mode back on release.
pub struct ExistingMonitor {
    source: Source,
    pub resize: bool,
    original: Option<(String, u32, u32)>,
}

impl ExistingMonitor {
    pub fn new(source: Source, resize: bool) -> Self {
        Self {
            source,
            resize,
            original: None,
        }
    }

    fn find(&self) -> Result<Monitor> {
        pick(monitors(), &self.source)
    }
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
                    m.device_name,
                    mode.width,
                    mode.height
                );
            }
            set_mode(&m.device_name, w, h, mode.hz, None)?;
            std::thread::sleep(std::time::Duration::from_millis(500));
            return self.find();
        }
        Ok(m)
    }
    fn release(&mut self) {
        if let Some((name, w, h)) = self.original.take()
            && let Err(e) = set_mode(&name, w, h, 0, None)
        {
            tracing::warn!("restoring {name}: {e:#}");
        }
    }
    fn available(&self) -> Result<()> {
        self.find().map(|_| ())
    }
    fn name(&self) -> &'static str {
        if self.resize {
            "monitor resized to the receiver"
        } else {
            "existing monitor (mirror)"
        }
    }
}
