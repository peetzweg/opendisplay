//! The virtual display as a RandR output: a mode named after the receiver
//! (`od-xxxxxx`) on a disconnected connector, driven by a spare CRTC. The
//! window manager and panels see an ordinary monitor. The mode name is the
//! marker `clean` and a restarted sender look for.

use std::cell::Cell;

use anyhow::{Context, Result, bail};
use tracing::{debug, warn};
use x11rb::connection::Connection;
use x11rb::protocol::randr::{
    self, ConnectionExt as _, GetScreenResourcesCurrentReply, ModeFlag, ModeInfo, Rotation,
    SetConfig,
};
use x11rb::protocol::xproto::{ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

use crate::backend::{LayoutRect, Position, Unplaceable, place};

/// Mode names this sender creates start with this (the lock names do too).
pub const PREFIX: &str = "od-";

/// CVT timings for `width`x`height` at `hz` (VESA CVT 1.1, normal blanking),
/// as `cvt` and `xrandr --newmode` use them. The width is rounded up to a
/// multiple of 8, as `cvt` does.
pub fn cvt(width: u32, height: u32, hz: f64) -> ModeInfo {
    const GRAN: i64 = 8;
    const MIN_V_PORCH: i64 = 3;
    const MIN_VSYNC_BP: f64 = 550.0;
    const HSYNC_PCT: i64 = 8;
    const CLOCK_STEP: i64 = 250;
    const C_PRIME: f64 = 30.0;
    const M_PRIME: f64 = 300.0;

    let hdisplay = (width as i64 + GRAN - 1) / GRAN * GRAN;
    let vdisplay = height as i64;
    let hz = if hz.is_finite() && hz >= 1.0 {
        hz
    } else {
        60.0
    };
    let vsync = if vdisplay % 3 == 0 && vdisplay * 4 / 3 == hdisplay {
        4
    } else if vdisplay % 9 == 0 && vdisplay * 16 / 9 == hdisplay {
        5
    } else if vdisplay % 10 == 0 && vdisplay * 16 / 10 == hdisplay {
        6
    } else if (vdisplay % 4 == 0 && vdisplay * 5 / 4 == hdisplay)
        || (vdisplay % 9 == 0 && vdisplay * 15 / 9 == hdisplay)
    {
        7
    } else {
        10
    };
    let hperiod = (1_000_000.0 / hz - MIN_VSYNC_BP) / (vdisplay + MIN_V_PORCH) as f64;
    let vsync_bp = ((MIN_VSYNC_BP / hperiod) as i64 + 1).max(vsync + MIN_V_PORCH);
    let vtotal = vdisplay + vsync_bp + MIN_V_PORCH;
    let blank_pct = (C_PRIME - M_PRIME * hperiod / 1000.0).max(20.0);
    let mut hblank = (hdisplay as f64 * blank_pct / (100.0 - blank_pct)) as i64;
    hblank -= hblank % (2 * GRAN);
    let htotal = hdisplay + hblank;
    let hsync_end = hdisplay + hblank / 2;
    let mut hsync_start = hsync_end - htotal * HSYNC_PCT / 100;
    hsync_start += GRAN - hsync_start % GRAN;
    let vsync_start = vdisplay + MIN_V_PORCH;
    let mut clock = (htotal as f64 * 1000.0 / hperiod) as i64;
    clock -= clock % CLOCK_STEP;
    ModeInfo {
        id: 0,
        width: hdisplay as u16,
        height: vdisplay as u16,
        dot_clock: (clock * 1000) as u32,
        hsync_start: hsync_start as u16,
        hsync_end: hsync_end as u16,
        htotal: htotal as u16,
        hskew: 0,
        vsync_start: vsync_start as u16,
        vsync_end: (vsync_start + vsync) as u16,
        vtotal: vtotal as u16,
        name_len: 0,
        mode_flags: ModeFlag::HSYNC_NEGATIVE | ModeFlag::VSYNC_POSITIVE,
    }
}

pub fn refresh_of(m: &ModeInfo) -> f64 {
    let dots = m.htotal as f64 * m.vtotal as f64;
    if dots > 0.0 {
        m.dot_clock as f64 / dots
    } else {
        0.0
    }
}

/// Where a virtual display ended up.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub output: randr::Output,
    pub output_name: String,
    pub crtc: randr::Crtc,
    pub mode: randr::Mode,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: f64,
}

