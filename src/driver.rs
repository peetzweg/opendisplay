//! Install/remove the bundled virtual display driver (MTT Virtual Display
//! Driver, MIT, SignPath-signed) without devcon: create the root-enumerated
//! `Root\MttVDD` device and bind the INF to it, as `devcon install` does.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{IsUserAnAdmin, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{GUID, PCWSTR};

pub const HARDWARE_ID: &str = r"Root\MttVDD";
/// The driver reads `vdd_settings.xml` (modes, monitor count) from here.
pub const INSTALL_DIR: &str = r"C:\VirtualDisplayDriver";
const FILES: [&str; 4] = ["MttVDD.inf", "MttVDD.dll", "mttvdd.cat", "vdd_settings.xml"];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `driver\` next to the executable.
fn bundled_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().context("no exe directory")?.join("driver");
    if !dir.join("MttVDD.inf").exists() {
        bail!("{} not found; keep the `driver` folder next to opendisplay-win.exe", dir.display());
    }
    Ok(dir)
}

/// Device instances whose hardware ids include `Root\MttVDD`, present or not.
fn for_each_device(mut f: impl FnMut(HDEVINFO, &SP_DEVINFO_DATA)) -> Result<usize> {
    unsafe {
        let set = SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_ALLCLASSES)?;
        let mut found = 0;
        for i in 0.. {
            let mut did = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInfo(set, i, &mut did).is_err() {
                break;
            }
            let mut buf = [0u8; 1024];
            if SetupDiGetDeviceRegistryPropertyW(set, &did, SPDRP_HARDWAREID, None, Some(&mut buf), None).is_err() {
                continue;
            }
            let ids: Vec<u16> = buf.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let ids = String::from_utf16_lossy(&ids);
            if ids.split('\0').any(|id| id.eq_ignore_ascii_case(HARDWARE_ID)) {
                found += 1;
                f(set, &did);
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
        Ok(found)
    }
}

pub fn installed() -> bool {
    for_each_device(|_, _| {}).unwrap_or(0) > 0
}

fn is_admin() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

/// Re-run this executable elevated with `args` (UAC prompt) and wait for it.
fn run_elevated(args: &str) -> Result<u32> {
    let exe = wide(&std::env::current_exe()?.to_string_lossy());
    let verb = wide("runas");
    let params = wide(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).context("administrator rights were not granted")?;
        let mut code = 1u32;
        if !info.hProcess.is_invalid() {
            WaitForSingleObject(info.hProcess, INFINITE);
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
        }
        Ok(code)
    }
}

fn copy_files(from: &Path) -> Result<PathBuf> {
    let to = PathBuf::from(INSTALL_DIR);
    std::fs::create_dir_all(&to).with_context(|| format!("creating {INSTALL_DIR}"))?;
    for f in FILES {
        let dst = to.join(f);
        if f != "vdd_settings.xml" {
            std::fs::copy(from.join(f), &dst).with_context(|| format!("copying {f}"))?;
            continue;
        }
        // The bundled settings are known to work (the driver creates no
        // monitor with too many modes); keep a differing old file as .bak.
        let bundled = std::fs::read_to_string(from.join(f)).with_context(|| format!("reading {f}"))?;
        // Keep the resolutions that were added. One monitor per device (see
        // `one_device_each`); the number of devices stays as it is.
        let added = installed_settings().map(|s| resolutions_in(&s)).unwrap_or_default();
        let new = with_resolutions(&with_monitor_count(&with_render_gpu(&bundled), 1), &added);
        if dst.exists() {
            let old = std::fs::read(&dst).unwrap_or_default();
            if old != new.as_bytes() {
                let bak = to.join("vdd_settings.xml.bak");
                let _ = std::fs::write(&bak, old);
                println!("replaced vdd_settings.xml (previous one saved as {})", bak.display());
            }
        }
        std::fs::write(&dst, new).with_context(|| format!("writing {f}"))?;
    }
    Ok(to.join("MttVDD.inf"))
}

/// Point the driver at the integrated GPU on a multi-GPU PC. With
/// `default` it renders on the GPU with the most video memory (the discrete
/// one), which keeps that GPU awake and costs battery while streaming.
fn with_render_gpu(settings: &str) -> String {
    let Some((name, _)) = crate::capture::power_saving_adapter() else {
        return settings.to_string();
    };
    println!("virtual monitor renders on: {name}");
    let escaped = name.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    settings.replace(
        "<friendlyname>default</friendlyname>",
        &format!("<friendlyname>{escaped}</friendlyname>"),
    )
}

/// The most virtual monitors `set-monitors` configures: one per device.
pub const MAX_MONITORS: u32 = 4;

/// The `<count>` value inside `<monitors>` of a `vdd_settings.xml`.
fn count_range(settings: &str) -> Option<std::ops::Range<usize>> {
    let block = settings.find("<monitors>")?;
    let start = block + settings[block..].find("<count>")? + "<count>".len();
    let end = start + settings[start..].find("</count>")?;
    Some(start..end)
}

fn count_in(settings: &str) -> Option<u32> {
    settings[count_range(settings)?].trim().parse().ok()
}

fn with_monitor_count(settings: &str, count: u32) -> String {
    match count_range(settings) {
        Some(r) => format!("{}{count}{}", &settings[..r.start], &settings[r.end..]),
        None => settings.to_string(),
    }
}

/// The `<resolution>` entries (width, height) of a `vdd_settings.xml`.
fn resolutions_in(settings: &str) -> Vec<(u32, u32)> {
    let field = |block: &str, tag: &str| -> Option<u32> {
        let start = block.find(&format!("<{tag}>"))? + tag.len() + 2;
        let end = start + block[start..].find(&format!("</{tag}>"))?;
        block[start..end].trim().parse().ok()
    };
    settings
        .split("<resolution>")
        .skip(1)
        .filter_map(|block| Some((field(block, "width")?, field(block, "height")?)))
        .collect()
}

/// The most modes a settings file may list: with more (about 85) the driver
/// creates no monitor at all.
const MAX_MODES: usize = 80;

/// `settings` with the missing ones of `modes` added (at 60 Hz).
fn with_resolutions(settings: &str, modes: &[(u32, u32)]) -> String {
    let Some(end) = settings.find("</resolutions>") else { return settings.to_string() };
    // Before the closing tag's own line.
    let at = settings[..end].rfind('\n').map_or(end, |i| i + 1);
    let mut have = resolutions_in(settings);
    let mut added = String::new();
    for &(w, h) in modes {
        if have.contains(&(w, h)) || have.len() >= MAX_MODES {
            continue;
        }
        have.push((w, h));
        added.push_str(&format!(
            "        <resolution>\n            <width>{w}</width>\n            <height>{h}</height>\n            \
             <refresh_rate>60</refresh_rate>\n        </resolution>\n"
        ));
    }
    format!("{}{added}{}", &settings[..at], &settings[at..])
}

fn installed_settings() -> Option<String> {
    std::fs::read_to_string(Path::new(INSTALL_DIR).join("vdd_settings.xml")).ok()
}

/// How many `Root\MttVDD` devices there are.
fn device_count() -> u32 {
    for_each_device(|_, _| {}).unwrap_or(0) as u32
}

/// How many monitors each device provides, by the installed settings.
fn monitors_per_device() -> u32 {
    installed_settings().and_then(|s| count_in(&s)).unwrap_or(1).max(1)
}

/// How many monitors the installed driver is set up to provide.
pub fn monitor_count() -> u32 {
    (device_count().max(1) * monitors_per_device()).clamp(1, MAX_MONITORS)
}

/// Whether at least `count` monitors are there, each on its own device.
pub fn monitors_ready(count: u32) -> bool {
    device_count() >= count && monitors_per_device() == 1
}

/// Whether there are `count` monitors, each on a device of its own.
///
/// Two monitors on one device are composed a few times a second as soon as
/// both change, with or without a capture running (Virtual Display Driver
/// issues #140, #319, #449; measured here at 7 fps against 56 for one).
/// With one device per monitor, each reading `<count>1</count>` from the
/// shared settings, they do not get in each other's way.
fn one_device_each(count: u32) -> bool {
    device_count() == count && monitors_per_device() == 1
}

/// Whether the installed driver's monitors offer all of `modes`.
pub fn has_modes(modes: &[(u32, u32)]) -> bool {
    let have = installed_settings().map(|s| resolutions_in(&s)).unwrap_or_default();
    modes.iter().all(|m| have.contains(m))
}

fn configure_elevated(monitors: Option<u32>, modes: &[(u32, u32)]) -> Result<()> {
    let path = Path::new(INSTALL_DIR).join("vdd_settings.xml");
    let old = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let mut new = old.clone();
    if monitors.is_some() {
        if count_range(&old).is_none() {
            bail!("{} has no <monitors><count>; run install-driver again", path.display());
        }
        // One monitor per device: see `one_device_each`.
        new = with_monitor_count(&new, 1);
    }
    new = with_resolutions(&new, modes);
    let mut changed = new != old;
    if changed {
        std::fs::write(&path, new).with_context(|| format!("writing {}", path.display()))?;
    }
    if let Some(count) = monitors {
        let have = device_count();
        if have < count {
            let inf = wide(&Path::new(INSTALL_DIR).join("MttVDD.inf").to_string_lossy());
            for _ in have..count {
                create_device(&inf)?;
            }
            bind_driver(&inf)?;
            changed = true;
        } else if have > count {
            let mut seen = 0;
            for_each_device(|set, did| unsafe {
                seen += 1;
                if seen > count {
                    if let Err(e) = SetupDiCallClassInstaller(DIF_REMOVE, set, Some(did)) {
                        println!("removing a device failed: {e}");
                    }
                }
            })?;
            changed = true;
        }
    }
    if changed {
        // The driver reads its settings when a device starts.
        restart_devices();
        println!("virtual display driver settings updated");
    }
    Ok(())
}

/// Change what the installed driver provides: how many monitors (one per
/// device connected at the same time), and resolutions its monitors must
/// offer besides the ones they have. Asks for admin rights; the virtual
/// screens blink while the driver restarts.
pub fn configure(monitors: Option<u32>, modes: &[(u32, u32)]) -> Result<()> {
    let monitors = monitors.map(|n| n.clamp(1, MAX_MONITORS));
    if !installed() {
        bail!("the virtual display driver is not installed; run install-driver first");
    }
    let done = || monitors.is_none_or(one_device_each) && has_modes(modes);
    if done() {
        return Ok(());
    }
    let mut args = String::from("configure-driver");
    if let Some(n) = monitors {
        args.push_str(&format!(" --monitors {n}"));
    }
    if !modes.is_empty() {
        let list: Vec<String> = modes.iter().map(|(w, h)| format!("{w}x{h}")).collect();
        args.push_str(&format!(" --modes {}", list.join(",")));
    }
    let owned: Vec<(u32, u32)> = modes.to_vec();
    elevate_or(&args, move || configure_elevated(monitors, &owned))?;
    if !done() {
        bail!("the virtual display driver's settings were not changed");
    }
    Ok(())
}

/// Set how many monitors the driver provides (see `configure`).
pub fn set_monitor_count(count: u32) -> Result<()> {
    configure(Some(count), &[])
}

/// Create one more root-enumerated `Root\MttVDD` device (as `devcon install`
/// does); `bind_driver` then gives it the driver.
fn create_device(inf: &[u16]) -> Result<()> {
    unsafe {
        let mut guid = GUID::zeroed();
        let mut class = [0u16; 64];
        SetupDiGetINFClassW(PCWSTR(inf.as_ptr()), &mut guid, &mut class, None).context("reading the INF class")?;
        let set = SetupDiCreateDeviceInfoList(Some(&guid), None)?;
        let mut did = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        let r = (|| -> Result<()> {
            SetupDiCreateDeviceInfoW(set, PCWSTR(class.as_ptr()), &guid, PCWSTR::null(), None, DICD_GENERATE_ID, Some(&mut did))?;
            // REG_MULTI_SZ: the id, then an empty string.
            let ids: Vec<u8> = HARDWARE_ID
                .encode_utf16()
                .chain([0, 0])
                .flat_map(|c| c.to_le_bytes())
                .collect();
            SetupDiSetDeviceRegistryPropertyW(set, &mut did, SPDRP_HARDWAREID, Some(&ids))?;
            SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set, Some(&did)).context("registering the device")?;
            Ok(())
        })();
        let _ = SetupDiDestroyDeviceInfoList(set);
        r?;
        println!("created device {HARDWARE_ID}");
        Ok(())
    }
}

/// Install the driver of `inf` on every `Root\MttVDD` device. Returns
/// whether Windows wants a restart.
fn bind_driver(inf: &[u16]) -> Result<bool> {
    let hwid = wide(HARDWARE_ID);
    let mut reboot = windows::core::BOOL(0);
    unsafe {
        UpdateDriverForPlugAndPlayDevicesW(
            None::<HWND>,
            PCWSTR(hwid.as_ptr()),
            PCWSTR(inf.as_ptr()),
            INSTALLFLAG_FORCE,
            Some(&mut reboot),
        )
        .context("installing the driver (was the driver installation prompt declined?)")?;
    }
    Ok(reboot.as_bool())
}

fn install_elevated() -> Result<()> {
    let inf = copy_files(&bundled_dir()?)?;
    let inf_w = wide(&inf.to_string_lossy());
    if !installed() {
        create_device(&inf_w)?;
    }
    let reboot = bind_driver(&inf_w)?;
    // Restart the devices so they read the new settings (and recover from a
    // failed state such as Code 43).
    restart_devices();
    println!("virtual display driver installed{}", if reboot { "; restart Windows to finish" } else { "" });
    Ok(())
}

/// DIF_PROPERTYCHANGE / DICS_PROPCHANGE: stop and start each device.
fn restart_devices() {
    let _ = for_each_device(|set, did| unsafe {
        let params = SP_PROPCHANGE_PARAMS {
            ClassInstallHeader: SP_CLASSINSTALL_HEADER {
                cbSize: size_of::<SP_CLASSINSTALL_HEADER>() as u32,
                InstallFunction: DIF_PROPERTYCHANGE,
            },
            StateChange: DICS_PROPCHANGE,
            Scope: DICS_FLAG_CONFIGSPECIFIC,
            HwProfile: 0,
        };
        let r = SetupDiSetClassInstallParamsW(
            set,
            Some(did),
            Some(&params.ClassInstallHeader),
            size_of::<SP_PROPCHANGE_PARAMS>() as u32,
        )
        .and_then(|()| SetupDiCallClassInstaller(DIF_PROPERTYCHANGE, set, Some(did)));
        match r {
            Ok(()) => println!("restarted the virtual display device"),
            Err(e) => println!("restarting the virtual display device failed: {e}"),
        }
    });
}

fn uninstall_elevated() -> Result<()> {
    let removed = for_each_device(|set, did| unsafe {
        if let Err(e) = SetupDiCallClassInstaller(DIF_REMOVE, set, Some(did)) {
            println!("removing a device failed: {e}");
        }
    })?;
    println!("removed {removed} device(s)");
    let inf = Path::new(INSTALL_DIR).join("MttVDD.inf");
    if inf.exists() {
        let w = wide(&inf.to_string_lossy());
        match unsafe { DiUninstallDriverW(None, PCWSTR(w.as_ptr()), DIUNINSTALLDRIVER_FLAGS(0), None) } {
            Ok(()) => println!("removed the driver package"),
            Err(e) => println!("removing the driver package: {e}"),
        }
    }
    Ok(())
}

fn elevate_or(args: &str, f: impl FnOnce() -> Result<()>) -> Result<()> {
    if is_admin() {
        let r = f();
        if let Err(e) = &r {
            // The elevated window closes on exit: keep the error readable.
            eprintln!("error: {e:#}");
            pause();
        }
        return r;
    }
    println!("asking for administrator rights...");
    let code = run_elevated(args)?;
    if code != 0 {
        bail!("the elevated installer failed (exit code {code})");
    }
    Ok(())
}

pub fn install() -> Result<()> {
    elevate_or("install-driver", install_elevated)?;
    if installed() {
        println!("Virtual display driver is installed. Start opendisplay-win.exe to use the device as a second screen.");
        Ok(())
    } else {
        bail!("the virtual display device was not created")
    }
}

pub fn uninstall() -> Result<()> {
    elevate_or("uninstall-driver", uninstall_elevated)?;
    if installed() {
        bail!("the virtual display device is still present")
    }
    println!("Virtual display driver removed.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str = "<vdd_settings>\n  <monitors>\n    <count>1</count>\n  </monitors>\n  <other><count>9</count></other>\n</vdd_settings>";

    #[test]
    fn monitor_count_is_read_and_replaced() {
        assert_eq!(count_in(SETTINGS), Some(1));
        let two = with_monitor_count(SETTINGS, 2);
        assert_eq!(count_in(&two), Some(2));
        // Only the count inside <monitors> changes.
        assert!(two.contains("<other><count>9</count></other>"));
        assert_eq!(two.len(), SETTINGS.len());
    }

    #[test]
    fn settings_without_a_count_are_left_alone() {
        assert_eq!(count_in("<vdd_settings/>"), None);
        assert_eq!(with_monitor_count("<vdd_settings/>", 3), "<vdd_settings/>");
    }

    #[test]
    fn resolutions_are_read_and_added_once() {
        let s = "<vdd_settings>\n    <resolutions>\n        <resolution>\n            <width>2048</width>\n            <height>1536</height>\n            <refresh_rate>60</refresh_rate>\n        </resolution>\n    </resolutions>\n</vdd_settings>";
        assert_eq!(resolutions_in(s), vec![(2048, 1536)]);
        let more = with_resolutions(s, &[(2048, 1536), (1024, 768), (1024, 768)]);
        assert_eq!(resolutions_in(&more), vec![(2048, 1536), (1024, 768)]);
        assert!(more.ends_with("    </resolutions>\n</vdd_settings>"));
        assert_eq!(with_resolutions(&more, &[(1024, 768)]), more);
    }
}

pub fn pause() {
    use std::io::{BufRead, Write};
    print!("Press Enter to close...");
    let _ = std::io::stdout().flush();
    let _ = std::io::stdin().lock().lines().next();
}
