//! What the session needs to know about the streamed monitor, without the
//! Win32 calls that find or create it (`display`). No Windows API, so it
//! unit-tests anywhere.

use anyhow::{Context, Result, bail};
use std::time::{Duration, Instant};

use crate::desktop::OutputMode;
use tracing::{info, warn};

/// A rectangle in desktop coordinates (physical pixels), like Win32's `RECT`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone)]
pub struct Monitor {
    /// GDI name, `\\.\DISPLAYn`: what DXGI and ChangeDisplaySettings use.
    pub device_name: String,
    /// Desktop coordinates in physical pixels (the process is per-monitor DPI aware).
    pub rect: Rect,
    pub primary: bool,
    pub friendly: String,
    /// `\\?\DISPLAY#<PnP id>#...`, identifies virtual monitors.
    pub device_path: String,
    /// Effective DPI (96 = 100% scaling).
    pub dpi: u32,
}

impl Monitor {
    pub fn size(&self) -> (u32, u32) {
        (
            (self.rect.right - self.rect.left) as u32,
            (self.rect.bottom - self.rect.top) as u32,
        )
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
    /// Whether there is anything to stream now; why not, for the user. The
    /// session dials only when there is, so a missing screen never reaches
    /// the receiver (and nothing else is streamed in its place).
    fn available(&self) -> Result<()> {
        Ok(())
    }
}

/// Which existing monitor to mirror.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The primary ("main") monitor.
    Primary,
    /// `\\.\DISPLAYn`; the numbers can change when monitors come and go.
    Name(String),
    /// The monitor's device interface path, which survives that.
    Path(String),
}

/// The monitor `source` names among `all`. Never another one: a missing
/// monitor is an error, not a reason to stream the primary one instead.
pub fn pick(all: Vec<Monitor>, source: &Source) -> Result<Monitor> {
    let found = all.into_iter().find(|m| match source {
        Source::Primary => m.primary,
        Source::Name(n) => m.device_name.eq_ignore_ascii_case(n),
        Source::Path(p) => m.device_path.eq_ignore_ascii_case(p),
    });
    found.with_context(|| match source {
        Source::Primary => "no main screen".to_string(),
        Source::Name(n) => format!("no monitor {n}"),
        Source::Path(_) => "the chosen screen is not connected".to_string(),
    })
}