/// One connection to the X server for configuration requests.
pub struct Randr {
    pub conn: RustConnection,
    pub root: Window,
    pub screen: usize,
    /// Screen size in mm per pixel at connect time, kept when resizing so
    /// the DPI the desktop reports does not change.
    mm_per_px: (f64, f64),
    /// Room the screen had beyond the other outputs when this connection
    /// first lit a display ([`spare`]); teardown keeps it.
    spare: Cell<Option<(i32, i32)>>,
    /// This connection grew the screen; teardown shrinks only then.
    grew: Cell<bool>,
    /// Nesting depth of [`Grab`]s on this connection.
    grabs: Cell<u32>,
}

/// The server grab, held while alive: no other client changes the
/// configuration between our check and our set (xrandr does the same).
/// Nested grabs share the outermost one; the last drop ungrabs, on error
/// paths and unwinding too.
struct Grab<'a>(&'a Randr);

impl Drop for Grab<'_> {
    fn drop(&mut self) {
        let n = self.0.grabs.get() - 1;
        self.0.grabs.set(n);
        if n == 0 {
            let _ = self.0.conn.ungrab_server();
            let _ = self.0.conn.flush();
        }
    }
}

/// The resources and the names of their modes.
struct Snapshot {
    res: GetScreenResourcesCurrentReply,
}

impl Snapshot {
    fn mode_names(&self) -> impl Iterator<Item = (&ModeInfo, &str)> {
        let mut off = 0usize;
        self.res.modes.iter().map(move |m| {
            // A short name list from a broken server gives empty names.
            let n = self.res.names.get(off..off + m.name_len as usize);
            off += m.name_len as usize;
            (m, n.and_then(|n| std::str::from_utf8(n).ok()).unwrap_or(""))
        })
    }

    fn mode_named(&self, name: &str) -> Option<&ModeInfo> {
        self.mode_names().find(|(_, n)| *n == name).map(|(m, _)| m)
    }

    fn mode_name(&self, id: randr::Mode) -> Option<&str> {
        self.mode_names().find(|(m, _)| m.id == id).map(|(_, n)| n)
    }
}

impl Randr {
    pub fn connect(display: Option<&str>) -> Result<Self> {
        let (conn, screen) = x11rb::connect(display).context("connecting to the X server")?;
        let s = &conn.setup().roots[screen];
        let root = s.root;
        let mm_per_px = (
            per_px(s.width_in_millimeters, s.width_in_pixels),
            per_px(s.height_in_millimeters, s.height_in_pixels),
        );
        let v = conn
            .randr_query_version(1, 3)?
            .reply()
            .context("the X server has no RandR extension")?;
        if (v.major_version, v.minor_version) < (1, 3) {
            bail!(
                "RandR {}.{} is too old; od-sender needs 1.3",
                v.major_version,
                v.minor_version
            );
        }
        Ok(Self {
            conn,
            root,
            screen,
            mm_per_px,
            spare: Cell::new(None),
            grew: Cell::new(false),
            grabs: Cell::new(0),
        })
    }

