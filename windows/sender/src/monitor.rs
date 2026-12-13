//! What the session needs to know about the streamed monitor, without the
//! Win32 calls that find or create it (`display`). No Windows API, so it
//! unit-tests anywhere.

use anyhow::{Context, Result};

use crate::desktop::OutputMode;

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
/// the monitor exists (`connected`), and the driver is OpenDisplay's
/// (`owned`). Asked before anything attaches, resizes or detaches it.
pub fn virtual_gate(extend: bool, connected: bool, owned: bool) -> anyhow::Result<()> {
    if !extend {
        anyhow::bail!("{NO_EXTEND_WHY}");
    }
    if !connected {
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
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(virtual_gate(true, true, true).is_ok());
        let why = |e: bool, c: bool, o: bool| format!("{:#}", virtual_gate(e, c, o).unwrap_err());
        assert!(why(true, true, false).contains("another app"));
        assert!(why(true, false, false).contains("install it"));
        assert!(why(false, true, true).contains("Windows on Arm"));
    }
}
