//! Mutter's ScreenCast and RemoteDesktop D-Bus APIs (`org.gnome.Mutter.*`),
//! the ones gnome-remote-desktop uses. An unsandboxed client on the session
//! bus may use them without a dialog: Mutter only checks that later calls on
//! a session come from the connection that created it, and closes the
//! session (removing its virtual monitor) when that connection goes away.
//!
//! `RecordVirtual` takes the monitor's mode in `modes` since Mutter 50; older
//! Mutter ignores the key and sizes the monitor from the PipeWire format the
//! consumer negotiates, so the capture asks for exactly that size and rate.
//! Mutter 48 also adds the monitor only once a consumer has negotiated, so
//! the consumer connects before the wait for the monitor (#471).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use tracing::debug;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Type, Value};

const SC: &str = "org.gnome.Mutter.ScreenCast";
const SC_PATH: &str = "/org/gnome/Mutter/ScreenCast";
const RD: &str = "org.gnome.Mutter.RemoteDesktop";
const RD_PATH: &str = "/org/gnome/Mutter/RemoteDesktop";
const DC: &str = "org.gnome.Mutter.DisplayConfig";
const DC_PATH: &str = "/org/gnome/Mutter/DisplayConfig";

/// `cursor-mode` of `RecordVirtual`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // metadata: the cursor side channel, later
pub enum CursorMode {
    Hidden = 0,
    Embedded = 1,
    Metadata = 2,
}

/// `org.gnome.Mutter.RemoteDesktop.Session.NotifyPointerAxis` flag.
pub const AXIS_SOURCE_FINGER: u32 = 4;

// org.gnome.Mutter.DisplayConfig.GetCurrentState:
// (u a((ssss)a(siiddada{sv})a{sv}) a(iiduba(ssss)a{sv}) a{sv}).
// Every field is spelled out for the signature; not all are read.
#[derive(Debug, Deserialize, Type)]
#[allow(dead_code)]
pub struct Mode(
    pub String,
    pub i32,
    pub i32,
    pub f64,
    pub f64,
    pub Vec<f64>,
    pub HashMap<String, OwnedValue>,
);

#[derive(Debug, Deserialize, Type)]
#[allow(dead_code)]
pub struct Monitor(
    pub (String, String, String, String),
    pub Vec<Mode>,
    pub HashMap<String, OwnedValue>,
);

#[derive(Debug, Deserialize, Type)]
#[allow(dead_code)]
pub struct Logical(
    pub i32,
    pub i32,
    pub f64,
    pub u32,
    pub bool,
    pub Vec<(String, String, String, String)>,
    pub HashMap<String, OwnedValue>,
);

#[derive(Debug, Deserialize, Type)]
#[allow(dead_code)]
pub struct State(
    pub u32,
    pub Vec<Monitor>,
    pub Vec<Logical>,
    pub HashMap<String, OwnedValue>,
);

impl Mode {
    pub fn is_current(&self) -> bool {
        self.6
            .get("is-current")
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false)
    }
}

/// A connector's current mode and place in the layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub connector: String,
    pub width: u32,
    pub height: u32,
    pub refresh: f64,
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    /// DisplayConfig `layout-mode` 1 (logical pixels, the default) rather
    /// than 2 (physical pixels).
    pub logical_layout: bool,
}

impl Placement {
    /// The stream's size in the units of absolute pointer motion. Mutter adds
    /// stream coordinates to the view's layout rectangle unscaled
    /// (`meta_screen_cast_virtual_stream_transform_position`), so they are
    /// layout units: logical pixels in logical layout mode, mode pixels in
    /// physical.
    pub fn layout_size(&self) -> (f64, f64) {
        let (w, h) = (self.width as f64, self.height as f64);
        if self.logical_layout {
            let s = self.scale.max(0.1);
            (w / s, h / s)
        } else {
            (w, h)
        }
    }
}

/// A monitor's (connector, vendor, product, serial). Mutter reuses virtual
/// connector names (a recreated monitor is Meta-1 again, and the state can
/// still list the old one), but numbers virtual monitor serials from a
/// counter that does not repeat within its process.
pub type MonitorId = (String, String, String, String);

/// Vendor and product of a monitor Mutter makes for ScreenCast `RecordVirtual`.
const VIRTUAL_VENDOR: &str = "MetaVendor";
const VIRTUAL_PRODUCT: &str = "Virtual remote monitor";

