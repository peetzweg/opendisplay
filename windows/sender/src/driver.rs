//! Install/remove the bundled virtual display driver (MTT Virtual Display
//! Driver, MIT, SignPath-signed) without devcon: create the root-enumerated
//! `Root\MttVDD` device and bind the INF to it, as `devcon install` does.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    IsUserAnAdmin, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{GUID, PCWSTR};

pub const HARDWARE_ID: &str = r"Root\MttVDD";

pub use crate::monitor::{EXTEND, NO_EXTEND_WHY};
/// The driver reads `vdd_settings.xml` (modes, monitor count) from here.
pub const INSTALL_DIR: &str = r"C:\VirtualDisplayDriver";
const FILES: [&str; 3] = ["MttVDD.inf", "MttVDD.dll", "mttvdd.cat"];
const SETTINGS: &str = "vdd_settings.xml";
/// Written into `INSTALL_DIR` by `install-driver`: the version, then the
/// instance id of each device OpenDisplay installed. Other apps install the
/// same driver; a device not listed is theirs and is never changed.
const OWNER_MARKER: &str = "opendisplay.owner";
/// Written next to it: the modes added to this version's table on this PC
/// (`install-driver --modes`), `<width>x<height>` a line, kept by repairs.
const EXTRA_MODES: &str = "opendisplay.modes";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn exe_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(exe.parent().context("no exe directory")?.to_path_buf())
}

/// `driver\` next to the executable.
fn bundled_dir() -> Result<PathBuf> {
    let dir = exe_dir()?.join("driver");
    if !dir.join("MttVDD.inf").exists() {
        bail!(
            "{} not found; keep the `driver` folder next to od-sender.exe",
            dir.display()
        );
    }
    Ok(dir)
}