/// How a monitor is named to the user: its own name, else `DISPLAYn`.
pub fn label(m: &Monitor) -> String {
    if m.friendly.is_empty() {
        m.device_name.trim_start_matches(r"\\.\").to_string()
    } else {
        m.friendly.clone()
    }
}

/// Whether this build can extend the desktop. Windows on Arm refuses the
/// bundled driver's signature (SetupAPI: untrusted root, with Secure Boot),
/// so the Arm64 build mirrors only and ships no driver.
pub const EXTEND: bool = !cfg!(target_arch = "aarch64");
pub const NO_EXTEND_WHY: &str = "Extend is not available on Windows on Arm yet: Windows on Arm \
    currently refuses the virtual display driver's signature. Mirror a screen instead";

/// Whether the bundled driver's monitor may be used: this build extends,
/// exactly one such monitor exists (`connected` counts them, attached to the
/// desktop or not), and the driver is OpenDisplay's (`owned`). Asked before
/// anything attaches, resizes or detaches it.
pub fn virtual_gate(extend: bool, connected: usize, owned: bool) -> anyhow::Result<()> {
    if !extend {
        anyhow::bail!("{NO_EXTEND_WHY}");
    }
    if connected == 0 {
        anyhow::bail!(
            "Extend needs the virtual display driver: install it (tray menu, or \
             `od-sender install-driver`), or mirror a screen instead"
        );
    }
    if !owned {
        anyhow::bail!(
            "the virtual display driver was installed by another app, and OpenDisplay \
             leaves it alone: mirror a screen, or hand it over with \
             `od-sender install-driver --adopt`"
        );
    }
    if connected > 1 {
        anyhow::bail!(
            "the virtual display driver shows {connected} monitors, and OpenDisplay cannot tell \
             which one is its own: remove the others, or mirror a screen"
        );
    }
    Ok(())
}

/// The driver's devices OpenDisplay installed: those `present` that the
/// owner marker lists (its first line is the version that wrote it). A
/// device another app installed later is never among them.
pub fn owned_instances(marker: &str, present: &[String]) -> Vec<String> {
    let listed: Vec<&str> = marker.lines().skip(1).map(str::trim).collect();
    present
        .iter()
        .filter(|p| listed.iter().any(|l| l.eq_ignore_ascii_case(p)))
        .cloned()
        .collect()
}

/// The driver's devices an install leaves as OpenDisplay's, given those
/// `present` and those the marker lists (`owned`). Installing writes the
/// shared driver files and settings and updates the driver on every present
/// device, so it goes ahead only when there is none yet (an empty result:
/// the one it creates), all are OpenDisplay's, or `adopt` hands them over.
pub fn install_scope(
    present: &[String],
    owned: &[String],
    adopt: bool,
) -> anyhow::Result<Vec<String>> {
    if present.is_empty() || adopt {
        return Ok(present.to_vec());
    }
    if owned.is_empty() {
        anyhow::bail!(
            "another app installed this virtual display driver; OpenDisplay leaves it and its \
             settings alone. To let OpenDisplay manage it (its settings are kept as \
             vdd_settings.xml.bak), run `od-sender install-driver --adopt`"
        );
    }
    let foreign = present
        .iter()
        .filter(|p| !owned.iter().any(|o| o.eq_ignore_ascii_case(p)))
        .count();
    if foreign > 0 {
        anyhow::bail!(
            "another app's virtual display device ({foreign}) shares this driver and its \
             settings, and a repair would change it too; OpenDisplay leaves it alone. Remove that \
             app's device, or run `od-sender install-driver --adopt` to manage both"
        );
    }
    Ok(owned.to_vec())
}

/// What is streamed by default: Extend where this build can, else mirror.
pub const DEFAULT_DISPLAY: &str = if EXTEND { "virtual" } else { "primary" };

/// The bundled driver's monitor (its EDID id is MTT1337). The only virtual
/// monitor this app attaches, resizes or detaches: Parsec's and other
/// apps' virtual displays are theirs.
pub fn is_ours(device_path: &str) -> bool {
    device_path.to_ascii_lowercase().contains("mtt1337")
}

/// Our virtual monitor among the desktop's monitors.
pub fn own_monitor(all: Vec<Monitor>) -> Option<Monitor> {
    all.into_iter()
        .find(|m| !m.primary && is_ours(&m.device_path))
}

/// Heuristic: monitors created by virtual display drivers (IddCx samples,
/// MTT Virtual Display Driver, parsec-vdd, ...) rather than real panels.
pub fn looks_virtual(m: &Monitor) -> bool {
    looks_virtual_path(&m.friendly, &m.device_path)
}

pub fn looks_virtual_path(friendly: &str, device_path: &str) -> bool {
    let hay = format!("{friendly} {device_path}").to_lowercase();
    ["virtual", "vdd", "mtt1337", "idd", "parsec", "psccdd"]
        .iter()
        .any(|k| hay.contains(k))
}

/// The Win32 calls the virtual monitor makes (`display::Win32`).
pub trait Screens: Send {
    fn monitors(&self) -> Vec<Monitor>;
    /// Ask Windows to put the virtual monitor on the desktop; `loud` logs
    /// failures as warnings.
    fn attach(&self, mode: &OutputMode, loud: bool);
    fn modes(&self, device_name: &str) -> Vec<(u32, u32, u32)>;
    fn set_mode(&self, device_name: &str, w: u32, h: u32, hz: u32) -> Result<()>;
    fn set_scaling(&self, device_name: &str, percent: u32) -> Result<u32>;
    fn detach(&self, device_name: &str) -> Result<()>;
    /// The device (instance id) the monitor at `device_path` belongs to,
    /// when OpenDisplay installed that device.
    fn owner(&self, device_path: &str) -> Option<String>;
    /// `virtual_gate` on this PC.
    fn gate(&self) -> Result<()>;
    /// Give Windows time to apply a change.
    fn settle(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// The one monitor a `VirtualMonitor` may change: our device, its monitor's
/// path, and whether this run attached it.
#[derive(Debug, Clone, PartialEq)]
struct Target {
    device: String,
    path: String,
    attached: bool,
}

/// The bundled driver's monitor (MTT Virtual Display Driver, installed by
/// `install-driver`), attached to the desktop for the session: extended
/// (Win+P "Extend"), sized to the receiver's desktop and scaled like it.
///
/// Every change goes to one target: a monitor of a device OpenDisplay
/// installed, known by device and path (Windows hands a freed
/// `\\.\DISPLAYn` name to the next monitor, so the name is looked up again
/// before each change). Only a target this run attached is detached. If the
/// monitor under that identity is gone or another one is there, the target
/// is dropped, with the right to detach it, and nothing is changed.
pub struct VirtualMonitor<S> {
    screens: S,
    target: Option<Target>,
}

impl<S: Screens> VirtualMonitor<S> {
    pub fn new(screens: S) -> Self {
        Self {
            screens,
            target: None,
        }
    }

    /// Our device's monitor on the desktop, and that device.
    fn ours(&self) -> Option<(Monitor, String)> {
        let m = own_monitor(self.screens.monitors())?;
        let device = self.screens.owner(&m.device_path)?;
        Some((m, device))
    }

    /// The target as it is now; an identity that changed drops it.
    fn current(&mut self) -> Result<Monitor> {
        let t = self.target.as_ref().context("no virtual monitor")?;
        let m = self
            .screens
            .monitors()
            .into_iter()
            .find(|m| m.device_path == t.path);
        match m {
            Some(m) if self.screens.owner(&m.device_path).as_ref() == Some(&t.device) => Ok(m),
            _ => {
                self.target = None;
                bail!("the virtual monitor went away or was replaced; OpenDisplay leaves it alone")
            }
        }
    }

    /// Attach the monitor and wait for it: right after a driver (re)install
    /// it can take a few seconds to become available.
    fn attach(&mut self, mode: &OutputMode) -> Result<Target> {
        info!("attaching the virtual monitor");
        let deadline = Instant::now() + Duration::from_secs(15);
        for round in 0.. {
            self.screens.attach(mode, round == 0);
            for _ in 0..10 {
                if let Some((m, device)) = self.ours() {
                    return Ok(Target {
                        device,
                        path: m.device_path,
                        attached: true,
                    });
                }
                self.screens.settle(Duration::from_millis(200));
            }
            if Instant::now() > deadline {
                break;
            }
        }
        bail!(
            "the virtual monitor did not join the desktop within 15 s. Try Win+P > Extend, \
             then check Settings > Display; `od-sender monitors` lists what Windows sees"
        )
    }
}

impl<S: Screens> DisplayBackend for VirtualMonitor<S> {
    fn ensure(&mut self, mode: &OutputMode) -> Result<Monitor> {
        self.available()?;
        if self.target.is_none() {
            self.target = Some(match self.ours() {
                Some((m, device)) => Target {
                    device,
                    path: m.device_path,
                    attached: false,
                },
                None => self.attach(mode)?,
            });
        }
        let name = self.current()?.device_name;
        let Some((w, h)) = best_mode(&self.screens.modes(&name), mode.width, mode.height) else {
            bail!("{name} reports no modes");
        };
        if (w, h) != (mode.width, mode.height) {
            warn!(
                "{name} has no {}x{} mode; using {w}x{h}. `od-sender install-driver` writes this \
                 version's modes; for a pixel-exact desktop at another size add <resolution> {}x{} \
                 to C:\\VirtualDisplayDriver\\vdd_settings.xml",
                mode.width, mode.height, mode.width, mode.height
            );
        }
        let now = self.current()?;
        if now.size() != (w, h) {
            self.screens.set_mode(&now.device_name, w, h, mode.hz)?;
        }
        let name = self.current()?.device_name;
        if let Err(e) = self
            .screens
            .set_scaling(&name, (mode.scale * 100.0).round() as u32)
        {
            warn!("{e:#}");
        }
        self.screens.settle(Duration::from_millis(300));
        self.current()
    }
    fn release(&mut self) {
        if !self.target.as_ref().is_some_and(|t| t.attached) {
            self.target = None;
            return;
        }
        let r = self
            .current()
            .and_then(|m| self.screens.detach(&m.device_name));
        if let Err(e) = r {
            warn!("{e:#}");
        }
        self.target = None;
    }
    fn available(&self) -> Result<()> {
        self.screens.gate()
    }
    fn name(&self) -> &'static str {
        "virtual monitor (extended desktop)"
    }
}

/// The device instance id in a monitor's device interface path:
/// `\\?\DISPLAY#MTT1337#5&1a&0&UID256#{guid}` is `DISPLAY\MTT1337\5&1a&0&UID256`.
pub fn monitor_instance(device_path: &str) -> Option<String> {
    let rest = device_path.strip_prefix(r"\\?\")?;
    let (id, _guid) = rest.rsplit_once("#{")?;
    Some(id.replace('#', r"\"))
}

/// The supported mode closest to `w`x`h`: exact if offered, else the largest
/// mode with the same orientation that fits inside it, else the largest.
pub fn best_mode(modes: &[(u32, u32, u32)], w: u32, h: u32) -> Option<(u32, u32)> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn monitor(name: &str, path: &str, primary: bool) -> Monitor {
        Monitor {
            device_name: name.into(),
            rect: Rect::default(),
            primary,
            friendly: String::new(),
            device_path: path.into(),
            dpi: 96,
        }
    }

    #[test]
    fn a_missing_mirror_target_is_an_error_not_the_main_screen() {
        let all = || {
            vec![
                monitor(r"\\.\DISPLAY1", r"\\?\DISPLAY#MAIN#1", true),
                monitor(r"\\.\DISPLAY2", r"\\?\DISPLAY#SIDE#2", false),
            ]
        };
        let side = Source::Path(r"\\?\display#side#2".into());
        assert_eq!(pick(all(), &side).unwrap().device_name, r"\\.\DISPLAY2");
        assert_eq!(
            pick(all(), &Source::Primary).unwrap().device_name,
            r"\\.\DISPLAY1"
        );
        // Unplugged: the main screen is never streamed in its place.
        let gone = Source::Path(r"\\?\DISPLAY#GONE#3".into());
        assert!(pick(all(), &gone).is_err());
        assert!(pick(all(), &Source::Name(r"\\.\DISPLAY7".into())).is_err());
        assert!(pick(vec![], &Source::Primary).is_err());
    }

    #[test]
    fn another_apps_virtual_display_is_never_adopted() {
        let mut parsec = monitor(r"\\.\DISPLAY2", r"\\?\DISPLAY#PSCCDD0#4&1", false);
        parsec.friendly = "Parsec Virtual Display".into();
        let mtt = monitor(r"\\.\DISPLAY3", r"\\?\DISPLAY#MTT1337#5&2", false);
        let main = monitor(r"\\.\DISPLAY1", r"\\?\DISPLAY#MAIN#1", true);
        assert!(looks_virtual(&parsec));
        assert!(own_monitor(vec![main.clone(), parsec.clone()]).is_none());
        let found = own_monitor(vec![main, parsec, mtt]).unwrap();
        assert_eq!(found.device_name, r"\\.\DISPLAY3");
    }

    #[test]
    fn the_virtual_monitor_needs_a_driver_of_our_own() {
        assert!(virtual_gate(true, 1, true).is_ok());
        let why = |e: bool, c: usize, o: bool| format!("{:#}", virtual_gate(e, c, o).unwrap_err());
        assert!(why(true, 1, false).contains("another app"));
        assert!(why(true, 0, false).contains("install it"));
        assert!(why(false, 1, true).contains("Windows on Arm"));
        assert!(why(true, 2, true).contains("cannot tell"));
    }

    #[test]
    fn a_stale_marker_owns_no_other_device() {
        let present = vec![r"ROOT\DISPLAY\0001".to_string()];
        assert!(owned_instances("OpenDisplay 1.33.0\nROOT\\DISPLAY\\0000\n", &present).is_empty());
        assert!(owned_instances("OpenDisplay 1.33.0\n", &present).is_empty());
        assert_eq!(
            owned_instances("OpenDisplay 1.33.0\r\nroot\\display\\0001\r\n", &present),
            present
        );
    }

    #[test]
    fn an_install_touches_no_device_of_another_app() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (a, b) = (r"ROOT\DISPLAY\0000", r"ROOT\DISPLAY\0001");
        // Nothing there yet: the install creates ours.
        assert_eq!(install_scope(&[], &[], false).unwrap(), ids(&[]));
        // A repair of ours alone.
        assert_eq!(
            install_scope(&ids(&[a]), &ids(&[a]), false).unwrap(),
            ids(&[a])
        );
        // Another app's device, alone or next to ours: left alone.
        assert!(install_scope(&ids(&[b]), &[], false).is_err());
        assert!(install_scope(&ids(&[a, b]), &ids(&[a]), false).is_err());
        // Unless handed over.
        assert_eq!(
            install_scope(&ids(&[a, b]), &ids(&[a]), true).unwrap(),
            ids(&[a, b])
        );
    }

    #[test]
    fn picks_exact_then_same_aspect_that_fits() {
        let modes = [
            (1920, 1080, 60),
            (1600, 1200, 60),
            (2224, 1668, 60),
            (1024, 768, 60),
        ];
        assert_eq!(best_mode(&modes, 2224, 1668), Some((2224, 1668)));
        assert_eq!(best_mode(&modes[..2], 2224, 1668), Some((1600, 1200)));
        assert_eq!(
            best_mode(&[(1920, 1080, 60), (1080, 1920, 60)], 1668, 2224),
            Some((1080, 1920))
        );
    }

    const MODE: OutputMode = OutputMode {
        width: 320,
        height: 180,
        hz: 60,
        scale: 1.0,
    };

    /// A PC with OpenDisplay's device "A" and maybe another app's "B", each
    /// with one MTT monitor, as `Screens` sees it. Records every change.
    #[derive(Clone, Debug, Default)]
    struct Pc {
        /// (device, path, GDI name, on the desktop), main screen excluded.
        mons: Vec<(String, String, String, bool)>,
        owned: Vec<String>,
        /// Monitors the virtual monitor attached (by path).
        attached_by_us: Vec<String>,
        detached: Vec<String>,
        /// Changes that broke the invariant, judged when they were made.
        broken: Vec<String>,
    }

    impl Pc {
        fn owns(&self, path: &str) -> bool {
            self.mons
                .iter()
                .any(|m| m.1 == path && self.owned.contains(&m.0))
        }
    }

    #[derive(Clone, Default)]
    struct FakePc(Arc<Mutex<Pc>>);

    impl FakePc {
        fn with(f: impl FnOnce(&mut Pc)) -> Self {
            let pc = FakePc::default();
            f(&mut pc.0.lock().unwrap());
            pc
        }
        fn path_of(&self, name: &str) -> Option<String> {
            let pc = self.0.lock().unwrap();
            let m = pc.mons.iter().find(|m| m.3 && m.2 == name)?;
            Some(m.1.clone())
        }
    }

    fn mtt(device: &str, n: u32) -> String {
        format!(r"\\?\DISPLAY#MTT1337#{device}&{n}#{{e6f07b5f}}")
    }

    impl Screens for FakePc {
        fn monitors(&self) -> Vec<Monitor> {
            let pc = self.0.lock().unwrap();
            let mut all = vec![monitor("DISPLAY1", r"\\?\DISPLAY#MAIN#1", true)];
            for (_, path, name, on) in &pc.mons {
                if *on {
                    let mut m = monitor(name, path, false);
                    m.rect = Rect {
                        right: 320,
                        bottom: 180,
                        ..Rect::default()
                    };
                    all.push(m);
                }
            }
            all
        }
        fn attach(&self, _: &OutputMode, _: bool) {
            let mut pc = self.0.lock().unwrap();
            let owned = pc.owned.clone();
            let free = (2..9)
                .map(|n| format!("DISPLAY{n}"))
                .find(|n| !pc.mons.iter().any(|m| m.3 && m.2 == *n));
            if let Some(m) = pc.mons.iter_mut().find(|m| !m.3 && owned.contains(&m.0)) {
                m.3 = true;
                m.2 = free.unwrap();
                let path = m.1.clone();
                pc.attached_by_us.push(path);
            }
        }
        fn modes(&self, _: &str) -> Vec<(u32, u32, u32)> {
            vec![(320, 180, 60), (160, 90, 60)]
        }
        fn set_mode(&self, name: &str, _: u32, _: u32, _: u32) -> Result<()> {
            let path = self.path_of(name).context("no such monitor")?;
            let mut pc = self.0.lock().unwrap();
            if !pc.owns(&path) {
                pc.broken.push(format!("resized {path}"));
            }
            Ok(())
        }
        fn set_scaling(&self, name: &str, p: u32) -> Result<u32> {
            let path = self.path_of(name).context("no such monitor")?;
            let mut pc = self.0.lock().unwrap();
            if !pc.owns(&path) {
                pc.broken.push(format!("scaled {path}"));
            }
            Ok(p)
        }
        fn detach(&self, name: &str) -> Result<()> {
            let mut pc = self.0.lock().unwrap();
            let m = pc
                .mons
                .iter_mut()
                .find(|m| m.3 && m.2 == name)
                .context("no such monitor")?;
            m.3 = false;
            let path = m.1.clone();
            if !pc.owns(&path) || !pc.attached_by_us.contains(&path) {
                pc.broken.push(format!("detached {path}"));
            }
            pc.detached.push(path);
            Ok(())
        }
        fn owner(&self, path: &str) -> Option<String> {
            let pc = self.0.lock().unwrap();
            let m = pc.mons.iter().find(|m| m.1 == path)?;
            pc.owned.contains(&m.0).then(|| m.0.clone())
        }
        fn gate(&self) -> Result<()> {
            let paths: Vec<String> = self
                .0
                .lock()
                .unwrap()
                .mons
                .iter()
                .map(|m| m.1.clone())
                .collect();
            let owned = paths.iter().all(|p| self.owner(p).is_some());
            virtual_gate(true, paths.len(), owned)
        }
        fn settle(&self, _: Duration) {}
    }

    /// The invariant: only our device's monitors are changed or streamed,
    /// and only monitors this virtual monitor attached are detached.
    fn ensure_checked(v: &mut VirtualMonitor<FakePc>, pc: &FakePc) -> Result<Monitor> {
        let r = v.ensure(&MODE);
        if let Ok(m) = &r {
            let mut pc = pc.0.lock().unwrap();
            if !pc.owns(&m.device_path) {
                pc.broken.push(format!("streamed {}", m.device_path));
            }
        }
        r
    }

    fn broken(pc: &FakePc) -> Vec<String> {
        pc.0.lock().unwrap().broken.clone()
    }

    #[test]
    fn a_monitor_of_another_apps_device_taking_over_is_left_alone() {
        // Two devices, only A ours; B's monitor replaces A's after attach.
        let pc = FakePc::with(|pc| {
            pc.owned = vec!["A".into()];
            pc.mons = vec![("A".into(), mtt("A", 1), String::new(), false)];
        });
        let mut v = VirtualMonitor::new(pc.clone());
        let a = ensure_checked(&mut v, &pc).unwrap();
        pc.0.lock().unwrap().mons = vec![("B".into(), mtt("B", 1), a.device_name.clone(), true)];
        let b = ensure_checked(&mut v, &pc);
        v.release();
        assert!(b.is_err(), "{b:?}");
        assert!(pc.0.lock().unwrap().detached.is_empty());
        assert!(broken(&pc).is_empty(), "{:?}", broken(&pc));
    }

    #[test]
    fn a_display_name_handed_to_another_monitor_is_not_streamed_or_detached() {
        let pc = FakePc::with(|pc| {
            pc.owned = vec!["A".into()];
            pc.mons = vec![("A".into(), mtt("A", 1), String::new(), false)];
        });
        let mut v = VirtualMonitor::new(pc.clone());
        let a = v.ensure(&MODE).unwrap();
        // Parsec takes DISPLAYn when ours goes.
        pc.0.lock().unwrap().mons = vec![(
            "P".into(),
            r"\\?\DISPLAY#PSCCDD0#1#{x}".into(),
            a.device_name.clone(),
            true,
        )];
        assert!(v.ensure(&MODE).is_err());
        v.release();
        assert!(pc.0.lock().unwrap().detached.is_empty());
    }

    #[test]
    fn only_a_monitor_this_run_attached_is_detached() {
        let pre = FakePc::with(|pc| {
            pc.owned = vec!["A".into()];
            pc.mons = vec![("A".into(), mtt("A", 1), "DISPLAY2".into(), true)];
        });
        let mut v = VirtualMonitor::new(pre.clone());
        assert!(v.ensure(&MODE).is_ok());
        v.release();
        assert!(
            pre.0.lock().unwrap().detached.is_empty(),
            "it was there before"
        );

        let ours = FakePc::with(|pc| {
            pc.owned = vec!["A".into()];
            pc.mons = vec![("A".into(), mtt("A", 1), String::new(), false)];
        });
        let mut v = VirtualMonitor::new(ours.clone());
        v.ensure(&MODE).unwrap();
        v.ensure(&MODE).unwrap();
        v.release();
        assert_eq!(ours.0.lock().unwrap().detached, [mtt("A", 1)]);
    }

    #[test]
    fn the_monitor_path_comes_from_the_device_path() {
        assert_eq!(
            monitor_instance(
                r"\\?\DISPLAY#MTT1337#5&1a2b&0&UID256#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"
            )
            .as_deref(),
            Some(r"DISPLAY\MTT1337\5&1a2b&0&UID256")
        );
        assert_eq!(monitor_instance(r"DISPLAY2"), None);
    }

    #[test]
    fn ownership_holds_in_any_order_of_events() {
        for seed in 1..=300u64 {
            let mut rng = crate::Rng::new(seed);
            let pc = FakePc::with(|pc| {
                pc.owned = vec!["A".into()];
                pc.mons = vec![("A".into(), mtt("A", 1), String::new(), false)];
            });
            let mut v = VirtualMonitor::new(pc.clone());
            let mut log = Vec::new();
            for step in 0..40 {
                let event = rng.below(9);
                log.push(event);
                match event {
                    // A session prepares the display, or ends.
                    0..=2 => {
                        let _ = ensure_checked(&mut v, &pc);
                    }
                    3 => v.release(),
                    // Another app's device shows a monitor, maybe on the desktop.
                    4 => {
                        let mut pc = pc.0.lock().unwrap();
                        let on = rng.below(2) == 0;
                        pc.mons.retain(|m| m.0 != "B");
                        pc.mons
                            .push(("B".into(), mtt("B", step), "DISPLAY7".into(), on));
                    }
                    5 => pc.0.lock().unwrap().mons.retain(|m| m.0 != "B"),
                    // Our monitor gets a new path (driver restart), keeping its place.
                    6 => {
                        let mut pc = pc.0.lock().unwrap();
                        if let Some(m) = pc.mons.iter_mut().find(|m| m.0 == "A") {
                            m.1 = mtt("A", 100 + step);
                        }
                    }
                    // Win+P or Settings takes our monitor off the desktop.
                    7 => {
                        let mut pc = pc.0.lock().unwrap();
                        if let Some(m) = pc.mons.iter_mut().find(|m| m.0 == "A") {
                            m.3 = false;
                        }
                    }
                    // Windows swaps the GDI names around.
                    _ => {
                        let mut pc = pc.0.lock().unwrap();
                        let names: Vec<String> =
                            pc.mons.iter().map(|m| m.2.clone()).rev().collect();
                        for (m, n) in pc.mons.iter_mut().zip(names) {
                            m.2 = n;
                        }
                    }
                }
                assert!(
                    broken(&pc).is_empty(),
                    "seed {seed}, events {log:?}: {:?}",
                    broken(&pc)
                );
            }
        }
    }
}
