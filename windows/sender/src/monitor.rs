//! What the session needs to know about the streamed monitor, without the
//! Win32 calls that find or create it (`display`). No Windows API, so it
//! unit-tests anywhere.

use anyhow::{Context, Result, bail};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

/// Why Extend waits on a PC without the driver (the start of the reason).
pub const NO_DRIVER: &str = "Extend needs the virtual display driver";

/// Whether the bundled driver's monitors may be used: this build extends,
/// there is one (`connected` counts them, attached to the desktop or not),
/// and each belongs to a device OpenDisplay installed (`owned`). Asked
/// before anything attaches, resizes or detaches one. Which of several a
/// session takes is `VirtualMonitor`'s business (`Claims`).
pub fn virtual_gate(extend: bool, connected: usize, owned: bool) -> anyhow::Result<()> {
    if !extend {
        anyhow::bail!("{NO_EXTEND_WHY}");
    }
    if connected == 0 {
        anyhow::bail!(
            "{NO_DRIVER}: install it (Install Driver... in the OpenDisplay window, or \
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
    Ok(())
}

/// Why a session finds no virtual monitor when every one is another
/// session's (the start of `all_in_use`).
pub const ALL_IN_USE: &str = "every virtual screen is in use by another device";

/// `ALL_IN_USE`, and what to do about it with `screens` virtual screens.
pub fn all_in_use(screens: usize) -> String {
    if screens >= MAX_SCREENS {
        format!("{ALL_IN_USE} ({MAX_SCREENS} is the most): disconnect a device, or mirror a screen")
    } else {
        format!(
            "{ALL_IN_USE}: add one with `od-sender install-driver --screens <number>`, or \
             mirror a screen"
        )
    }
}

/// The devices whose monitor a session of this process streams, so that two
/// sessions never take the same one, and the lock under which a session
/// changes the display configuration (one change at a time).
#[derive(Default)]
pub struct Claims {
    devices: Mutex<Vec<String>>,
    /// The mode each claimed monitor was last given, by device.
    wanted: Mutex<Vec<Wanted>>,
    changing: Mutex<()>,
}

/// A claimed monitor and the mode and scaling its session gave it.
#[derive(Clone)]
struct Wanted {
    device: String,
    path: String,
    mode: (u32, u32, u32),
    percent: u32,
}

impl Claims {
    fn devices(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.devices.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wanted(&self) -> std::sync::MutexGuard<'_, Vec<Wanted>> {
        self.wanted.lock().unwrap_or_else(|e| e.into_inner())
    }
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

/// How much larger Windows draws the pointer on a monitor at `monitor_dpi`
/// than the cursor's own image: cursors are made for the system DPI and
/// scaled with each monitor's (a 32-pixel arrow is 64 pixels on a 200%
/// screen). Never below its own size.
pub fn pointer_scale(monitor_dpi: u32, system_dpi: u32) -> f64 {
    (f64::from(monitor_dpi) / f64::from(system_dpi.max(1))).max(1.0)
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

/// The most virtual screens `install-driver --screens` sets up.
pub const MAX_SCREENS: usize = 4;

/// How many devices an install creates: with `ours` devices in its scope
/// and `want` screens asked for (0: none in particular). Always one when
/// there is none; never fewer than there are (it only adds).
pub fn devices_to_create(ours: usize, want: usize) -> usize {
    want.clamp(1, MAX_SCREENS).saturating_sub(ours)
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
    /// The device paths of the bundled driver's connected monitors, on the
    /// desktop or not.
    fn connected(&self) -> Vec<String>;
    /// Ask Windows to put the monitor at `device_path` on the desktop;
    /// `loud` logs failures as warnings.
    fn attach(&self, device_path: &str, mode: &OutputMode, loud: bool);
    fn modes(&self, device_name: &str) -> Vec<(u32, u32, u32)>;
    fn set_mode(&self, device_name: &str, w: u32, h: u32, hz: u32) -> Result<()>;
    /// Give several monitors their modes, (name, (width, height, hz)), in
    /// one change of the display configuration where that can be done.
    fn set_modes(&self, modes: &[(String, (u32, u32, u32))]) -> Result<()> {
        for (name, (w, h, hz)) in modes {
            self.set_mode(name, *w, *h, *hz)?;
        }
        Ok(())
    }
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

/// Where a lookup found the target.
enum Seen {
    Here(Monitor),
    /// Connected, not on the desktop.
    Off,
    /// No longer connected (a driver restart gives a new path), or another
    /// device's monitor has its path.
    Gone,
    /// Windows gave no answer (no monitors, or no owner).
    Unread,
}

/// The bundled driver's monitor (MTT Virtual Display Driver, installed by
/// `install-driver`), attached to the desktop for the session: extended
/// (Win+P "Extend"), sized to the receiver's desktop and scaled like it.
///
/// Every change, the attach included, goes to one target: a monitor of a
/// device OpenDisplay installed, known by device and path (Windows hands a
/// freed `\\.\DISPLAYn` name to the next monitor, so the name is looked up
/// again before each change). Only a target this run attached is detached.
/// If another device's monitor has the target's path, the target is
/// dropped, with the right to detach it, and nothing is changed. A lookup
/// Windows does not answer is tried again and then refused, but the target
/// and that right are kept.
///
/// With several sessions in one process (a device each), each takes the
/// monitor of another device of ours: `claims` is shared between them, and
/// `prefer` keeps a receiver on the same monitor from run to run, so
/// Windows finds the place the user gave it.
pub struct VirtualMonitor<S: Screens> {
    screens: S,
    target: Option<Target>,
    claims: Arc<Claims>,
    prefer: Option<usize>,
}

impl<S: Screens> VirtualMonitor<S> {
    pub fn new(screens: S) -> Self {
        Self::sharing(screens, Arc::default(), None)
    }

    /// One of several in this process. `prefer`: which of our devices'
    /// monitors to take when it is free (counted in the order of their
    /// device ids), else the first free one.
    pub fn sharing(screens: S, claims: Arc<Claims>, prefer: Option<usize>) -> Self {
        Self {
            screens,
            target: None,
            claims,
            prefer,
        }
    }

    /// Our devices' connected monitors, (device, path), in a stable order.
    fn owned(&self) -> Vec<(String, String)> {
        let mut owned: Vec<(String, String)> = self
            .screens
            .connected()
            .into_iter()
            .filter_map(|path| Some((self.screens.owner(&path)?, path)))
            .collect();
        owned.sort();
        owned
    }

    /// Take a monitor no other session has: the preferred one, else the
    /// first. Its device is this session's until `unclaim`.
    fn claim(&self) -> Option<Target> {
        let owned = self.owned();
        let mut taken = self.claims.devices();
        let free = |d: &str| !taken.iter().any(|t| t == d);
        let (device, path) = self
            .prefer
            .and_then(|i| owned.get(i))
            .filter(|(d, _)| free(d))
            .or_else(|| owned.iter().find(|(d, _)| free(d)))?
            .clone();
        taken.push(device.clone());
        Some(Target {
            device,
            path,
            attached: true,
        })
    }

    fn unclaim(&self, device: &str) {
        self.claims.devices().retain(|d| d != device);
        self.claims.wanted().retain(|w| w.device != device);
    }

    /// Give this session's monitor its mode, and the other sessions'
    /// monitors theirs in the same change: Windows puts a virtual monitor
    /// whose mode is not stated back to the driver's first mode when
    /// another one changes. Their scaling goes with their mode, so it is
    /// set again too.
    fn set_mode(&self, t: &Target, name: &str, mode: (u32, u32, u32)) -> Result<()> {
        let others: Vec<Wanted> = self
            .claims
            .wanted()
            .iter()
            .filter(|w| w.device != t.device)
            .filter(|w| self.screens.owner(&w.path).as_deref() == Some(w.device.as_str()))
            .cloned()
            .collect();
        let name_of = |path: &str| {
            let all = self.screens.monitors();
            let m = all.into_iter().find(|m| m.device_path == path)?;
            Some(m.device_name)
        };
        let mut modes = vec![(name.to_string(), mode)];
        for o in &others {
            if let Some(n) = name_of(&o.path) {
                modes.push((n, o.mode));
            }
        }
        self.screens.set_modes(&modes)?;
        for o in &others {
            if let Some(n) = name_of(&o.path)
                && let Err(e) = self.screens.set_scaling(&n, o.percent)
            {
                warn!("{e:#}");
            }
        }
        Ok(())
    }

    /// Give the target up, and its device to the other sessions.
    fn forget(&mut self) {
        if let Some(t) = self.target.take() {
            self.unclaim(&t.device);
        }
    }

    fn look(&self, t: &Target) -> Seen {
        let all = self.screens.monitors();
        if all.is_empty() {
            return Seen::Unread;
        }
        let Some(m) = all.into_iter().find(|m| m.device_path == t.path) else {
            return match self.screens.connected().contains(&t.path) {
                true => Seen::Off,
                false => Seen::Gone,
            };
        };
        match self.screens.owner(&t.path) {
            Some(d) if d == t.device => Seen::Here(m),
            Some(_) => Seen::Gone,
            None => Seen::Unread,
        }
    }

    /// `look`, asked again a few times while the answer may be a failed
    /// read.
    fn find(&self, t: &Target) -> Seen {
        let mut seen = self.look(t);
        for _ in 0..3 {
            if matches!(seen, Seen::Here(_)) {
                break;
            }
            self.screens.settle(Duration::from_millis(100));
            seen = self.look(t);
        }
        seen
    }

    /// The target as it is now. A changed identity drops it.
    fn current(&mut self) -> Result<Monitor> {
        let t = self.target.clone().context("no virtual monitor")?;
        match self.find(&t) {
            Seen::Here(m) => Ok(m),
            Seen::Gone => {
                self.forget();
                bail!("the virtual monitor went away or was replaced; OpenDisplay leaves it alone")
            }
            Seen::Off => bail!("the virtual monitor left the desktop"),
            Seen::Unread => bail!("Windows did not say where the virtual monitor is"),
        }
    }

    /// Take a free monitor of ours and attach it, waiting for it: right
    /// after a driver (re)install it can take a few seconds to become
    /// available. The monitor returned is claimed.
    fn attach(&mut self, mode: &OutputMode) -> Result<Target> {
        info!("attaching the virtual monitor");
        for round in 0..8 {
            let Some(t) = self.claim() else {
                // Every one is another session's (it took the last one
                // since `available`): nothing to wait for.
                let owned = self.owned().len();
                if owned > 0 {
                    bail!("{}", all_in_use(owned));
                }
                // None yet: right after an install the driver needs time.
                self.screens.settle(Duration::from_secs(2));
                continue;
            };
            if let Seen::Here(_) = self.look(&t) {
                // On the desktop already: not this run's to take off.
                return Ok(Target {
                    attached: false,
                    ..t
                });
            }
            self.screens.attach(&t.path, mode, round == 0);
            for _ in 0..10 {
                if let Seen::Here(_) = self.look(&t) {
                    return Ok(t);
                }
                self.screens.settle(Duration::from_millis(200));
            }
            self.unclaim(&t.device);
        }
        bail!(
            "the virtual monitor did not join the desktop within 15 s. Try Win+P > Extend, \
             then check Settings > Display; `od-sender monitors` lists what Windows sees"
        )
    }
}

impl<S: Screens> Drop for VirtualMonitor<S> {
    fn drop(&mut self) {
        self.forget();
    }
}

impl<S: Screens> DisplayBackend for VirtualMonitor<S> {
    fn ensure(&mut self, mode: &OutputMode) -> Result<Monitor> {
        self.available()?;
        let claims = self.claims.clone();
        let _changing = claims.changing.lock().unwrap_or_else(|e| e.into_inner());
        let seen = self.target.as_ref().map(|t| self.find(t));
        if let Some(Seen::Gone) = seen {
            self.forget();
            bail!("the virtual monitor went away or was replaced; OpenDisplay leaves it alone");
        }
        // A monitor that joins the desktop also costs the others their
        // mode: state every mode once it is there.
        let joined = !matches!(seen, Some(Seen::Here(_)));
        match seen {
            // Taken off the desktop (Win+P): this run attaches it again.
            Some(Seen::Off) => {
                self.forget();
                self.target = Some(self.attach(mode)?);
            }
            None => self.target = Some(self.attach(mode)?),
            _ => {}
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
        let percent = (mode.scale * 100.0).round() as u32;
        let now = self.current()?;
        if let Some(t) = self.target.clone() {
            if joined || now.size() != (w, h) {
                self.set_mode(&t, &now.device_name, (w, h, mode.hz))?;
            }
            let mut wanted = self.claims.wanted();
            wanted.retain(|o| o.device != t.device);
            wanted.push(Wanted {
                device: t.device,
                path: t.path,
                mode: (w, h, mode.hz),
                percent,
            });
        }
        let name = self.current()?.device_name;
        if let Err(e) = self.screens.set_scaling(&name, percent) {
            warn!("{e:#}");
        }
        self.screens.settle(Duration::from_millis(300));
        self.current()
    }
    fn release(&mut self) {
        let Some(t) = self.target.clone().filter(|t| t.attached) else {
            self.forget();
            return;
        };
        let claims = self.claims.clone();
        let _changing = claims.changing.lock().unwrap_or_else(|e| e.into_inner());
        // An unanswered lookup or a failed detach keeps the target, so the
        // next release (or session) still takes it off.
        match self.find(&t) {
            Seen::Here(m) => match self.screens.detach(&m.device_name) {
                Ok(()) => self.forget(),
                Err(e) => warn!("{e:#}"),
            },
            Seen::Off | Seen::Gone => self.forget(),
            Seen::Unread => {
                warn!("Windows did not say where the virtual monitor is; detaching it later")
            }
        }
    }
    fn available(&self) -> Result<()> {
        self.screens.gate()?;
        if self.target.is_some() {
            return Ok(());
        }
        // An empty list (Windows gave none) is no reason to refuse:
        // `ensure` waits for the monitor.
        let owned = self.owned();
        let taken = self.claims.devices();
        if !owned.is_empty() && owned.iter().all(|(d, _)| taken.contains(d)) {
            bail!("{}", all_in_use(owned.len()));
        }
        Ok(())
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
        // Several monitors of ours: one for each device streamed to.
        assert!(virtual_gate(true, 2, true).is_ok());
        assert!(why(true, 2, false).contains("another app"));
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
    fn the_pointer_is_drawn_at_the_screens_scaling() {
        assert_eq!(pointer_scale(192, 96), 2.0);
        assert_eq!(pointer_scale(96, 96), 1.0);
        // A PC at 150% sends a 200% screen a third larger pointer.
        assert!((pointer_scale(192, 144) - 4.0 / 3.0).abs() < 1e-9);
        assert_eq!(pointer_scale(96, 144), 1.0);
        assert_eq!(pointer_scale(192, 0), 192.0);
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
    fn an_install_adds_screens_and_never_removes_one() {
        // A first install, and a repair: one device, as before.
        assert_eq!(devices_to_create(0, 0), 1);
        assert_eq!(devices_to_create(1, 0), 0);
        // A second screen for a second device.
        assert_eq!(devices_to_create(1, 2), 1);
        assert_eq!(devices_to_create(0, 3), 3);
        // Fewer asked for than there are: they stay.
        assert_eq!(devices_to_create(3, 2), 0);
        assert_eq!(devices_to_create(1, 99), MAX_SCREENS - 1);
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
        /// Monitors given a mode (by path), in order.
        resized: Vec<String>,
        /// Changes that broke the invariant, judged when they were made.
        broken: Vec<String>,
        /// The next this many monitor lists, and owner lookups, fail.
        failed_lists: u32,
        failed_owners: u32,
        /// Another app's monitor that shows up while ours is attached.
        appears_on_attach: Option<(String, String)>,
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

    fn take(n: &mut u32) -> bool {
        let t = *n > 0;
        *n = n.saturating_sub(1);
        t
    }

    impl Screens for FakePc {
        fn monitors(&self) -> Vec<Monitor> {
            let mut pc = self.0.lock().unwrap();
            if take(&mut pc.failed_lists) {
                return Vec::new();
            }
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
        fn connected(&self) -> Vec<String> {
            let mut pc = self.0.lock().unwrap();
            if take(&mut pc.failed_lists) {
                return Vec::new();
            }
            pc.mons.iter().map(|m| m.1.clone()).collect()
        }
        fn attach(&self, path: &str, _: &OutputMode, _: bool) {
            let mut pc = self.0.lock().unwrap();
            if let Some((device, p)) = pc.appears_on_attach.take() {
                pc.mons.insert(0, (device, p, String::new(), false));
            }
            if !pc.owns(path) {
                pc.broken.push(format!("attached {path}"));
            }
            let free = (2..9)
                .map(|n| format!("DISPLAY{n}"))
                .find(|n| !pc.mons.iter().any(|m| m.3 && m.2 == *n));
            if let Some(m) = pc.mons.iter_mut().find(|m| !m.3 && m.1 == path) {
                m.3 = true;
                m.2 = free.unwrap();
                pc.attached_by_us.push(path.to_string());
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
            pc.resized.push(path);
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
            let mut pc = self.0.lock().unwrap();
            if take(&mut pc.failed_owners) {
                return None;
            }
            let m = pc.mons.iter().find(|m| m.1 == path)?;
            pc.owned.contains(&m.0).then(|| m.0.clone())
        }
        fn gate(&self) -> Result<()> {
            let pc = self.0.lock().unwrap();
            let owned = pc.mons.iter().all(|m| pc.owned.contains(&m.0));
            virtual_gate(true, pc.mons.len(), owned)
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

    fn our_monitor_on_the_desktop(pc: &FakePc) -> bool {
        pc.0.lock().unwrap().mons.iter().any(|m| m.0 == "A" && m.3)
    }

    fn fresh() -> FakePc {
        FakePc::with(|pc| {
            pc.owned = vec!["A".into()];
            pc.mons = vec![("A".into(), mtt("A", 1), String::new(), false)];
        })
    }

    #[test]
    fn failed_reads_do_not_cost_the_right_to_detach_our_monitor() {
        // A blip (tried again), and an outage that refuses the session.
        for (lists, owners) in [(1, 0), (0, 1), (20, 0), (0, 20)] {
            let pc = fresh();
            let mut v = VirtualMonitor::new(pc.clone());
            v.ensure(&MODE).unwrap();
            {
                let mut pc = pc.0.lock().unwrap();
                (pc.failed_lists, pc.failed_owners) = (lists, owners);
            }
            let r = v.ensure(&MODE);
            assert_eq!(r.is_err(), lists + owners > 3, "{lists} {owners}: {r:?}");
            {
                let mut pc = pc.0.lock().unwrap();
                (pc.failed_lists, pc.failed_owners) = (0, 0);
            }
            v.release();
            assert!(!our_monitor_on_the_desktop(&pc), "{lists} {owners}");
            assert!(broken(&pc).is_empty(), "{:?}", broken(&pc));
        }
    }

    #[test]
    fn the_attach_goes_to_our_monitor_when_another_appears_meanwhile() {
        let pc = fresh();
        pc.0.lock().unwrap().appears_on_attach = Some(("B".into(), mtt("B", 1)));
        let mut v = VirtualMonitor::new(pc.clone());
        let m = v.ensure(&MODE).unwrap();
        assert_eq!(m.device_path, mtt("A", 1));
        assert!(broken(&pc).is_empty(), "{:?}", broken(&pc));
        // Another app's monitor that sits first is not attached either.
        let pc = FakePc::with(|pc| {
            pc.owned = vec!["A".into()];
            pc.mons = vec![
                ("B".into(), mtt("B", 1), String::new(), false),
                ("A".into(), mtt("A", 1), String::new(), false),
            ];
        });
        let mut v = VirtualMonitor::new(pc.clone());
        v.attach(&MODE).unwrap();
        assert!(broken(&pc).is_empty(), "{:?}", broken(&pc));
    }

    /// Two of our devices, a monitor each, nothing on the desktop.
    fn two_screens() -> FakePc {
        FakePc::with(|pc| {
            pc.owned = vec!["A".into(), "B".into()];
            pc.mons = vec![
                ("A".into(), mtt("A", 1), String::new(), false),
                ("B".into(), mtt("B", 1), String::new(), false),
            ];
        })
    }

    #[test]
    fn two_sessions_take_a_monitor_each_and_give_it_back() {
        let pc = two_screens();
        let claims = Arc::<Claims>::default();
        let mut first = VirtualMonitor::sharing(pc.clone(), claims.clone(), None);
        let mut second = VirtualMonitor::sharing(pc.clone(), claims.clone(), None);
        let mut third = VirtualMonitor::sharing(pc.clone(), claims.clone(), None);
        let a = first.ensure(&MODE).unwrap();
        let b = second.ensure(&MODE).unwrap();
        assert_eq!((a.device_path, b.device_path), (mtt("A", 1), mtt("B", 1)));
        // Asked again, each keeps its own.
        assert_eq!(first.ensure(&MODE).unwrap().device_path, mtt("A", 1));
        // No third monitor: refused before anything is dialed or changed.
        let why = format!("{:#}", third.available().unwrap_err());
        assert!(why.contains(ALL_IN_USE) && why.contains("add one"), "{why}");
        // Taken between `available` and the attach: refused at once, not
        // waited for like a driver that is not ready.
        let why = format!("{:#}", third.attach(&MODE).unwrap_err());
        assert!(why.contains(ALL_IN_USE), "{why}");
        // A session that ends detaches only its own and frees it.
        first.release();
        assert_eq!(pc.0.lock().unwrap().detached, [mtt("A", 1)]);
        assert_eq!(third.ensure(&MODE).unwrap().device_path, mtt("A", 1));
        drop(second);
        let fourth = VirtualMonitor::sharing(pc.clone(), claims, None);
        assert!(
            fourth.available().is_ok(),
            "a dropped session frees its monitor"
        );
        assert!(broken(&pc).is_empty(), "{:?}", broken(&pc));
    }

    #[test]
    fn at_the_most_screens_none_is_offered_to_add() {
        assert!(all_in_use(MAX_SCREENS - 1).contains("install-driver --screens"));
        let full = all_in_use(MAX_SCREENS);
        assert!(full.starts_with(ALL_IN_USE) && !full.contains("install-driver"));
    }

    #[test]
    fn a_monitor_that_joins_states_the_modes_of_the_others_again() {
        let pc = two_screens();
        let claims = Arc::<Claims>::default();
        let mut first = VirtualMonitor::sharing(pc.clone(), claims.clone(), None);
        let mut second = VirtualMonitor::sharing(pc.clone(), claims.clone(), None);
        first.ensure(&MODE).unwrap();
        assert_eq!(pc.0.lock().unwrap().resized, [mtt("A", 1)]);
        // The second joins: its mode, and the first one's again.
        second.ensure(&MODE).unwrap();
        let resized = pc.0.lock().unwrap().resized.split_off(1);
        assert_eq!(resized, [mtt("B", 1), mtt("A", 1)]);
        // Nothing changed: nothing is set.
        first.ensure(&MODE).unwrap();
        second.ensure(&MODE).unwrap();
        assert_eq!(pc.0.lock().unwrap().resized.len(), 1);
        // A session that ended has no mode to state.
        first.release();
        drop(second);
        let mut third = VirtualMonitor::sharing(pc.clone(), claims, None);
        third.ensure(&MODE).unwrap();
        assert_eq!(pc.0.lock().unwrap().resized.split_off(1), [mtt("A", 1)]);
        assert!(broken(&pc).is_empty(), "{:?}", broken(&pc));
    }

    #[test]
    fn a_receiver_keeps_its_monitor_from_run_to_run() {
        let pc = two_screens();
        let claims = Arc::<Claims>::default();
        // The second monitor is asked for first, and is free.
        let mut ipad = VirtualMonitor::sharing(pc.clone(), claims.clone(), Some(1));
        assert_eq!(ipad.ensure(&MODE).unwrap().device_path, mtt("B", 1));
        // Asked for by another session too: it takes the free one instead.
        let mut mini = VirtualMonitor::sharing(pc.clone(), claims.clone(), Some(1));
        assert_eq!(mini.ensure(&MODE).unwrap().device_path, mtt("A", 1));
        // A monitor that does not exist (a device was removed): the first free.
        ipad.release();
        let mut other = VirtualMonitor::sharing(pc.clone(), claims, Some(7));
        assert_eq!(other.ensure(&MODE).unwrap().device_path, mtt("B", 1));
    }

    #[test]
    fn a_device_that_is_no_longer_ours_is_not_detached() {
        let pc = fresh();
        let mut v = VirtualMonitor::new(pc.clone());
        v.ensure(&MODE).unwrap();
        // The same path, now another device's (a recycled instance).
        pc.0.lock().unwrap().mons[0].0 = "B".into();
        pc.0.lock().unwrap().owned.push("B".into());
        assert!(v.ensure(&MODE).is_err());
        v.release();
        assert!(pc.0.lock().unwrap().detached.is_empty());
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
                let event = rng.below(10);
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
                    // Windows does not answer a few times.
                    8 => {
                        let mut pc = pc.0.lock().unwrap();
                        pc.failed_lists = rng.below(5) as u32;
                        pc.failed_owners = rng.below(5) as u32;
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

    /// Sessions, failed reads, another app's monitor coming and going, Win+P
    /// and name swaps, in any order, with our monitor keeping its identity:
    /// once Windows answers again, ending the session takes our monitor off
    /// the desktop. Nothing of another app is touched meanwhile.
    #[test]
    fn our_monitor_leaves_the_desktop_in_any_order_of_events() {
        for seed in 1..=300u64 {
            let mut rng = crate::Rng::new(seed);
            let pc = fresh();
            let mut v = VirtualMonitor::new(pc.clone());
            let mut log = Vec::new();
            for step in 0..30 {
                let event = rng.below(7);
                log.push(event);
                let mut p = pc.0.lock().unwrap();
                match event {
                    0 | 1 => {
                        drop(p);
                        let _ = ensure_checked(&mut v, &pc);
                    }
                    2 => {
                        drop(p);
                        v.release();
                    }
                    3 => {
                        p.failed_lists = rng.below(6) as u32;
                        p.failed_owners = rng.below(6) as u32;
                    }
                    4 => {
                        p.mons.retain(|m| m.0 != "B");
                        let on = rng.below(2) == 0;
                        p.mons
                            .push(("B".into(), mtt("B", step), "DISPLAY7".into(), on));
                    }
                    5 => p.mons.retain(|m| m.0 != "B"),
                    _ => {
                        if let Some(m) = p.mons.iter_mut().find(|m| m.0 == "A") {
                            m.3 = false;
                        }
                    }
                }
            }
            {
                let mut p = pc.0.lock().unwrap();
                (p.failed_lists, p.failed_owners) = (0, 0);
            }
            v.release();
            assert!(
                !our_monitor_on_the_desktop(&pc),
                "seed {seed}, events {log:?}: {:?}",
                pc.0.lock().unwrap()
            );
            assert!(
                broken(&pc).is_empty(),
                "seed {seed}, events {log:?}: {:?}",
                broken(&pc)
            );
        }
    }
}