impl State {
    pub fn monitor_ids(&self) -> Vec<MonitorId> {
        self.1.iter().map(|m| m.0.clone()).collect()
    }

    /// The active monitor not in `before` whose current mode is `size`, a
    /// ScreenCast virtual one first. Mutter makes the mode the size asked
    /// for, rotated displays included (they are asked for at the rotated
    /// size), so a new monitor of another size is never ours.
    fn new_placement(&self, before: &[MonitorId], size: (u32, u32)) -> Option<Placement> {
        let fits: Vec<_> = self
            .1
            .iter()
            .filter(|m| !before.contains(&m.0))
            .filter_map(|m| Some((&m.0.2, self.placement_of(m)?)))
            .filter(|(_, p)| (p.width, p.height) == size)
            .collect();
        let i = fits
            .iter()
            .position(|(product, _)| *product == VIRTUAL_PRODUCT)
            .unwrap_or(0);
        fits.into_iter().nth(i).map(|(_, p)| p)
    }

    /// The monitors not in `before`, for an error: `Meta-2 0x000002
    /// 1280x720`, or `Meta-1 0x000003 (no current mode)` when the display
    /// configuration keeps it off.
    fn describe_new(&self, before: &[MonitorId]) -> Vec<String> {
        self.1
            .iter()
            .filter(|m| !before.contains(&m.0))
            .map(|m| match self.placement_of(m) {
                Some(p) => format!("{} {}x{}", label(&m.0), p.width, p.height),
                None => format!("{} (no current mode)", label(&m.0)),
            })
            .collect()
    }

    pub fn placement(&self, connector: &str) -> Option<Placement> {
        self.placement_of(self.1.iter().find(|m| m.0.0 == connector)?)
    }

    fn placement_of(&self, m: &Monitor) -> Option<Placement> {
        let mode = m.1.iter().find(|m| m.is_current())?;
        let l = self.2.iter().find(|l| l.5.contains(&m.0));
        Some(Placement {
            connector: m.0.0.clone(),
            width: mode.1.max(0) as u32,
            height: mode.2.max(0) as u32,
            refresh: mode.3,
            x: l.map_or(0, |l| l.0),
            y: l.map_or(0, |l| l.1),
            scale: l.map_or(1.0, |l| l.2),
            logical_layout: super::layout::logical_layout(self),
        })
    }
}

/// A monitor for logs: the connector, and the serial of Mutter's virtual
/// monitors (another monitor's is its EDID serial, private).
fn label((connector, vendor, _, serial): &MonitorId) -> String {
    if vendor == VIRTUAL_VENDOR {
        format!("{connector} {serial}")
    } else {
        connector.clone()
    }
}

pub fn display_state(conn: &Connection) -> Result<State> {
    let reply = conn
        .call_method(Some(DC), DC_PATH, Some(DC), "GetCurrentState", &())
        .context("DisplayConfig.GetCurrentState")?;
    Ok(reply.body().deserialize()?)
}

fn get_property<T>(conn: &Connection, dest: &str, path: &str, iface: &str, name: &str) -> Result<T>
where
    T: TryFrom<OwnedValue>,
    <T as TryFrom<OwnedValue>>::Error: std::fmt::Display,
{
    let props = zbus::blocking::fdo::PropertiesProxy::builder(conn)
        .destination(dest.to_string())?
        .path(path.to_string())?
        .build()?;
    let v = props
        .get(
            zbus::names::InterfaceName::try_from(iface.to_string())?,
            name,
        )
        .with_context(|| format!("{iface}.{name}"))?;
    T::try_from(v).map_err(|e| anyhow!("{iface}.{name}: {e}"))
}

/// Whether Mutter's APIs are on this session bus, and their version.
pub fn probe(conn: &Connection) -> Result<(i32, i32)> {
    // Both are `i` on the bus.
    let sc: i32 = get_property(conn, SC, SC_PATH, SC, "Version")?;
    let rd: i32 = get_property(conn, RD, RD_PATH, RD, "Version")?;
    Ok((sc, rd))
}

/// How long Mutter gets to announce the PipeWire stream after `Start`.
const NODE_WITHIN: Duration = Duration::from_secs(5);