/// Device instances whose hardware ids include `Root\MttVDD`: those Windows
/// has now (`present`), or also the phantoms of earlier installs.
fn for_each_device(present: bool, mut f: impl FnMut(HDEVINFO, &SP_DEVINFO_DATA)) -> Result<usize> {
    unsafe {
        let flags = if present {
            DIGCF_ALLCLASSES | DIGCF_PRESENT
        } else {
            DIGCF_ALLCLASSES
        };
        let set = SetupDiGetClassDevsW(None, PCWSTR::null(), None, flags)?;
        let mut found = 0;
        for i in 0.. {
            let mut did = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(set, i, &mut did).is_err() {
                break;
            }
            let mut buf = [0u8; 1024];
            if SetupDiGetDeviceRegistryPropertyW(
                set,
                &did,
                SPDRP_HARDWAREID,
                None,
                Some(&mut buf),
                None,
            )
            .is_err()
            {
                continue;
            }
            let ids: Vec<u16> = buf
                .chunks(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let ids = String::from_utf16_lossy(&ids);
            if ids
                .split('\0')
                .any(|id| id.eq_ignore_ascii_case(HARDWARE_ID))
            {
                found += 1;
                f(set, &did);
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
        Ok(found)
    }
}

/// A present device, not just a phantom left by an earlier install.
pub fn installed() -> bool {
    for_each_device(true, |_, _| {}).unwrap_or(0) > 0
}

/// A device's instance id, such as `ROOT\DISPLAY\0000`.
fn instance_id(set: HDEVINFO, did: &SP_DEVINFO_DATA) -> Option<String> {
    let mut buf = [0u16; 256];
    unsafe { SetupDiGetDeviceInstanceIdW(set, did, Some(&mut buf), None).ok()? };
    let end = buf.iter().position(|&c| c == 0)?;
    Some(String::from_utf16_lossy(&buf[..end]))
}

/// The instance ids of the driver's present devices.
fn instances() -> Vec<String> {
    let mut ids = Vec::new();
    let _ = for_each_device(true, |set, did| ids.extend(instance_id(set, did)));
    ids
}

fn marker() -> String {
    std::fs::read_to_string(Path::new(INSTALL_DIR).join(OWNER_MARKER)).unwrap_or_default()
}

/// The present devices OpenDisplay installed (or was handed).
fn ours() -> Vec<String> {
    crate::monitor::owned_instances(&marker(), &instances())
}

/// Whether OpenDisplay installed (or was handed) the driver's device.
pub fn owned() -> bool {
    !ours().is_empty()
}

/// The device a monitor (its device interface path) belongs to, if
/// OpenDisplay installed it: the monitor's parent in the device tree.
pub fn owner_of(monitor_path: &str) -> Option<String> {
    let id = wide(&crate::monitor::monitor_instance(monitor_path)?);
    let mut parent = [0u16; MAX_DEVICE_ID_LEN as usize];
    unsafe {
        let (mut node, mut up) = (0u32, 0u32);
        if CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
            != CR_SUCCESS
            || CM_Get_Parent(&mut up, node, 0) != CR_SUCCESS
            || CM_Get_Device_IDW(up, &mut parent, 0) != CR_SUCCESS
        {
            return None;
        }
    }
    let end = parent.iter().position(|&c| c == 0)?;
    let parent = String::from_utf16_lossy(&parent[..end]);
    ours().into_iter().find(|o| o.eq_ignore_ascii_case(&parent))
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
        ShellExecuteExW(&mut info).map_err(|e| {
            // ERROR_CANCELLED: the UAC prompt was declined.
            if e.code().0 as u32 == 0x8007_04C7 {
                anyhow::anyhow!("administrator rights were not granted")
            } else {
                anyhow::anyhow!("starting the elevated installer: {e}")
            }
        })?;
        let mut code = 1u32;
        if !info.hProcess.is_invalid() {
            WaitForSingleObject(info.hProcess, INFINITE);
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
        }
        Ok(code)
    }
}

/// The driver folder's files as they were before an install, to put back
/// if it fails.
struct Saved(Vec<(PathBuf, Option<Vec<u8>>)>);

impl Saved {
    fn take() -> Result<Self> {
        let dir = Path::new(INSTALL_DIR);
        let mut files = Vec::new();
        for f in FILES.iter().chain([&SETTINGS]) {
            let path = dir.join(f);
            let old = match std::fs::read(&path) {
                Ok(b) => Some(b),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
            };
            files.push((path, old));
        }
        Ok(Self(files))
    }

    fn restore(&self) {
        for (path, old) in &self.0 {
            let r = match old {
                Some(b) => std::fs::write(path, b),
                None => std::fs::remove_file(path).or_else(|e| {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        Ok(())
                    } else {
                        Err(e)
                    }
                }),
            };
            if let Err(e) = r {
                println!("putting back {} failed: {e}", path.display());
            }
        }
    }
}

fn copy_files(from: &Path) -> Result<PathBuf> {
    let to = PathBuf::from(INSTALL_DIR);
    std::fs::create_dir_all(&to).with_context(|| format!("creating {INSTALL_DIR}"))?;
    // This version's mode table (src/modes.rs: every receiver's desktop,
    // within the driver's mode limit). A differing old file is kept as
    // .bak, and nothing is replaced unless that copy is written.
    let mut extra = crate::modes::parse_extra(
        &std::fs::read_to_string(to.join(EXTRA_MODES)).unwrap_or_default(),
    );
    for mode in MODES.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        if !extra.contains(mode) {
            extra.push(*mode);
        }
    }
    let modes = crate::modes::with_extra(&extra);
    let new = with_render_gpu(&crate::modes::settings_xml_for(&modes));
    let dst = to.join(SETTINGS);
    if let Ok(old) = std::fs::read(&dst)
        && old != new.as_bytes()
    {
        let bak = to.join(format!("{SETTINGS}.bak"));
        std::fs::write(&bak, &old).with_context(|| format!("backing up {SETTINGS}"))?;
        println!(
            "replacing {SETTINGS} (previous one saved as {})",
            bak.display()
        );
    }
    for f in FILES {
        std::fs::copy(from.join(f), to.join(f)).with_context(|| format!("copying {f}"))?;
    }
    std::fs::write(&dst, new).with_context(|| format!("writing {SETTINGS}"))?;
    if !extra.is_empty() {
        let lines: String = extra.iter().map(|(w, h)| format!("{w}x{h}\n")).collect();
        std::fs::write(to.join(EXTRA_MODES), lines)
            .with_context(|| format!("writing {EXTRA_MODES}"))?;
    }
    println!(
        "{SETTINGS}: {} modes for the receivers this version knows, {} added on this PC",
        crate::modes::modes().len(),
        modes.len() - crate::modes::modes().len()
    );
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
    let escaped = name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    settings.replace(
        "<friendlyname>default</friendlyname>",
        &format!("<friendlyname>{escaped}</friendlyname>"),
    )
}