    fn grab(&self) -> Result<Grab<'_>> {
        if self.grabs.get() == 0 {
            self.conn.grab_server()?;
        }
        self.grabs.set(self.grabs.get() + 1);
        Ok(Grab(self))
    }

    fn snapshot(&self) -> Result<Snapshot> {
        let res = self
            .conn
            .randr_get_screen_resources_current(self.root)?
            .reply()?;
        Ok(Snapshot { res })
    }

    fn output_name(&self, o: &randr::GetOutputInfoReply) -> String {
        String::from_utf8_lossy(&o.name).into_owned()
    }

    /// Every active CRTC's rectangle, except `skip`.
    fn layout(&self, snap: &Snapshot, skip: Option<randr::Crtc>) -> Result<Vec<LayoutRect>> {
        let mut out = Vec::new();
        for &c in &snap.res.crtcs {
            if Some(c) == skip {
                continue;
            }
            let i = self
                .conn
                .randr_get_crtc_info(c, snap.res.config_timestamp)?
                .reply()?;
            if i.mode != 0 && i.width > 0 {
                out.push(LayoutRect {
                    x: i.x as i32,
                    y: i.y as i32,
                    width: i.width as i32,
                    height: i.height as i32,
                });
            }
        }
        Ok(out)
    }

    /// Connectors a virtual display could go on: disconnected, off, and
    /// with a CRTC nobody uses. Names only, for `doctor`.
    pub fn free_outputs(&self) -> Result<Vec<String>> {
        let snap = self.snapshot()?;
        Ok(self
            .free(&snap)?
            .into_iter()
            .map(|(_, name, _)| name)
            .collect())
    }

    fn free(&self, snap: &Snapshot) -> Result<Vec<(randr::Output, String, randr::Crtc)>> {
        let ts = snap.res.config_timestamp;
        let mut idle = Vec::new();
        for &c in &snap.res.crtcs {
            let i = self.conn.randr_get_crtc_info(c, ts)?.reply()?;
            if i.mode == 0 && i.outputs.is_empty() {
                idle.push(c);
            }
        }
        let mut out = Vec::new();
        for &o in &snap.res.outputs {
            let info = self.conn.randr_get_output_info(o, ts)?.reply()?;
            if info.connection != randr::Connection::DISCONNECTED || info.crtc != 0 {
                continue;
            }
            if let Some(&c) = info.crtcs.iter().find(|c| idle.contains(c)) {
                out.push((o, self.output_name(&info), c));
            }
        }
        Ok(out)
    }

    /// The display a sender for `name` left on, if it is still on.
    fn existing(&self, snap: &Snapshot, name: &str) -> Result<Option<Placed>> {
        let Some(mode) = snap.mode_named(name).map(|m| m.id) else {
            return Ok(None);
        };
        let ts = snap.res.config_timestamp;
        for &o in &snap.res.outputs {
            let info = self.conn.randr_get_output_info(o, ts)?.reply()?;
            if info.crtc == 0 {
                continue;
            }
            let c = self.conn.randr_get_crtc_info(info.crtc, ts)?.reply()?;
            if c.mode == mode {
                let m = snap.mode_named(name).expect("found above");
                return Ok(Some(Placed {
                    output: o,
                    output_name: self.output_name(&info),
                    crtc: info.crtc,
                    mode,
                    x: c.x as i32,
                    y: c.y as i32,
                    width: c.width as u32,
                    height: c.height as u32,
                    refresh_hz: refresh_of(m),
                }));
            }
        }
        Ok(None)
    }

    /// An enabled output by connector name (`--output`), as it is.
    pub fn find_output(&self, name: &str) -> Result<Placed> {
        let snap = self.snapshot()?;
        let ts = snap.res.config_timestamp;
        let mut names = Vec::new();
        for &o in &snap.res.outputs {
            let info = self.conn.randr_get_output_info(o, ts)?.reply()?;
            let n = self.output_name(&info);
            if n != name {
                if info.crtc != 0 {
                    names.push(n);
                }
                continue;
            }
            if info.crtc == 0 {
                bail!("output {name} is off; turn it on first (xrandr --output {name} --auto)");
            }
            let c = self.conn.randr_get_crtc_info(info.crtc, ts)?.reply()?;
            let refresh = snap
                .res
                .modes
                .iter()
                .find(|m| m.id == c.mode)
                .map_or(60.0, refresh_of);
            return Ok(Placed {
                output: o,
                output_name: n,
                crtc: info.crtc,
                mode: c.mode,
                x: c.x as i32,
                y: c.y as i32,
                width: c.width as u32,
                height: c.height as u32,
                refresh_hz: refresh,
            });
        }
        bail!("no output {name}; enabled outputs: {}", names.join(", "))
    }

    /// Turn on a `width`x`height` display for `name`: reuse one a crashed
    /// sender left on, else take a free connector. Each step runs under a
    /// server grab and checks again inside it, so what is free is still
    /// free when it is taken, without freezing the desktop across retries.
    pub fn create(
        &self,
        name: &str,
        width: u32,
        height: u32,
        hz: f64,
        position: Position,
    ) -> Result<Placed> {
        let free = {
            let _grab = self.grab()?;
            let mut snap = self.snapshot()?;
            if let Some(p) = self.existing(&snap, name)? {
                if !self.plugged(&p)? {
                    debug!("{name} is already on {}; using it", p.output_name);
                    return self.resize(&p, name, width, height, hz);
                }
                // That socket has a monitor now: leave it to the desktop.
                debug!("a monitor is in {}; moving {name} off it", p.output_name);
                self.disable(&p)?;
                snap = self.snapshot()?;
            }
            // A leftover mode that is not on any output (turned off from
            // under a running sender, or by hand).
            if let Some(m) = snap.mode_named(name) {
                self.destroy_mode(m.id).ok();
            }
            self.free(&snap)?
        };
        if free.is_empty() {
            bail!(
                "no free connector for a virtual display: it needs a disconnected output (HDMI, DP, VIRTUAL) and a CRTC no monitor uses. `xrandr` lists them; see the X11 section of the README"
            );
        }
        // A driver may refuse one connector (bandwidth, a clone-only CRTC)
        // and take the next.
        let mut last = None;
        for (output, output_name, crtc) in free {
            match self.enable(
                name,
                output,
                &output_name,
                crtc,
                width,
                height,
                hz,
                matches!(position, Position::At(..)),
                |w, h, others| place(position, w, h, others),
            ) {
                Ok(p) => return Ok(p),
                Err(e) if e.is::<Unplaceable>() => return Err(e),
                Err(e) => {
                    debug!("{output_name}: {e:#}; trying the next free connector");
                    last = Some(e);
                }
            }
        }
        Err(last.expect("at least one connector was tried"))
    }

    /// Give `p` a new size in place (rotation): off, new mode, on again at
    /// the same top-left.
    fn resize(&self, p: &Placed, name: &str, width: u32, height: u32, hz: f64) -> Result<Placed> {
        let c = self.conn.randr_get_crtc_info(p.crtc, 0)?.reply()?;
        let (x, y) = (c.x as i32, c.y as i32);
        let want = cvt(width, height, hz);
        // Turned on again also when rotated: that resets the rotation.
        if (want.width as u32, want.height as u32) == (p.width, p.height)
            && c.rotation == Rotation::ROTATE0
        {
            return Ok(Placed { x, y, ..p.clone() });
        }
        self.disable(p)?;
        self.enable(
            name,
            p.output,
            &p.output_name,
            p.crtc,
            width,
            height,
            hz,
            false,
            |_, _, _| (x, y),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn enable(
        &self,
        name: &str,
        output: randr::Output,
        output_name: &str,
        crtc: randr::Crtc,
        width: u32,
        height: u32,
        hz: f64,
        // `at` is a fixed `--position x,y`, not one worked out from others.
        fixed: bool,
        at: impl FnOnce(i32, i32, &[LayoutRect]) -> (i32, i32),
    ) -> Result<Placed> {
        let mode_info = ModeInfo {
            name_len: name.len() as u16,
            ..cvt(width, height, hz)
        };
        let (w, h) = (mode_info.width as u32, mode_info.height as u32);
        let refresh_hz = refresh_of(&mode_info);
        let _grab = self.grab()?;
        let snap = self.snapshot()?;
        // Inside the grab: the connector and CRTC must still be idle (a
        // resize turned ours off first).
        self.still_usable(&snap, output, crtc)
            .with_context(|| format!("taking {output_name}"))?;
        let others = self.layout(&snap, Some(crtc))?;
        // Before anything is created: a refusal leaves the server as it was.
        let (x, y) = at(w as i32, h as i32, &others);
        if x < 0 || y < 0 {
            return Err(Unplaceable(format!(
                "{w}x{h} at {x},{y}: X11 screens start at 0,0, so nothing goes left of or above the desktop; use --position auto-right or auto-down"
            ))
            .into());
        }
        let mut rects = others.clone();
        rects.push(LayoutRect {
            x,
            y,
            width: w as i32,
            height: h as i32,
        });
        let now = self.screen_size()?;
        let want = grown(now, bbox(&rects));
        let range = self.conn.randr_get_screen_size_range(self.root)?.reply()?;
        let max = (range.max_width as i32, range.max_height as i32);
        if want.0 > max.0 || want.1 > max.1 {
            let why = format!(
                "{w}x{h} at {x},{y}: the X screen would be {}x{}, more than its maximum {}x{}",
                want.0, want.1, max.0, max.1
            );
            // Room other outputs take, or this orientation needs, may come
            // back: then the session redials.
            if never_fits((w as i32, h as i32), fixed.then_some((x, y)), max) {
                return Err(Unplaceable(why).into());
            }
            bail!(why);
        }
        if self.spare.get().is_none() {
            self.spare.set(Some(spare(now, bbox(&others))));
        }
        let mode = self
            .conn
            .randr_create_mode(self.root, mode_info, name.as_bytes())?
            .reply()
            .with_context(|| format!("creating mode {name} ({w}x{h})"))?
            .mode;
        let undo = |e: anyhow::Error| {
            let _ = self.conn.randr_delete_output_mode(output, mode);
            let _ = self.conn.randr_destroy_mode(mode);
            let _ = self.conn.flush();
            e
        };
        self.conn
            .randr_add_output_mode(output, mode)?
            .check()
            .with_context(|| format!("adding mode {name} to {output_name}"))
            .map_err(undo)?;
        if want != now {
            self.set_screen_size(want.0, want.1).map_err(undo)?;
            self.grew.set(true);
        }
        // Any failure from here puts the screen back to its size before.
        let unfit = |e: anyhow::Error| {
            if want != now {
                if let Err(e) = self.set_screen_size(now.0, now.1) {
                    warn!("putting the X screen back to {}x{}: {e:#}", now.0, now.1);
                }
            }
            undo(e)
        };
        let ts = self.snapshot().map_err(unfit)?.res.config_timestamp;
        let r = self
            .conn
            .randr_set_crtc_config(
                crtc,
                x11rb::CURRENT_TIME,
                ts,
                x as i16,
                y as i16,
                mode,
                Rotation::ROTATE0,
                &[output],
            )
            .map_err(anyhow::Error::from)
            .and_then(|c| c.reply().map_err(anyhow::Error::from))
            .with_context(|| format!("turning on {output_name}"));
        match r {
            Ok(r) if r.status == SetConfig::SUCCESS => {}
            Ok(r) => {
                return Err(unfit(anyhow::anyhow!(
                    "turning on {output_name} with {w}x{h}: {:?}",
                    r.status
                )));
            }
            Err(e) => return Err(unfit(e)),
        }
        debug!("{name}: {output_name} on CRTC {crtc} at {x},{y}");
        Ok(Placed {
            output,
            output_name: output_name.to_string(),
            crtc,
            mode,
            x,
            y,
            width: w,
            height: h,
            refresh_hz,
        })
    }

    /// Turn the display off and drop its mode; shrink the screen to what is
    /// left. The CRTC is turned off only while it still shows our mode on
    /// our output alone: the desktop may have given it to a monitor since.
    pub fn disable(&self, p: &Placed) -> Result<()> {
        let _grab = self.grab()?;
        let snap = self.snapshot()?;
        let ts = snap.res.config_timestamp;
        let info = self.conn.randr_get_output_info(p.output, ts)?.reply()?;
        let crtc = match info.crtc {
            0 => None,
            c => Some((c, self.conn.randr_get_crtc_info(c, ts)?.reply()?)),
        };
        match crtc {
            Some((c, ci)) if ci.mode == p.mode && ci.outputs == [p.output] => {
                let r = self
                    .conn
                    .randr_set_crtc_config(
                        c,
                        x11rb::CURRENT_TIME,
                        ts,
                        0,
                        0,
                        0,
                        Rotation::ROTATE0,
                        &[],
                    )?
                    .reply()
                    .with_context(|| format!("turning off {}", p.output_name))?;
                if r.status != SetConfig::SUCCESS {
                    bail!("turning off {}: {:?}", p.output_name, r.status);
                }
            }
            Some(_) => debug!(
                "{} no longer shows {} alone; leaving its CRTC on",
                p.output_name, p.mode
            ),
            None => {}
        }
        // Both fail while something else still uses the mode; then it stays.
        self.conn
            .randr_delete_output_mode(p.output, p.mode)?
            .check()
            .ok();
        self.conn.randr_destroy_mode(p.mode)?.check().ok();
        let snap = self.snapshot()?;
        let rest = self.layout(&snap, None)?;
        self.restore_screen(&rest)?;
        Ok(())
    }

    /// Whether `output` and `crtc` can still be lit for us: the connector
    /// disconnected and off, the CRTC idle. A CRTC already driving it is
    /// another sender's that took it since we listed it free.
    fn still_usable(
        &self,
        snap: &Snapshot,
        output: randr::Output,
        crtc: randr::Crtc,
    ) -> Result<()> {
        let ts = snap.res.config_timestamp;
        let info = self.conn.randr_get_output_info(output, ts)?.reply()?;
        if info.connection == randr::Connection::CONNECTED && self.has_edid(output)? {
            bail!("a monitor is connected to it");
        }
        if !info.crtcs.contains(&crtc) {
            bail!("it cannot use CRTC {crtc}");
        }
        let c = self.conn.randr_get_crtc_info(crtc, ts)?.reply()?;
        if c.mode != 0 || !c.outputs.is_empty() {
            bail!("CRTC {crtc} is in use now");
        }
        if info.crtc != 0 {
            bail!("it is on now");
        }
        Ok(())
    }

    /// Whether `output` reports a monitor's EDID: a real monitor in the
    /// socket, not a driver that marks a connector connected once it was
    /// lit (xf86-video-dummy does).
    fn has_edid(&self, output: randr::Output) -> Result<bool> {
        let edid = self.conn.intern_atom(true, b"EDID")?.reply()?.atom;
        if edid == x11rb::NONE {
            return Ok(false);
        }
        let props = self.conn.randr_list_output_properties(output)?.reply()?;
        Ok(props.atoms.contains(&edid))
    }

    /// The root window's size now.
    fn screen_size(&self) -> Result<(i32, i32)> {
        let g = self.conn.get_geometry(self.root)?.reply()?;
        Ok((g.width as i32, g.height as i32))
    }

    /// Shrink the screen to what `rects` need plus the room it had before
    /// our first display ([`teardown_size`]).
    fn restore_screen(&self, rects: &[LayoutRect]) -> Result<()> {
        let range = self.conn.randr_get_screen_size_range(self.root)?.reply()?;
        let now = self.screen_size()?;
        let min = (range.min_width as i32, range.min_height as i32);
        match teardown_size(now, bbox(rects), self.spare.get(), self.grew.get(), min) {
            Some((w, h)) => self.set_screen_size(w, h),
            None => Ok(()),
        }
    }

    fn set_screen_size(&self, w: i32, h: i32) -> Result<()> {
        let mm = |px: i32, per: f64| ((px as f64 * per).round() as u32).max(1);
        self.conn
            .randr_set_screen_size(
                self.root,
                w as u16,
                h as u16,
                mm(w, self.mm_per_px.0),
                mm(h, self.mm_per_px.1),
            )?
            .check()
            .with_context(|| format!("resizing the X screen to {w}x{h}"))?;
        Ok(())
    }

    /// Whether `p` is still on as created; `Some(why)` when not. A move
    /// alone is not drift: capture follows it (`capture.rs`). A rotation,
    /// a new size or another CRTC is. `created`:
    /// we lit it on a free connector, so a monitor plugged into that
    /// socket is drift too, and the display moves off it.
    pub fn drifted(&self, p: &Placed, created: bool) -> Result<Option<String>> {
        let snap = self.snapshot()?;
        let ts = snap.res.config_timestamp;
        let info = self.conn.randr_get_output_info(p.output, ts)?.reply()?;
        if created && info.connection == randr::Connection::CONNECTED && self.has_edid(p.output)? {
            return Ok(Some(format!(
                "a monitor was plugged into {}",
                p.output_name
            )));
        }
        if info.crtc == 0 {
            return Ok(Some(format!("{} was turned off", p.output_name)));
        }
        // Capture and input follow the CRTC, at its size: anything else is
        // drift, not just a different mode.
        if info.crtc != p.crtc {
            return Ok(Some(format!("{} moved to another CRTC", p.output_name)));
        }
        let c = self.conn.randr_get_crtc_info(info.crtc, ts)?.reply()?;
        if c.mode != p.mode {
            let now = snap.mode_name(c.mode).unwrap_or("another mode");
            return Ok(Some(format!("{} switched to {now}", p.output_name)));
        }
        if (c.width as u32, c.height as u32) != (p.width, p.height) {
            return Ok(Some(format!(
                "{} is {}x{} now",
                p.output_name, c.width, c.height
            )));
        }
        // An adopted output may be rotated for good (a portrait monitor);
        // then only a size change above counts.
        if created && c.rotation != Rotation::ROTATE0 {
            return Ok(Some(format!("{} was rotated", p.output_name)));
        }
        Ok(None)
    }

    /// A real monitor is in the socket `p` is on.
    pub fn plugged(&self, p: &Placed) -> Result<bool> {
        let info = self.conn.randr_get_output_info(p.output, 0)?.reply()?;
        Ok(info.connection == randr::Connection::CONNECTED && self.has_edid(p.output)?)
    }

    /// Every `od-*` mode, with the display it is on if any.
    pub fn ours(&self) -> Result<Vec<(String, Option<Placed>, randr::Mode)>> {
        let snap = self.snapshot()?;
        let mut out = Vec::new();
        for (m, n) in snap.mode_names() {
            if !n.starts_with(PREFIX) {
                continue;
            }
            let placed = self.existing(&snap, n)?;
            out.push((n.to_string(), placed, m.id));
        }
        Ok(out)
    }

    /// Drop a mode that is on no output.
    pub fn destroy_mode(&self, mode: randr::Mode) -> Result<()> {
        let snap = self.snapshot()?;
        let ts = snap.res.config_timestamp;
        for &o in &snap.res.outputs {
            let info = self.conn.randr_get_output_info(o, ts)?.reply()?;
            if info.modes.contains(&mode) {
                self.conn.randr_delete_output_mode(o, mode)?.check().ok();
            }
        }
        self.conn.randr_destroy_mode(mode)?.check()?;
        Ok(())
    }
}

/// The bottom-right corner of `rects`; 0x0 for none.
fn bbox(rects: &[LayoutRect]) -> (i32, i32) {
    let w = rects.iter().map(|r| r.x + r.width).max().unwrap_or(0);
    let h = rects.iter().map(|r| r.y + r.height).max().unwrap_or(0);
    (w.max(0), h.max(0))
}

/// Whether a `w`x`h` display can never fit a screen of at most `max`: too
/// big on its own, or put past the edge by a fixed position `at`.
fn never_fits((w, h): (i32, i32), at: Option<(i32, i32)>, max: (i32, i32)) -> bool {
    w > max.0 || h > max.1 || at.is_some_and(|(x, y)| x + w > max.0 || y + h > max.1)
}

/// A screen of size `now` grown to hold `need`; never smaller.
fn grown(now: (i32, i32), need: (i32, i32)) -> (i32, i32) {
    (now.0.max(need.0), now.1.max(need.1))
}

/// Room a screen of size `now` has beyond the outputs in `others` (their
/// bounding box): a virtual or panning screen's own space, which teardown
/// keeps. Room held by outputs is not counted; they may be gone by then.
fn spare(now: (i32, i32), others: (i32, i32)) -> (i32, i32) {
    ((now.0 - others.0).max(0), (now.1 - others.1).max(0))
}

/// The size teardown leaves a screen of size `now` at, or `None` to leave
/// it alone: what the outputs left (`rest`, their bounding box) need plus
/// `spare`, at least `min`, and never larger than now. With no output left
/// on there is nothing to size it by, so it stays. With `spare` from
/// this connection's first display but no grow, the screen was never ours
/// to shrink. Without `spare` (a display another process lit: `clean`, a
/// restart) it shrinks to what is left.
fn teardown_size(
    now: (i32, i32),
    rest: (i32, i32),
    spare: Option<(i32, i32)>,
    grew: bool,
    min: (i32, i32),
) -> Option<(i32, i32)> {
    if rest == (0, 0) {
        return None;
    }
    let extra = match spare {
        Some(_) if !grew => return None,
        Some(s) => s,
        None => (0, 0),
    };
    let fit = |n: i32, r: i32, e: i32, lo: i32| (r + e).max(lo).max(1).min(n);
    let size = (
        fit(now.0, rest.0, extra.0, min.0),
        fit(now.1, rest.1, extra.1, min.1),
    );
    (size != now).then_some(size)
}

fn per_px(mm: u16, px: u16) -> f64 {
    if mm == 0 || px == 0 {
        25.4 / 96.0
    } else {
        mm as f64 / px as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (clock MHz, h timings, v timings) as `cvt` prints them.
    fn line(m: &ModeInfo) -> (f64, [u16; 4], [u16; 4]) {
        (
            m.dot_clock as f64 / 1e6,
            [m.width, m.hsync_start, m.hsync_end, m.htotal],
            [m.height, m.vsync_start, m.vsync_end, m.vtotal],
        )
    }

    #[test]
    fn teardown_never_grows_and_keeps_only_real_spare_room() {
        let min = (64, 64);
        // A desktop of 1024x768; we grew it to 1536x768 for 512x384.
        let s = spare((1024, 768), (1024, 768));
        assert_eq!(s, (0, 0));
        assert_eq!(grown((1024, 768), (1536, 768)), (1536, 768));
        assert_eq!(
            teardown_size((1536, 768), (1024, 768), Some(s), true, min),
            Some((1024, 768))
        );
        // Two senders: A grew to 1536; B starts there, grows to 2048. A
        // exits first (B is still right of it), then B: back to 1024, no
        // dead strip where A was.
        let b = spare((1536, 768), (1536, 768));
        assert_eq!(
            teardown_size((2048, 768), (2048, 768), Some((0, 0)), true, min),
            None
        );
        assert_eq!(
            teardown_size((2048, 768), (1024, 768), Some(b), true, min),
            Some((1024, 768))
        );
        // No output left on (headless, or every monitor unplugged): the
        // size stays, not the server's minimum.
        assert_eq!(
            teardown_size((1536, 768), (0, 0), Some((0, 0)), true, min),
            None
        );
        // A monitor unplugged mid-session: the desktop shrank the screen
        // already; teardown never grows it back.
        assert_eq!(
            teardown_size((800, 600), (1024, 768), Some((0, 0)), true, min),
            None
        );
        // A panning screen with room beyond its monitor keeps that room.
        let s = spare((2048, 2048), (1024, 768));
        assert_eq!(s, (1024, 1280));
        assert_eq!(
            teardown_size((2560, 2048), (1024, 768), Some(s), true, min),
            Some((2048, 2048))
        );
        // Never grown by us: left alone.
        assert_eq!(
            teardown_size((1536, 768), (1024, 768), Some((0, 0)), false, min),
            None
        );
        // A leftover from another process (`clean`): shrink to what is left.
        assert_eq!(
            teardown_size((1536, 768), (1024, 768), None, false, min),
            Some((1024, 768))
        );
    }

    #[test]
    fn only_a_display_too_big_on_its_own_never_fits() {
        let max = (8192, 4096);
        assert!(!never_fits((1170, 2532), None, max));
        // Too tall or wide for any screen.
        assert!(never_fits((1024, 4100), None, max));
        assert!(never_fits((8200, 768), None, max));
        // A fixed position past the edge stays past it.
        assert!(never_fits((1024, 768), Some((7500, 0)), max));
        assert!(!never_fits((1024, 768), Some((7168, 3328)), max));
        // Placed by the layout (no fixed position): other outputs decide,
        // and they can move.
        assert!(!never_fits((1024, 768), None, max));
    }

    #[test]
    fn cvt_matches_the_cvt_tool() {
        // `cvt 390 844 60` and friends (libxcvt 0.1.2).
        assert_eq!(
            line(&cvt(390, 844, 60.0)),
            (26.25, [392, 416, 448, 504], [844, 847, 857, 876])
        );
        assert_eq!(
            line(&cvt(1170, 2532, 60.0)),
            (255.25, [1176, 1272, 1400, 1624], [2532, 2535, 2545, 2622])
        );
        assert_eq!(
            line(&cvt(844, 390, 60.0)),
            (25.75, [848, 872, 952, 1056], [390, 393, 403, 407])
        );
        assert_eq!(
            line(&cvt(584, 1266, 120.0)),
            (131.5, [584, 640, 696, 808], [1266, 1269, 1279, 1359])
        );
        // 16:9 gets a 5-line vsync.
        assert_eq!(
            line(&cvt(1920, 1080, 60.0)),
            (173.0, [1920, 2048, 2248, 2576], [1080, 1083, 1088, 1120])
        );
        let m = cvt(390, 844, 60.0);
        assert!((refresh_of(&m) - 59.46).abs() < 0.01, "{}", refresh_of(&m));
    }
}