/// Start the RemoteDesktop session `rd` and wait, at most `within`, for the
/// `PipeWireStreamAdded` signal `rule` matches; its node id. The match is
/// removed again when this returns, whatever the outcome.
async fn start_and_wait_for_node(
    conn: &zbus::Connection,
    rule: zbus::MatchRule<'_>,
    rd: &str,
    within: Duration,
) -> Result<u32> {
    use futures_lite::StreamExt;
    let mut signals = zbus::MessageStream::for_match_rule(rule, conn, Some(4)).await?;
    conn.call_method(
        Some(RD),
        rd,
        Some("org.gnome.Mutter.RemoteDesktop.Session"),
        "Start",
        &(),
    )
    .await
    .context("RemoteDesktop.Session.Start")?;
    let added = async {
        while let Some(msg) = signals.next().await {
            if let Ok(node) = msg.and_then(|m| m.body().deserialize::<u32>()) {
                return Ok(node);
            }
        }
        Err(anyhow!(
            "the session bus closed before Mutter announced the stream"
        ))
    };
    let timeout = async {
        async_io::Timer::after(within).await;
        Err(anyhow!(
            "Mutter announced no PipeWire stream within {}s",
            within.as_secs()
        ))
    };
    futures_lite::future::or(added, timeout).await
}

/// One virtual monitor: a RemoteDesktop session (for input) with a linked
/// ScreenCast session recording a virtual monitor. Stopping the
/// RemoteDesktop session, or dropping the connection, removes the monitor.
pub struct VirtualMonitor {
    conn: Connection,
    rd: OwnedObjectPath,
    /// The stream path, the target of absolute pointer motion.
    pub stream: OwnedObjectPath,
    /// PipeWire node of the stream (Mutter's own PipeWire connection).
    pub node: u32,
    pub placement: Placement,
    /// Our monitor and the monitors before it, for the log: whether Mutter
    /// reused a connector name shows here.
    pub origin: String,
    /// The display layout before our virtual monitor was created. Mutter can
    /// reset existing fractional scales when `RecordVirtual` adds the monitor
    /// (#627), so `arrange` replays other outputs from this snapshot.
    before_state: State,
    stopped: bool,
}

pub struct Request {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    pub cursor: CursorMode,
}