static MODES: std::sync::Mutex<Vec<(u32, u32)>> = std::sync::Mutex::new(Vec::new());

/// `install-driver --modes <w>x<h>,...`: also offer these sizes, which a
/// display size chosen for a device on this PC needs.
pub fn set_modes(modes: Vec<(u32, u32)>) {
    *MODES.lock().unwrap_or_else(|e| e.into_inner()) = modes;
}

/// Whether the driver's settings offer all of `modes`.
pub fn has_modes(modes: &[(u32, u32)]) -> bool {
    let xml = std::fs::read_to_string(Path::new(INSTALL_DIR).join(SETTINGS)).unwrap_or_default();
    let offered = crate::modes::parse(&xml);
    modes.iter().all(|m| offered.contains(m))
}

/// Whether `install-driver --modes` can give the driver all of `modes`
/// (`modes::fits`): asking for sizes past its limit changes nothing.
pub fn room_for_modes(modes: &[(u32, u32)]) -> bool {
    let extra = crate::modes::parse_extra(
        &std::fs::read_to_string(Path::new(INSTALL_DIR).join(EXTRA_MODES)).unwrap_or_default(),
    );
    crate::modes::fits(&extra, modes)
}

static ADOPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `install-driver --adopt`: take over a driver another app installed.
pub fn set_adopt(on: bool) {
    ADOPT.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub use crate::monitor::MAX_SCREENS;

static SCREENS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// `install-driver --screens <n>`: have that many virtual screens, for a
/// device each. Each is a device of its own with one monitor: the driver
/// composes two monitors of one device at a few frames per second. Devices
/// are added, never removed (`uninstall-driver` removes them all).
pub fn set_screens(n: usize) {
    SCREENS.store(n.min(MAX_SCREENS), std::sync::atomic::Ordering::Relaxed);
}

/// How many virtual screens OpenDisplay has: its present devices.
pub fn screens() -> usize {
    ours().len()
}

fn install_elevated() -> Result<()> {
    let adopt = ADOPT.load(std::sync::atomic::Ordering::Relaxed);
    let all = instances();
    let scope = crate::monitor::install_scope(&all, &ours(), adopt)?;
    let want = SCREENS.load(std::sync::atomic::Ordering::Relaxed);
    let create = crate::monitor::devices_to_create(scope.len(), want);
    let bundled = bundled_dir()?;
    let saved = Saved::take()?;
    let r = copy_files(&bundled).and_then(|inf| bind(&inf, create));
    if let Err(e) = r {
        saved.restore();
        return Err(e);
    }
    // Ours: the ones in scope and those created here.
    let ids: Vec<String> = instances()
        .into_iter()
        .filter(|i| scope.contains(i) || !all.contains(i))
        .collect();
    // Restart them so they read the new settings (and recover from a failed
    // state such as Code 43); another app's device is left running.
    restart_devices(&ids);
    let marker = std::iter::once(NAME_VERSION.trim_end().to_string())
        .chain(ids)
        .map(|l| l + "\n")
        .collect::<String>();
    std::fs::write(Path::new(INSTALL_DIR).join(OWNER_MARKER), marker)
        .context("marking the driver as OpenDisplay's")?;
    allow_discovery()
}

const NAME_VERSION: &str = concat!("OpenDisplay ", env!("CARGO_PKG_VERSION"), "\n");

/// Bind the INF to `Root\MttVDD`, creating `create` such devices first;
/// devices created here are removed again if binding fails.
fn bind(inf: &Path, create: usize) -> Result<()> {
    let inf_w = wide(&inf.to_string_lossy());
    let hwid_w = wide(HARDWARE_ID);
    unsafe {
        let mut created: Vec<(HDEVINFO, SP_DEVINFO_DATA)> = Vec::new();
        let undo = |created: &[(HDEVINFO, SP_DEVINFO_DATA)], remove: bool| {
            for (set, did) in created {
                if remove {
                    let _ = SetupDiCallClassInstaller(DIF_REMOVE, *set, Some(did));
                }
                let _ = SetupDiDestroyDeviceInfoList(*set);
            }
        };
        let mut guid = GUID::zeroed();
        let mut class = [0u16; 64];
        if create > 0 {
            SetupDiGetINFClassW(PCWSTR(inf_w.as_ptr()), &mut guid, &mut class, None)
                .context("reading the INF class")?;
        }
        for _ in 0..create {
            let set = match SetupDiCreateDeviceInfoList(Some(&guid), None) {
                Ok(set) => set,
                Err(e) => {
                    undo(&created, true);
                    return Err(e.into());
                }
            };
            let mut did = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            let r = (|| -> Result<()> {
                SetupDiCreateDeviceInfoW(
                    set,
                    PCWSTR(class.as_ptr()),
                    &guid,
                    PCWSTR::null(),
                    None,
                    DICD_GENERATE_ID,
                    Some(&mut did),
                )?;
                // REG_MULTI_SZ: the id, then an empty string.
                let ids: Vec<u8> = HARDWARE_ID
                    .encode_utf16()
                    .chain([0, 0])
                    .flat_map(|c| c.to_le_bytes())
                    .collect();
                SetupDiSetDeviceRegistryPropertyW(set, &mut did, SPDRP_HARDWAREID, Some(&ids))?;
                SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set, Some(&did))
                    .context("registering the device")?;
                Ok(())
            })();
            if let Err(e) = r {
                let _ = SetupDiDestroyDeviceInfoList(set);
                undo(&created, true);
                return Err(e);
            }
            println!("created device {HARDWARE_ID}");
            created.push((set, did));
        }
        let mut reboot = windows::core::BOOL(0);
        let r = UpdateDriverForPlugAndPlayDevicesW(
            None::<HWND>,
            PCWSTR(hwid_w.as_ptr()),
            PCWSTR(inf_w.as_ptr()),
            INSTALLFLAG_FORCE,
            Some(&mut reboot),
        );
        undo(&created, r.is_err());
        r.map_err(|e| anyhow::anyhow!("installing the driver: {}", trust_error(&e)))?;
        println!(
            "virtual display driver installed{}",
            if reboot.as_bool() {
                "; restart Windows to finish"
            } else {
                ""
            }
        );
    }
    Ok(())
}

