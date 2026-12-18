//! Input injection for `touch` / `scroll` (§6.1) through
//! `zwlr_virtual_pointer_v1`, targeted at the virtual output so normalised
//! coordinates (§7) map onto it directly. Runs on its own thread because a
//! Wayland event queue is not `Send`.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use opendisplay_proto::control::{Pencil, Proximity, Scroll, Touch, TouchPhase};
use tracing::{debug, warn};

use crate::backend::{DisplayInfo, InputSink, LayoutRect};
use crate::bounded::{BoundedThread, DROP_JOIN};
use crate::pen;
use crate::wayland::registry;
use wayland_client::protocol::{wl_output, wl_pointer, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1, zwlr_virtual_pointer_v1,
};

const BTN_LEFT: u32 = 0x110;

#[derive(Debug)]
enum InputCmd {
    Touch(Touch),
    Scroll(Scroll),
    Pencil(Pencil),
    Proximity(Proximity),
    /// Move without pressing (used by the self-test).
    Move {
        x: f64,
        y: f64,
    },
    Stop,
}

struct State {
    seat: Option<wl_seat::WlSeat>,
    outputs: HashMap<u32, (wl_output::WlOutput, String, (i32, i32))>,
    manager: Option<zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1>,
    manager_version: u32,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(registry.bind(name, 1, qh, ()))
                }
                "wl_output" if version >= 4 => {
                    let o: wl_output::WlOutput = registry.bind(name, 4, qh, name);
                    state.outputs.insert(name, (o, String::new(), (0, 0)));
                }
                "zwlr_virtual_pointer_manager_v1" => {
                    let v = version.min(2);
                    state.manager_version = v;
                    state.manager = Some(registry.bind(name, v, qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_output::WlOutput, u32> for State {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(o) = state.outputs.get_mut(global) else {
            return;
        };
        match event {
            wl_output::Event::Name { name } => o.1 = name,
            wl_output::Event::Mode {
                flags,
                width,
                height,
                ..
            } if flags
                .into_result()
                .is_ok_and(|f| f.contains(wl_output::Mode::Current)) =>
            {
                o.2 = (width, height);
            }
            _ => {}
        }
    }
}

macro_rules! noop_dispatch {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
noop_dispatch!(
    wl_seat::WlSeat,
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1
);

pub struct InputInjector {
    tx: mpsc::Sender<InputCmd>,
    thread: BoundedThread,
}

impl InputInjector {
    /// Start the injector thread for the output named `output_name`;
    /// `scale` is the output scale, used to turn video pixels into logical pixels
    /// for scroll deltas. `pen_map` aims the virtual pen at the output's share
    /// of the compositor's layout; `pen_aspect` is its width/height, for the
    /// physical size libinput reports.
    pub fn start(
        output_name: &str,
        scale: f64,
        pen_map: Option<pen::Map>,
        pen_aspect: f64,
    ) -> Result<InputInjector> {
        let (tx, rx) = mpsc::channel::<InputCmd>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
        let name = output_name.to_string();
        let thread = BoundedThread::spawn("input", move || {
            let r = injector_thread(&name, scale, pen_map, pen_aspect, rx, &ready_tx);
            if let Err(e) = r {
                let _ = ready_tx.send(Err(e));
            }
        })?;
        ready_rx.recv().context("input thread died")??;
        Ok(InputInjector { tx, thread })
    }

    fn send(&self, cmd: InputCmd) {
        let _ = self.tx.send(cmd);
    }

    /// Move the pointer without pressing; `x`/`y` normalised to the output.
    pub fn move_to(&self, x: f64, y: f64) {
        self.send(InputCmd::Move { x, y });
    }
}

impl InputSink for InputInjector {
    fn touch(&mut self, t: &Touch) {
        self.send(InputCmd::Touch(t.clone()));
    }

    fn scroll(&mut self, s: &Scroll) {
        self.send(InputCmd::Scroll(s.clone()));
    }

    fn pencil(&mut self, p: &Pencil) {
        self.send(InputCmd::Pencil(p.clone()));
    }

    fn proximity(&mut self, p: &Proximity) {
        self.send(InputCmd::Proximity(p.clone()));
    }
}

impl Drop for InputInjector {
    /// Waits (bounded) for the thread to release a held button and destroy
    /// the pointer: the compositor keeps the seat's button count, and the
    /// process may exit right after this.
    fn drop(&mut self) {
        let _ = self.tx.send(InputCmd::Stop);
        self.thread.join_within(DROP_JOIN);
    }
}

fn injector_thread(
    output_name: &str,
    scale: f64,
    pen_map: Option<pen::Map>,
    pen_aspect: f64,
    rx: mpsc::Receiver<InputCmd>,
    ready: &mpsc::Sender<Result<()>>,
) -> Result<()> {
    let conn = Connection::connect_to_env().context("connecting to Wayland")?;
    let mut queue = conn.new_event_queue::<State>();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut st = State {
        seat: None,
        outputs: HashMap::new(),
        manager: None,
        manager_version: 0,
    };
    queue.roundtrip(&mut st)?;
    queue.roundtrip(&mut st)?;
    let manager = st
        .manager
        .clone()
        .context("compositor lacks zwlr_virtual_pointer_manager_v1")?;
    let (output, _, (w, h)) = st
        .outputs
        .values()
        .find(|(_, n, _)| n == output_name)
        .cloned()
        .with_context(|| format!("no output {output_name}"))?;
    if w <= 0 || h <= 0 {
        bail!("output {output_name} has no mode yet");
    }
    let pointer = if st.manager_version >= 2 {
        manager.create_virtual_pointer_with_output(st.seat.as_ref(), Some(&output), &qh, ())
    } else {
        warn!(
            "virtual pointer manager v1: cannot bind to the output; absolute motion uses the whole layout"
        );
        manager.create_virtual_pointer(st.seat.as_ref(), &qh, ())
    };
    // Pointer input is ready now; the pen is optional and is created after,
    // so a slow /dev/uinput add cannot delay touch and scroll.
    let _ = ready.send(Ok(()));
    let mut pen = match pen_map {
        Some(map) => match pen::Pen::open(map, pen_aspect) {
            Ok(p) => Some(p),
            Err(e) => {
                warn!(
                    "pen injection unavailable ({e}); touch and scroll still work. \
                     Make /dev/uinput writable: install the udev rule from the README, or join the input group"
                );
                None
            }
        },
        None => {
            debug!("pen: no output layout; pen injection disabled");
            None
        }
    };
    let start = Instant::now();
    let time = |start: Instant| start.elapsed().as_millis() as u32;
    // Extents are the output's physical size; x/y are normalised (§7).
    let (xe, ye) = (w as u32, h as u32);
    let to_abs = |x: f64, y: f64| {
        (
            (x.clamp(0.0, 1.0) * xe as f64).round() as u32,
            (y.clamp(0.0, 1.0) * ye as f64).round() as u32,
        )
    };
    let mut pressed = false;
    for cmd in rx {
        match cmd {
            InputCmd::Stop => break,
            InputCmd::Move { x, y } => {
                let (ax, ay) = to_abs(x, y);
                pointer.motion_absolute(time(start), ax, ay, xe, ye);
                pointer.frame();
            }
            InputCmd::Pencil(p) => {
                if let Some(pn) = pen.as_mut() {
                    if let Err(e) = pn.pencil(&p) {
                        warn!("pen: {e}; dropping the virtual pen");
                        pen = None;
                    }
                }
            }
            InputCmd::Proximity(p) => {
                if let Some(pn) = pen.as_mut() {
                    if let Err(e) = pn.proximity(&p) {
                        warn!("pen: {e}; dropping the virtual pen");
                        pen = None;
                    }
                }
            }
            InputCmd::Touch(t) => {
                let (ax, ay) = to_abs(t.x, t.y);
                pointer.motion_absolute(time(start), ax, ay, xe, ye);
                pointer.frame();
                match t.phase {
                    TouchPhase::Began => {
                        if !pressed {
                            pointer.button(time(start), BTN_LEFT, wl_pointer::ButtonState::Pressed);
                            pointer.frame();
                            pressed = true;
                        }
                    }
                    TouchPhase::Moved => {}
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        if pressed {
                            pointer.button(
                                time(start),
                                BTN_LEFT,
                                wl_pointer::ButtonState::Released,
                            );
                            pointer.frame();
                            pressed = false;
                        }
                    }
                }
            }
            InputCmd::Scroll(s) => {
                // §6.1: deltas in video pixels with natural-scrolling sign
                // (content follows the fingers). wl_pointer's positive vertical
                // axis scrolls content up, so the sign flips; units are logical pixels.
                pointer.axis_source(wl_pointer::AxisSource::Finger);
                if s.dy != 0.0 {
                    pointer.axis(time(start), wl_pointer::Axis::VerticalScroll, -s.dy / scale);
                }
                if s.dx != 0.0 {
                    pointer.axis(
                        time(start),
                        wl_pointer::Axis::HorizontalScroll,
                        -s.dx / scale,
                    );
                }
                pointer.frame();
            }
        }
        conn.flush()?;
        queue.dispatch_pending(&mut st)?;
    }
    if pressed {
        pointer.button(time(start), BTN_LEFT, wl_pointer::ButtonState::Released);
        pointer.frame();
    }
    if let Some(mut pn) = pen.take() {
        if let Err(e) = pn.release() {
            warn!("pen: release on exit failed: {e}");
        }
    }
    pointer.destroy();
    let _ = queue.roundtrip(&mut st);
    debug!("input thread done");
    Ok(())
}

/// The pen's device rectangle: the output inside the bounding box of every
/// output. niri maps an absolute tablet over that box unless its config pins
/// tablets to one output (`input { tablet { map-to-output } }`), so this lands
/// the pen on the virtual display without any desktop config. Hyprland and
/// Sway are expected to do the same; their pen mapping is not tested.
///
/// `None` when the output or the layout is not in the snapshot: the pen then
/// stays off instead of guessing a rectangle. Read once per display; a moved
/// output is picked up when the session reopens or reconfigures the display.
pub fn pen_map(info: &DisplayInfo) -> Option<pen::Map> {
    for attempt in 0..3 {
        let snap = match registry::snapshot() {
            Ok(s) => s,
            Err(e) => {
                debug!("pen: no layout ({e:#}); not mapping the pen");
                return None;
            }
        };
        // One output is the whole device range, with or without xdg-output.
        if snap.outputs.len() == 1 && snap.outputs[0].name == info.name {
            return Some(pen::Map::full());
        }
        // With several outputs, every one needs xdg-output geometry; the
        // fallback (wl_output geometry) is 0,0 on wlroots and would put a
        // stroke on the wrong monitor.
        let target = match snap.output(&info.name).and_then(|o| o.xdg_logical_rect()) {
            Some(target) => target,
            None => {
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
                debug!(
                    "pen: no xdg-output rect for {}; not mapping the pen",
                    info.name
                );
                return None;
            }
        };
        let rects: Vec<LayoutRect> =
            match snap.outputs.iter().map(|o| o.xdg_logical_rect()).collect() {
                Some(rects) => rects,
                None => {
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        continue;
                    }
                    debug!("pen: not every output has an xdg-output rect; not mapping the pen");
                    return None;
                }
            };
        let Some(layout) = union(rects.into_iter()) else {
            if attempt < 2 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                continue;
            }
            debug!("pen: layout has no usable output rect; not mapping the pen");
            return None;
        };
        if target.width <= 0 || target.height <= 0 {
            return None;
        }
        let map = pen::Map::within(target, layout);
        debug!("pen: {target:?} inside {layout:?} -> {map:?}");
        return Some(map);
    }
    None
}

/// The smallest rectangle containing every output, in logical pixels.
fn union(rects: impl Iterator<Item = LayoutRect>) -> Option<LayoutRect> {
    let mut rects = rects.filter(|r| r.width > 0 && r.height > 0);
    let first = rects.next()?;
    let (mut x0, mut y0) = (first.x, first.y);
    let (mut x1, mut y1) = (first.x + first.width, first.y + first.height);
    for r in rects {
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.width);
        y1 = y1.max(r.y + r.height);
    }
    Some(LayoutRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

#[cfg(test)]
mod tests {
    use super::{LayoutRect, union};

    fn r(x: i32, y: i32, width: i32, height: i32) -> LayoutRect {
        LayoutRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn the_layout_box_contains_every_output() {
        let both = union([r(0, 0, 1512, 982), r(-1920, -100, 1920, 1080)].into_iter()).unwrap();
        assert_eq!(both, r(-1920, -100, 3432, 1082));
        assert_eq!(union([r(0, 0, 0, 0)].into_iter()), None);
        assert_eq!(union(std::iter::empty()), None);
    }
}
