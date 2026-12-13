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
    /// `virtual_gate` on this PC.
    fn gate(&self) -> Result<()>;
}

/// The bundled driver's monitor (MTT Virtual Display Driver, installed by
/// `install-driver`), attached to the desktop for the session: extended
/// (Win+P "Extend"), sized to the receiver's desktop and scaled like it.
/// Known by its device path: Windows hands a freed `\\.\DISPLAYn` name to
/// the next monitor, so the name is looked up again before every change.
pub struct VirtualMonitor<S> {
    screens: S,
    path: Option<String>,
    /// This run put it on the desktop, so takes it off again; one that was
    /// there already stays.
    attached: bool,
}

impl<S: Screens> VirtualMonitor<S> {
    pub fn new(screens: S) -> Self {
        Self {
            screens,
            path: None,
            attached: false,
        }
    }

    fn find(&self, path: &str) -> Result<Monitor> {
        self.screens
            .monitors()
            .into_iter()
            .find(|m| m.device_path == path)
            .context("the virtual monitor went away")
    }

    /// Attach the monitor and wait for it: right after a driver (re)install
    /// it can take a few seconds to become available.
    fn attach(&mut self, mode: &OutputMode) -> Result<Monitor> {
        info!("attaching the virtual monitor");
        let deadline = Instant::now() + Duration::from_secs(15);
        for round in 0.. {
            self.screens.attach(mode, round == 0);
            let settle = Instant::now() + Duration::from_secs(2);
            while Instant::now() < settle {
                if let Some(m) = own_monitor(self.screens.monitors()) {
                    self.attached = true;
                    return Ok(m);
                }
                std::thread::sleep(Duration::from_millis(200));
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
        let m = match own_monitor(self.screens.monitors()) {
            Some(m) => m,
            None => self.attach(mode)?,
        };
        let path = m.device_path.clone();
        self.path = Some(path.clone());
        let name = self.find(&path)?.device_name;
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
        let now = self.find(&path)?;
        if now.size() != (w, h) {
            self.screens.set_mode(&now.device_name, w, h, mode.hz)?;
        }
        let name = self.find(&path)?.device_name;
        if let Err(e) = self
            .screens
            .set_scaling(&name, (mode.scale * 100.0).round() as u32)
        {
            warn!("{e:#}");
        }
        std::thread::sleep(Duration::from_millis(300));
        self.find(&path)
    }
    fn release(&mut self) {
        let path = self.path.take();
        if !std::mem::take(&mut self.attached) {
            return;
        }
        if let Some(m) = path.and_then(|p| self.find(&p).ok())
            && let Err(e) = self.screens.detach(&m.device_name)
        {
            warn!("{e:#}");
        }
    }
    fn available(&self) -> Result<()> {
        self.screens.gate()
    }
    fn name(&self) -> &'static str {
        "virtual monitor (extended desktop)"
    }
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
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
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

    /// DISPLAY1 is the main screen; DISPLAY2 shows our monitor (with
    /// `on_attach`, only once asked to attach it), and every listing from
    /// `swap_after` on shows Parsec there instead.
    #[derive(Default)]
    struct FakeScreens {
        on_attach: bool,
        swap_after: Option<usize>,
        asked: AtomicBool,
        listings: AtomicUsize,
        detached: Mutex<Vec<String>>,
    }

    impl Screens for Arc<FakeScreens> {
        fn monitors(&self) -> Vec<Monitor> {
            let n = self.listings.fetch_add(1, SeqCst);
            let mut all = vec![monitor("DISPLAY1", r"\\?\DISPLAY#MAIN#1", true)];
            let second = match self.swap_after {
                Some(k) if n >= k => Some("PSCCDD0"),
                _ if self.on_attach && !self.asked.load(SeqCst) => None,
                _ => Some("MTT1337"),
            };
            if let Some(id) = second {
                let mut m = monitor("DISPLAY2", &format!(r"\\?\DISPLAY#{id}#2"), false);
                m.rect = Rect {
                    right: 320,
                    bottom: 180,
                    ..Rect::default()
                };
                all.push(m);
            }
            all
        }
        fn attach(&self, _: &OutputMode, _: bool) {
            self.asked.store(true, SeqCst);
        }
        fn modes(&self, _: &str) -> Vec<(u32, u32, u32)> {
            vec![(320, 180, 60)]
        }
        fn set_mode(&self, _: &str, _: u32, _: u32, _: u32) -> Result<()> {
            Ok(())
        }
        fn set_scaling(&self, _: &str, p: u32) -> Result<u32> {
            Ok(p)
        }
        fn detach(&self, name: &str) -> Result<()> {
            self.detached.lock().unwrap().push(name.into());
            Ok(())
        }
        fn gate(&self) -> Result<()> {
            Ok(())
        }
    }

    const MODE: OutputMode = OutputMode {
        width: 320,
        height: 180,
        hz: 60,
        scale: 1.0,
    };

    #[test]
    fn a_display_name_handed_to_another_monitor_is_not_streamed_or_detached() {
        // Parsec takes DISPLAY2 right after our monitor was found there.
        let screens = Arc::new(FakeScreens {
            swap_after: Some(1),
            ..Default::default()
        });
        let mut v = VirtualMonitor::new(screens.clone());
        assert!(v.ensure(&MODE).is_err());
        v.release();
        assert!(screens.detached.lock().unwrap().is_empty());
    }

    #[test]
    fn only_a_monitor_this_run_attached_is_detached() {
        let screens = Arc::new(FakeScreens::default());
        let mut v = VirtualMonitor::new(screens.clone());
        assert!(v.ensure(&MODE).unwrap().device_path.contains("MTT1337"));
        v.release();
        assert!(
            screens.detached.lock().unwrap().is_empty(),
            "it was there before"
        );

        let screens = Arc::new(FakeScreens {
            on_attach: true,
            ..Default::default()
        });
        let mut v = VirtualMonitor::new(screens.clone());
        v.ensure(&MODE).unwrap();
        v.ensure(&MODE).unwrap();
        v.release();
        assert_eq!(*screens.detached.lock().unwrap(), ["DISPLAY2"]);
    }
}