/// The installer's error, named when it is about the driver's signature.
fn trust_error(e: &windows::core::Error) -> String {
    // CERT_E_UNTRUSTEDROOT / TRUST_E_NOSIGNATURE (setup returns them as
    // 0x8007xxxx, keeping the low word) and ERROR_CANCELLED.
    match e.code().0 as u32 & 0xFFFF {
        0x0109 | 0x0100 => format!(
            "{e} (Windows does not trust the driver's signature on this PC; on Windows on \
             Arm it currently refuses this driver)"
        ),
        0x04C7 => format!("{e} (the driver installation prompt was declined)"),
        _ => e.to_string(),
    }
}

/// Windows Firewall rules, one per exe, named like this.
pub const FIREWALL_RULE: &str = "OpenDisplay sender";

/// Let Bonjour replies in. The sender only dials out, but mDNS answers
/// arrive as inbound UDP, and an unsigned app otherwise gets Windows'
/// first-run prompt: "Cancel", or a network marked Public, and discovery
/// silently finds nothing. mDNS (UDP 5353) on private and domain networks
/// only, like the receivers' own rules. Replaces this copy's earlier rules,
/// so a repair adds no copies; rules of copies elsewhere stay.
fn allow_discovery() -> Result<()> {
    remove_firewall_rules();
    for program in our_programs() {
        if !program.exists() {
            continue;
        }
        let added = netsh(&firewall_rule(&program));
        if !added {
            remove_firewall_rules();
            bail!(
                "adding the Windows Firewall rule for {} failed",
                program.display()
            );
        }
        println!(
            "Windows Firewall: {} may receive discovery replies on private networks",
            program.display()
        );
    }
    Ok(())
}