impl VirtualMonitor {
    /// `stream_ended` reports why the consumer `connect_stream` made has
    /// already stopped, if it has, so a failed stream is named instead of
    /// timing out as a missing monitor.
    pub fn create<T>(
        req: &Request,
        connect_stream: impl FnOnce(u32) -> Result<T>,
        stream_ended: impl Fn(&T) -> Option<String>,
    ) -> Result<(Self, T)> {
        let conn = Connection::session().context("connecting to the session bus")?;
        let before_state = display_state(&conn)?;
        let before = before_state.monitor_ids();

        let reply = conn
            .call_method(Some(RD), RD_PATH, Some(RD), "CreateSession", &())
            .context("RemoteDesktop.CreateSession")?;
        let rd: OwnedObjectPath = reply.body().deserialize()?;
        // The session exists from here on: build `Self` now so every early
        // return below stops it (Drop), instead of leaving a virtual monitor
        // on the desktop per failed attempt. `stream`, `node` and
        // `placement` are filled in as they become known.
        let mut vm = Self {
            conn,
            stream: rd.clone(),
            rd,
            node: 0,
            placement: Placement {
                connector: String::new(),
                width: req.width,
                height: req.height,
                refresh: req.hz as f64,
                x: 0,
                y: 0,
                scale: 1.0,
                logical_layout: true,
            },
            origin: String::new(),
            before_state,
            stopped: false,
        };
        let conn = vm.conn.clone();
        let rd_id: String = get_property(
            &conn,
            RD,
            vm.rd.as_str(),
            "org.gnome.Mutter.RemoteDesktop.Session",
            "SessionId",
        )?;

        let mut opts: HashMap<&str, Value> = HashMap::new();
        opts.insert("remote-desktop-session-id", Value::from(rd_id.as_str()));
        let reply = conn
            .call_method(Some(SC), SC_PATH, Some(SC), "CreateSession", &(opts,))
            .context("ScreenCast.CreateSession")?;
        let sc: OwnedObjectPath = reply.body().deserialize()?;

        let mode: HashMap<&str, Value> = HashMap::from([
            ("size", Value::from((req.width, req.height))),
            ("refresh-rate", Value::from(req.hz as f64)),
            ("is-preferred", Value::from(true)),
        ]);
        let props: HashMap<&str, Value> = HashMap::from([
            ("cursor-mode", Value::from(req.cursor as u32)),
            // A real monitor to the shell, not "the screen is shared".
            ("is-platform", Value::from(true)),
            ("modes", Value::from(vec![mode])),
        ]);
        let reply = conn
            .call_method(
                Some(SC),
                sc.as_str(),
                Some("org.gnome.Mutter.ScreenCast.Session"),
                "RecordVirtual",
                &(props,),
            )
            .context("ScreenCast.Session.RecordVirtual")?;
        vm.stream = reply.body().deserialize()?;

        // PipeWireStreamAdded arrives after Start; listen before starting.
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(SC)?
            .interface("org.gnome.Mutter.ScreenCast.Stream")?
            .member("PipeWireStreamAdded")?
            .path(vm.stream.as_str())?
            .build();
        vm.node = async_io::block_on(start_and_wait_for_node(
            conn.inner(),
            rule,
            vm.rd.as_str(),
            NODE_WITHIN,
        ))?;

        debug!(node = vm.node, stream = %vm.stream, "Mutter announced PipeWire node; connecting consumer before waiting for monitor");
        // Mutter < 50 creates the monitor only after a consumer negotiates
        // the PipeWire format. Keep that consumer alive for the session.
        let capture = connect_stream(vm.node)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let added = loop {
            let state = display_state(&conn)?;
            let added: Vec<_> = state
                .monitor_ids()
                .into_iter()
                .filter(|id| !before.contains(id))
                .collect();
            debug!(node = vm.node, serial = state.0, ?before, ?added,
                monitors = ?state.1, logical_monitors = ?state.2,
                "waiting for negotiated virtual monitor");
            if let Some(p) = state.new_placement(&before, (req.width, req.height)) {
                vm.placement = p;
                break added;
            }
            if let Some(why) = stream_ended(&capture) {
                bail!(
                    "the PipeWire stream of node {} ended before Mutter added its monitor: {why}",
                    vm.node
                );
            }
            if Instant::now() >= deadline {
                // A refused size: Mutter logs why and closes its stream,
                // which need not end ours.
                bail!(
                    "Mutter added no {}x{} @{} virtual monitor within 5s of connecting PipeWire node {} (new monitors: {:?}); when Mutter refuses a size it closes the stream, and `journalctl --user -b | grep -i 'virtual monitor'` says why",
                    req.width,
                    req.height,
                    req.hz,
                    vm.node,
                    state.describe_new(&before)
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let ours = added.iter().find(|id| id.0 == vm.placement.connector);
        let before: Vec<_> = before.iter().map(label).collect();
        vm.origin = format!(
            "{}, monitors before: {}",
            ours.map_or_else(|| vm.placement.connector.clone(), label),
            before.join(", ")
        );
        debug!("mutter virtual monitor {:?} node {}", vm.placement, vm.node);
        Ok((vm, capture))
    }

    /// Set the monitor's scale (nearest one Mutter supports) and position
    /// with a temporary DisplayConfig change; a no-op when Mutter already
    /// shows this layout. Returns the scale in effect.
    pub fn arrange(&mut self, scale: f64, position: crate::backend::Position) -> Result<f64> {
        use super::layout;
        let state = display_state(&self.conn)?;
        if !layout::compatible(&state, &self.before_state, &self.placement.connector) {
            debug!(
                "monitors changed since the virtual monitor was added; keeping the current layout of the other outputs"
            );
        }
        let (configs, scale) = layout::plan(
            &state,
            &self.before_state,
            &self.placement.connector,
            scale,
            position,
        )?;
        if layout::already(&state, &configs) {
            return Ok(scale);
        }
        self.conn
            .call_method(
                Some(DC),
                DC_PATH,
                Some(DC),
                "ApplyMonitorsConfig",
                &layout::body(&state, configs),
            )
            .context("DisplayConfig.ApplyMonitorsConfig")?;
        let state = display_state(&self.conn)?;
        if let Some(p) = state.placement(&self.placement.connector) {
            self.placement = p;
        }
        Ok(scale)
    }

    /// A handle for input calls, usable from another thread.
    pub fn input(&self) -> InputHandle {
        InputHandle {
            conn: self.conn.clone(),
            rd: self.rd.clone(),
            stream: self.stream.clone(),
        }
    }

    /// Stop the session; Mutter removes the virtual monitor. Idempotent.
    pub fn stop(&mut self) -> Result<()> {
        if self.stopped {
            return Ok(());
        }
        self.stopped = true;
        self.conn
            .call_method(
                Some(RD),
                self.rd.as_str(),
                Some("org.gnome.Mutter.RemoteDesktop.Session"),
                "Stop",
                &(),
            )
            .context("RemoteDesktop.Session.Stop")?;
        Ok(())
    }
}

impl Drop for VirtualMonitor {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Pointer input into one virtual monitor's stream.
#[derive(Clone)]
pub struct InputHandle {
    conn: Connection,
    rd: OwnedObjectPath,
    stream: OwnedObjectPath,
}

impl InputHandle {
    fn notify<B>(&self, method: &str, body: &B) -> Result<()>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.conn
            .call_method(
                Some(RD),
                self.rd.as_str(),
                Some("org.gnome.Mutter.RemoteDesktop.Session"),
                method,
                body,
            )
            .with_context(|| format!("RemoteDesktop.Session.{method}"))?;
        Ok(())
    }

    /// Absolute motion in stream pixels.
    pub fn motion(&self, x: f64, y: f64) -> Result<()> {
        self.notify("NotifyPointerMotionAbsolute", &(self.stream.as_str(), x, y))
    }

    /// `button` is a Linux evdev code (BTN_LEFT = 0x110).
    pub fn button(&self, button: i32, pressed: bool) -> Result<()> {
        self.notify("NotifyPointerButton", &(button, pressed))
    }

    /// Smooth scroll in "pixels of a standardized mouse" (10 = one detent).
    pub fn axis(&self, dx: f64, dy: f64, flags: u32) -> Result<()> {
        self.notify("NotifyPointerAxis", &(dx, dy, flags))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(w: i32, h: i32, hz: f64, current: bool) -> Mode {
        let mut p = HashMap::new();
        if current {
            p.insert("is-current".to_string(), OwnedValue::from(true));
        }
        Mode(format!("{w}x{h}@{hz}"), w, h, hz, 1.0, vec![1.0, 2.0], p)
    }

    fn connector(c: &str) -> (String, String, String, String) {
        (
            c.into(),
            "MetaVendor".into(),
            "Virtual remote monitor".into(),
            "0x000001".into(),
        )
    }

    /// The shape of the bench's state: the headless monitor and ours.
    fn state() -> State {
        State(
            7,
            vec![
                Monitor(
                    connector("Meta-0"),
                    vec![mode(1280, 800, 60.0, true)],
                    HashMap::new(),
                ),
                Monitor(
                    connector("Meta-1"),
                    vec![mode(1920, 1080, 60.0, false), mode(1170, 2532, 120.0, true)],
                    HashMap::new(),
                ),
            ],
            vec![
                Logical(
                    0,
                    0,
                    1.0,
                    0,
                    true,
                    vec![connector("Meta-0")],
                    HashMap::new(),
                ),
                Logical(
                    1280,
                    0,
                    2.0,
                    0,
                    false,
                    vec![connector("Meta-1")],
                    HashMap::new(),
                ),
            ],
            HashMap::new(),
        )
    }

    fn monitor(c: &str, serial: u32, (w, h): (i32, i32)) -> Monitor {
        let mut id = connector(c);
        id.3 = format!("0x{serial:06x}");
        Monitor(id, vec![mode(w, h, 60.0, true)], HashMap::new())
    }

    #[test]
    fn new_monitor_must_have_a_current_mode_and_can_appear_after_negotiation() {
        let mut s = state();
        let before = s.monitor_ids();
        // A PipeWire node alone is not a DisplayConfig monitor.
        assert_eq!(s.new_placement(&before, (2360, 1640)), None);
        s.1.push(Monitor(
            connector("Meta-2"),
            vec![mode(2360, 1640, 60.0, false)],
            HashMap::new(),
        ));
        assert_eq!(s.new_placement(&before, (2360, 1640)), None);
        s.1.last_mut().unwrap().1[0]
            .6
            .insert("is-current".into(), true.into());
        assert_eq!(
            s.new_placement(&before, (2360, 1640)).unwrap().connector,
            "Meta-2"
        );
    }

    #[test]
    fn inactive_new_connector_does_not_hide_an_active_one() {
        let mut s = state();
        s.1.insert(
            0,
            Monitor(
                connector("pending"),
                vec![mode(1170, 2532, 60.0, false)],
                HashMap::new(),
            ),
        );
        assert_eq!(
            s.new_placement(&[connector("Meta-0")], (1170, 2532))
                .unwrap()
                .connector,
            "Meta-1"
        );
    }

    #[test]
    fn recreated_monitor_with_a_reused_connector_is_new() {
        // `before` taken while Mutter still lists the old Meta-1.
        let mut s = state();
        let before = s.monitor_ids();
        assert_eq!(s.new_placement(&before, (1170, 2532)), None);
        // The new Meta-1 replaces it: same connector, next serial.
        s.1[1] = monitor("Meta-1", 2, (2532, 1170));
        let p = s.new_placement(&before, (2532, 1170)).unwrap();
        assert_eq!(p.connector, "Meta-1");
        assert_eq!((p.width, p.height), (2532, 1170));
        // Its logical monitor is matched by the whole id, not the old one's.
        assert_eq!((p.x, p.scale), (0, 1.0));
    }

    #[test]
    fn a_new_monitor_of_another_size_is_not_ours() {
        let mut s = state();
        let before = s.monitor_ids();
        // Another sender's, or a dock's, appears first.
        s.1.push(monitor("Meta-2", 2, (1280, 720)));
        assert_eq!(s.new_placement(&before, (2360, 1640)), None);
        s.1.push(monitor("Meta-3", 3, (2360, 1640)));
        assert_eq!(
            s.new_placement(&before, (2360, 1640)).unwrap().connector,
            "Meta-3"
        );
        assert_eq!(
            s.describe_new(&before),
            ["Meta-2 0x000002 1280x720", "Meta-3 0x000003 2360x1640"]
        );
    }

    #[test]
    fn a_virtual_monitor_is_preferred_to_a_physical_one_of_the_same_size() {
        let mut s = state();
        let before = s.monitor_ids();
        let dock = (
            "DP-2".into(),
            "DEL".into(),
            "DELL U2720Q".into(),
            "EDID-1".into(),
        );
        s.1.push(Monitor(
            dock,
            vec![mode(2560, 1440, 60.0, true)],
            HashMap::new(),
        ));
        s.1.push(monitor("Meta-2", 2, (2560, 1440)));
        assert_eq!(
            s.new_placement(&before, (2560, 1440)).unwrap().connector,
            "Meta-2"
        );
        // A physical monitor's serial (from its EDID) stays out of logs.
        assert_eq!(
            s.describe_new(&before),
            ["DP-2 2560x1440", "Meta-2 0x000002 2560x1440"]
        );
    }

    #[test]
    fn a_monitor_kept_off_is_named_as_such() {
        let mut s = state();
        let before = s.monitor_ids();
        let mut off = monitor("Meta-2", 3, (2360, 1640));
        off.1[0].6.clear();
        s.1.push(off);
        assert_eq!(s.new_placement(&before, (2360, 1640)), None);
        assert_eq!(
            s.describe_new(&before),
            ["Meta-2 0x000003 (no current mode)"]
        );
    }

    #[test]
    fn placement_is_the_current_mode_and_logical_position() {
        let s = state();
        assert_eq!(
            s.placement("Meta-1"),
            Some(Placement {
                connector: "Meta-1".into(),
                width: 1170,
                height: 2532,
                refresh: 120.0,
                x: 1280,
                y: 0,
                scale: 2.0,
                logical_layout: true,
            })
        );
        assert_eq!(s.placement("Meta-9"), None);
    }

    #[test]
    fn layout_size_follows_the_layout_mode() {
        let mut s = state();
        // No `layout-mode` property: logical, as Mutter's default.
        assert_eq!(
            s.placement("Meta-1").unwrap().layout_size(),
            (585.0, 1266.0)
        );
        s.3.insert("layout-mode".to_string(), OwnedValue::from(1u32));
        assert_eq!(
            s.placement("Meta-1").unwrap().layout_size(),
            (585.0, 1266.0)
        );
        s.3.insert("layout-mode".to_string(), OwnedValue::from(2u32));
        let p = s.placement("Meta-1").unwrap();
        assert!(!p.logical_layout);
        assert_eq!(p.layout_size(), (1170.0, 2532.0));
        // Scale 1 is the same in both modes.
        assert_eq!(
            s.placement("Meta-0").unwrap().layout_size(),
            (1280.0, 800.0)
        );
    }

    #[test]
    fn the_state_signature_matches_mutters() {
        assert_eq!(
            State::SIGNATURE.to_string(),
            "(ua((ssss)a(siiddada{sv})a{sv})a(iiduba(ssss)a{sv})a{sv})"
        );
    }
}