/// The `netsh advfirewall firewall` arguments that add `program`'s rule.
fn firewall_rule(program: &Path) -> String {
    format!(
        "add rule name=\"{FIREWALL_RULE}\" dir=in action=allow enable=yes \
         profile=private,domain protocol=udp localport=5353 program=\"{}\"",
        program.display()
    )
}

/// The commands that add this copy's missing rules, for an administrator
/// terminal (where `install-driver` cannot add them: Windows on Arm).
pub fn firewall_commands() -> Vec<String> {
    our_programs()
        .iter()
        .filter(|p| p.exists())
        .map(|p| format!("netsh advfirewall firewall {}", firewall_rule(p)))
        .collect()
}

/// This copy's exes, which its firewall rules name.
fn our_programs() -> Vec<PathBuf> {
    let Ok(dir) = exe_dir() else {
        return Vec::new();
    };
    ["od-sender.exe", "OpenDisplay.exe"]
        .iter()
        .map(|e| dir.join(e))
        .collect()
}

/// Whether this copy's exes have their rules. netsh's output is
/// localized; the program paths in it are not.
pub fn firewall_rule_present() -> bool {
    let Some(out) = netsh_output(&format!("show rule name=\"{FIREWALL_RULE}\" verbose")) else {
        return false;
    };
    let out = out.to_lowercase();
    our_programs()
        .iter()
        .filter(|p| p.exists())
        .all(|p| out.contains(&p.to_string_lossy().to_lowercase()))
}

fn remove_firewall_rules() {
    for program in our_programs() {
        netsh(&format!(
            "delete rule name=\"{FIREWALL_RULE}\" program=\"{}\"",
            program.display()
        ));
    }
}

/// `netsh` from System32, never one found next to the exe (the folder is
/// writable, and this runs elevated).
fn netsh_command(args: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut buf = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    let system32 = if n > 0 && n < buf.len() {
        String::from_utf16_lossy(&buf[..n])
    } else {
        r"C:\Windows\System32".to_string()
    };
    let mut cmd = std::process::Command::new(Path::new(&system32).join("netsh.exe"));
    // Quoted as typed: Rust's own argument quoting would wrap `name="..."`
    // as a whole, which netsh does not take.
    cmd.raw_arg(format!("advfirewall firewall {args}"))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null());
    cmd
}

fn netsh(args: &str) -> bool {
    netsh_command(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn netsh_output(args: &str) -> Option<String> {
    let out = netsh_command(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// DIF_PROPERTYCHANGE / DICS_PROPCHANGE: stop and start the devices `ids`.
fn restart_devices(ids: &[String]) {
    let _ = for_each_device(true, |set, did| unsafe {
        if !instance_id(set, did).is_some_and(|i| ids.iter().any(|o| o.eq_ignore_ascii_case(&i))) {
            return;
        }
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
    remove_firewall_rules();
    if !owned() {
        if installed() {
            println!("the virtual display driver was installed by another app; left as it is");
        }
        return Ok(());
    }
    // Only the devices the marker lists, also those Windows no longer has.
    let marker = marker();
    let mut removed = 0;
    for_each_device(false, |set, did| unsafe {
        let Some(id) = instance_id(set, did) else {
            return;
        };
        if crate::monitor::owned_instances(&marker, &[id]).is_empty() {
            return;
        }
        match SetupDiCallClassInstaller(DIF_REMOVE, set, Some(did)) {
            Ok(()) => removed += 1,
            Err(e) => println!("removing a device failed: {e}"),
        }
    })?;
    println!("removed {removed} device(s)");
    let inf = Path::new(INSTALL_DIR).join("MttVDD.inf");
    if installed() {
        println!("kept the driver package: another app's virtual display device uses it");
    } else if inf.exists() {
        let w = wide(&inf.to_string_lossy());
        match unsafe {
            DiUninstallDriverW(None, PCWSTR(w.as_ptr()), DIUNINSTALLDRIVER_FLAGS(0), None)
        } {
            Ok(()) => println!("removed the driver package"),
            Err(e) => println!("removing the driver package: {e}"),
        }
    }
    let _ = std::fs::remove_file(Path::new(INSTALL_DIR).join(OWNER_MARKER));
    let _ = std::fs::remove_file(Path::new(INSTALL_DIR).join(EXTRA_MODES));
    Ok(())
}

static NO_PAUSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Installers run us hidden: an error must not wait for an Enter nobody can press.
pub fn set_no_pause(on: bool) {
    NO_PAUSE.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn elevate_or(args: &str, f: fn() -> Result<()>) -> Result<()> {
    if is_admin() {
        let r = f();
        if let Err(e) = &r {
            // The elevated window closes on exit: keep the error readable.
            eprintln!("error: {e:#}");
            // Only a person at a console can press Enter.
            if !NO_PAUSE.load(std::sync::atomic::Ordering::Relaxed)
                && std::io::IsTerminal::is_terminal(&std::io::stdin())
            {
                pause();
            }
        }
        return r;
    }
    println!("asking for administrator rights...");
    let args = if NO_PAUSE.load(std::sync::atomic::Ordering::Relaxed) {
        format!("{args} --no-pause")
    } else {
        args.to_string()
    };
    let code = run_elevated(&args)?;
    if code != 0 {
        bail!("the elevated installer failed (exit code {code})");
    }
    Ok(())
}

pub fn install() -> Result<()> {
    if !EXTEND {
        bail!("{NO_EXTEND_WHY}");
    }
    let mut args = String::from("install-driver");
    if ADOPT.load(std::sync::atomic::Ordering::Relaxed) {
        args += " --adopt";
    }
    let screens = SCREENS.load(std::sync::atomic::Ordering::Relaxed);
    if screens > 0 {
        args += &format!(" --screens {screens}");
    }
    let modes = MODES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !modes.is_empty() {
        let list: Vec<String> = modes.iter().map(|(w, h)| format!("{w}x{h}")).collect();
        args += &format!(" --modes {}", list.join(","));
    }
    elevate_or(&args, install_elevated)?;
    if installed() {
        println!(
            "Virtual display driver is installed. Start od-sender.exe to use the device as a second screen."
        );
        Ok(())
    } else {
        bail!("the virtual display device was not created")
    }
}

pub fn uninstall() -> Result<()> {
    let had = ours();
    elevate_or("uninstall-driver", uninstall_elevated)?;
    if had.is_empty() {
        return Ok(());
    }
    if instances().iter().any(|i| had.contains(i)) {
        bail!("OpenDisplay's virtual display device is still present")
    }
    println!("Virtual display driver removed.");
    Ok(())
}

pub fn pause() {
    use std::io::{BufRead, Write};
    print!("Press Enter to close...");
    let _ = std::io::stdout().flush();
    let _ = std::io::stdin().lock().lines().next();
}
