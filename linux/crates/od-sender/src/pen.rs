//! Apple Pencil (§6.1) as a uinput virtual pen: pressure, tilt, hover and
//! proximity, plus the normalized-to-device mapping.
//!
//! A Wayland client cannot inject tablet-tool events (`zwp_tablet_tool_v2`
//! has no client side), so the sender adds a real input device through
//! `/dev/uinput` and libinput hands it to the compositor like a plugged-in
//! tablet. Touch and scroll keep using `zwlr_virtual_pointer_v1`; the iPad
//! already rejects fingers while the pen is down, so the two never fight.
//!
//! The pure [`State`] and [`Map`] carry every decision (phases, tilt,
//! coordinates); [`Device`] is the kernel ABI below them so the state machine
//! is tested without `/dev/uinput`.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;

use opendisplay_proto::control::{Pencil, PencilPhase, Proximity};
use tracing::debug;

use crate::backend::LayoutRect;

/// The device name users see in compositor and app tablet settings.
pub const DEVICE_NAME: &str = "OpenDisplay Pen";

/// ABS_X/ABS_Y and ABS_PRESSURE range; the same range Wacom-style devices use.
const RANGE: i32 = 65_535;
/// ABS_DISTANCE reported in hover; any positive value means "not touching".
const HOVER_DISTANCE: i32 = 50;
/// Physical width libinput reports for the tablet, in millimetres. The
/// height follows the output's aspect ratio, so niri's aspect-ratio
/// correction is the identity.
const PHYS_WIDTH_MM: f64 = 300.0;
/// libinput reads raw tilt as degrees only when `resolution` is units per
/// radian; with 0 it assumes the Wacom ±64° range and clips our values.
const TILT_RESOLUTION: i32 = 57; // 180/π, one unit per degree

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;

const BTN_TOOL_PEN: u16 = 0x140;
const BTN_TOUCH: u16 = 0x14a;
const BTN_STYLUS: u16 = 0x14b;
const BTN_STYLUS2: u16 = 0x14c;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_PRESSURE: u16 = 0x18;
const ABS_DISTANCE: u16 = 0x19;
const ABS_TILT_X: u16 = 0x1a;
const ABS_TILT_Y: u16 = 0x1b;

const INPUT_PROP_DIRECT: u16 = 0x01;

// linux/uinput.h, generic _IOC encoding (x86_64, aarch64 and 32-bit arm).
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_ABS_SETUP: libc::c_ulong = 0x401c_5504;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_ABSBIT: libc::c_ulong = 0x4004_5567;
const UI_SET_PROPBIT: libc::c_ulong = 0x4004_556e;

/// Where the receiver's surface sits inside the area the compositor maps an
/// absolute tablet over, as fractions of the device range.
///
/// The compositor maps a tablet without an output setting over the bounding
/// box of every output (niri: `global_bounding_rectangle`), so the pen has to
/// be aimed at the virtual display's share of that box. [`Map::full`] is the
/// output-is-the-whole-layout case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Map {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

impl Map {
    /// The whole device range: the compositor maps it over the output alone.
    pub const fn full() -> Self {
        Self {
            left: 0.0,
            top: 0.0,
            width: 1.0,
            height: 1.0,
        }
    }

    /// `target`'s share of `layout`, both in the compositor's logical
    /// coordinates (the units `place` uses).
    pub fn within(target: LayoutRect, layout: LayoutRect) -> Self {
        if layout.width <= 0 || layout.height <= 0 {
            return Self::full();
        }
        let left = ((target.x - layout.x) as f64 / layout.width as f64).clamp(0.0, 1.0);
        let top = ((target.y - layout.y) as f64 / layout.height as f64).clamp(0.0, 1.0);
        Self {
            left,
            top,
            width: (target.width as f64 / layout.width as f64).clamp(0.0, 1.0 - left),
            height: (target.height as f64 / layout.height as f64).clamp(0.0, 1.0 - top),
        }
    }

    /// Normalized receiver coordinates (§7) to the device's absolute range.
    pub fn point(&self, x: f64, y: f64) -> (i32, i32) {
        let x = self.left + x.clamp(0.0, 1.0) * self.width;
        let y = self.top + y.clamp(0.0, 1.0) * self.height;
        // `f64::clamp` keeps NaN; casting it saturates to 0.
        let units = |v: f64| ((v.clamp(0.0, 1.0) * RANGE as f64).round() as i32).clamp(0, RANGE);
        (units(x), units(y))
    }
}

/// The axes the pen device reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Pressure,
    Distance,
    TiltX,
    TiltY,
}

impl Axis {
    fn code(self) -> u16 {
        match self {
            Self::X => ABS_X,
            Self::Y => ABS_Y,
            Self::Pressure => ABS_PRESSURE,
            Self::Distance => ABS_DISTANCE,
            Self::TiltX => ABS_TILT_X,
            Self::TiltY => ABS_TILT_Y,
        }
    }
}

/// The buttons the pen device reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// Tool in range of the tablet (`BTN_TOOL_PEN`).
    ToolPen,
    /// Tip on the surface (`BTN_TOUCH`).
    Touch,
}

impl Button {
    fn code(self) -> u16 {
        match self {
            Self::ToolPen => BTN_TOOL_PEN,
            Self::Touch => BTN_TOUCH,
        }
    }
}

/// One evdev change, before the `SYN_REPORT` that ends its frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Axis(Axis, i32),
    Button(Button, bool),
}

/// UIKit altitude is radians above the surface (0 flat, π/2 upright); Linux
/// tablet tilt is the projected angle away from vertical, in degrees. This is
/// the W3C conversion between the two, not a small-angle approximation:
/// `tilt_x = atan(cos(azimuth) / tan(altitude))`, `tilt_y` with `sin`.
pub fn tilt(azimuth: f64, altitude: f64) -> (i32, i32) {
    if !azimuth.is_finite() || !altitude.is_finite() {
        return (0, 0);
    }
    let altitude = altitude.clamp(0.0, std::f64::consts::FRAC_PI_2);
    if altitude <= 1e-9 {
        // Flat: each axis is fully tilted, or zero if the pen points along it.
        let axis = |v: f64| {
            if v > 1e-9 {
                90
            } else if v < -1e-9 {
                -90
            } else {
                0
            }
        };
        return (axis(azimuth.cos()), axis(azimuth.sin()));
    }
    let tan_alt = altitude.tan();
    let tilt_x = (azimuth.cos() / tan_alt).atan().to_degrees();
    let tilt_y = (azimuth.sin() / tan_alt).atan().to_degrees();
    (tilt_axis(tilt_x), tilt_axis(tilt_y))
}

fn tilt_axis(degrees: f64) -> i32 {
    if !degrees.is_finite() {
        return 0;
    }
    degrees.round().clamp(-90.0, 90.0) as i32
}

/// §6.1 pressure is 0..1; the device reports 0..65535.
fn pressure_units(p: f64) -> i32 {
    if !p.is_finite() {
        return 0;
    }
    (p.clamp(0.0, 1.0) * RANGE as f64).round() as i32
}

/// The pen's protocol state: when the tool is in range, when the tip is
/// down, and the evdev changes each message becomes.
#[derive(Debug, Clone)]
pub struct State {
    map: Map,
    in_range: bool,
    down: bool,
}

impl State {
    pub fn new(map: Map) -> Self {
        Self {
            map,
            in_range: false,
            down: false,
        }
    }

    /// The display moved or was reconfigured; the next event uses this map.
    pub fn set_map(&mut self, map: Map) {
        self.map = map;
    }

    /// `pencil` (§6.1): down, move, up and hover. A move or down that arrives
    /// without proximity (a lost first message) still enters range.
    pub fn pencil(&mut self, p: &Pencil) -> Vec<Change> {
        if !p.x.is_finite() || !p.y.is_finite() {
            // The tip must still lift; keep the last valid position.
            if self.down && matches!(p.phase, PencilPhase::Up | PencilPhase::Hover) {
                self.down = false;
                return vec![
                    Change::Axis(Axis::Pressure, 0),
                    Change::Axis(Axis::Distance, HOVER_DISTANCE),
                    Change::Button(Button::Touch, false),
                ];
            }
            return Vec::new();
        }
        let mut out = Vec::new();
        match p.phase {
            PencilPhase::Down => {
                self.enter(&mut out);
                let pressure = pressure_units(p.pressure);
                self.point(p, pressure, 0, &mut out);
                if !self.down {
                    self.down = true;
                    out.push(Change::Button(Button::Touch, true));
                }
            }
            PencilPhase::Move => {
                self.enter(&mut out);
                let (pressure, distance) = if self.down {
                    (pressure_units(p.pressure), 0)
                } else {
                    (0, HOVER_DISTANCE)
                };
                self.point(p, pressure, distance, &mut out);
            }
            PencilPhase::Up => {
                // A spurious up: the iPad sends one up per down.
                if !self.down {
                    return out;
                }
                self.point(p, 0, HOVER_DISTANCE, &mut out);
                self.down = false;
                out.push(Change::Button(Button::Touch, false));
            }
            PencilPhase::Hover => {
                if self.down {
                    // The tip left the glass; hover continues in range.
                    self.down = false;
                    out.push(Change::Axis(Axis::Pressure, 0));
                    out.push(Change::Button(Button::Touch, false));
                }
                self.enter(&mut out);
                self.point(p, 0, HOVER_DISTANCE, &mut out);
            }
        }
        out
    }

    /// Release everything this pen owns (leaving the tablet's range).
    pub fn release(&mut self) -> Vec<Change> {
        let mut out = Vec::new();
        if self.down {
            self.down = false;
            out.push(Change::Button(Button::Touch, false));
            out.push(Change::Axis(Axis::Pressure, 0));
        }
        if self.in_range {
            self.in_range = false;
            out.push(Change::Button(Button::ToolPen, false));
        }
        out
    }

    /// `proximity` (§6.1): enter or leave the tablet's range. Idempotent: the
    /// iPad repeats enter around a stroke and leave after it.
    pub fn proximity(&mut self, p: &Proximity) -> Vec<Change> {
        let mut out = Vec::new();
        if p.entering {
            // A duplicate enter while the tip is down must not zero its
            // pressure or switch it to hover.
            if self.down || !p.x.is_finite() || !p.y.is_finite() {
                return out;
            }
            self.enter(&mut out);
            let (x, y) = self.map.point(p.x, p.y);
            out.extend([
                Change::Axis(Axis::X, x),
                Change::Axis(Axis::Y, y),
                Change::Axis(Axis::Pressure, 0),
                Change::Axis(Axis::Distance, HOVER_DISTANCE),
            ]);
        } else {
            if self.down {
                self.down = false;
                out.push(Change::Button(Button::Touch, false));
                out.push(Change::Axis(Axis::Pressure, 0));
            }
            if self.in_range {
                self.in_range = false;
                out.push(Change::Button(Button::ToolPen, false));
            }
        }
        out
    }

    fn enter(&mut self, out: &mut Vec<Change>) {
        if !self.in_range {
            self.in_range = true;
            out.push(Change::Button(Button::ToolPen, true));
        }
    }

    fn point(&self, p: &Pencil, pressure: i32, distance: i32, out: &mut Vec<Change>) {
        let (x, y) = self.map.point(p.x, p.y);
        let (tilt_x, tilt_y) = tilt(p.azimuth, p.altitude);
        out.extend([
            Change::Axis(Axis::X, x),
            Change::Axis(Axis::Y, y),
            Change::Axis(Axis::Pressure, pressure),
            Change::Axis(Axis::Distance, distance),
            Change::Axis(Axis::TiltX, tilt_x),
            Change::Axis(Axis::TiltY, tilt_y),
        ]);
    }
}

/// `/dev/uinput`'s ABI, cut down to what the pen uses (linux/uinput.h,
/// linux/input.h). `libc::timeval` keeps the event struct correct on 32-bit.
#[repr(C)]
#[derive(Clone, Copy)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(C)]
struct AbsSetup {
    code: u16,
    pad: u16,
    absinfo: AbsInfo,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    time: libc::timeval,
    type_: u16,
    code: u16,
    value: i32,
}

/// The uinput side of the pen: one device, removed when this drops.
pub struct Device {
    file: File,
}

impl Device {
    /// Create the device. `aspect` (width/height) sets the physical size
    /// libinput reports, so niri does not stretch the pen's coordinates.
    pub fn open(name: &str, aspect: f64) -> io::Result<Self> {
        let file = OpenOptions::new().write(true).open("/dev/uinput")?;
        let fd = file.as_raw_fd();
        set_bit(fd, UI_SET_EVBIT, EV_KEY)?;
        set_bit(fd, UI_SET_EVBIT, EV_ABS)?;
        for key in [BTN_TOOL_PEN, BTN_TOUCH, BTN_STYLUS, BTN_STYLUS2] {
            set_bit(fd, UI_SET_KEYBIT, key)?;
        }
        // Physical size follows the output aspect: niri preserves the
        // tablet's aspect ratio when it maps one over an output.
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect.clamp(0.1, 10.0)
        } else {
            4.0 / 3.0
        };
        let res_x = (RANGE as f64 / PHYS_WIDTH_MM).round().max(1.0) as i32;
        let res_y = (RANGE as f64 * aspect / PHYS_WIDTH_MM).round().max(1.0) as i32;
        for (code, abs) in [
            (ABS_X, AbsInfo::new(0, RANGE, res_x)),
            (ABS_Y, AbsInfo::new(0, RANGE, res_y)),
            (ABS_PRESSURE, AbsInfo::new(0, RANGE, 0)),
            (ABS_DISTANCE, AbsInfo::new(0, 255, 0)),
            (ABS_TILT_X, AbsInfo::new(-90, 90, TILT_RESOLUTION)),
            (ABS_TILT_Y, AbsInfo::new(-90, 90, TILT_RESOLUTION)),
        ] {
            set_bit(fd, UI_SET_ABSBIT, code)?;
            let setup = AbsSetup {
                code,
                pad: 0,
                absinfo: abs,
            };
            let r = unsafe { libc::ioctl(fd, UI_ABS_SETUP, &setup) };
            if r < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        set_bit(fd, UI_SET_PROPBIT, INPUT_PROP_DIRECT)?;

        let mut setup = UinputSetup {
            id: InputId {
                bustype: 0x03,  // BUS_USB: what libinput expects for hotplug
                vendor: 0x0d15, // "ODIS", as Mac/InputInjector.swift
                product: 0x0102,
                version: 1,
            },
            name: [0; 80],
            ff_effects_max: 0,
        };
        let bytes = name.as_bytes();
        if bytes.len() >= setup.name.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "pen device name too long",
            ));
        }
        setup.name[..bytes.len()].copy_from_slice(bytes);
        let r = unsafe { libc::ioctl(fd, UI_DEV_SETUP, &setup) };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        let r = unsafe { libc::ioctl(fd, UI_DEV_CREATE) };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        debug!("pen: {name} added");
        Ok(Self { file })
    }

    /// Write one frame (all changes, then `SYN_REPORT`).
    pub fn emit(&mut self, changes: &[Change]) -> io::Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let zero = libc::timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        let mut events = Vec::with_capacity(changes.len() + 1);
        for change in changes {
            let (type_, code, value) = match *change {
                Change::Axis(axis, v) => (EV_ABS, axis.code(), v),
                Change::Button(button, down) => (EV_KEY, button.code(), i32::from(down)),
            };
            events.push(InputEvent {
                time: zero,
                type_,
                code,
                value,
            });
        }
        events.push(InputEvent {
            time: zero,
            type_: EV_SYN,
            code: SYN_REPORT,
            value: 0,
        });
        // SAFETY: InputEvent is repr(C) plain data, events owns the bytes.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                events.as_ptr().cast::<u8>(),
                std::mem::size_of_val(events.as_slice()),
            )
        };
        self.file.write_all(bytes)
    }
}

impl AbsInfo {
    const fn new(minimum: i32, maximum: i32, resolution: i32) -> Self {
        Self {
            value: 0,
            minimum,
            maximum,
            fuzz: 0,
            flat: 0,
            resolution,
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}

fn set_bit(fd: i32, request: libc::c_ulong, bit: u16) -> io::Result<()> {
    let r = unsafe { libc::ioctl(fd, request, bit as libc::c_int) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// `/dev/input/eventN` whose kernel name is `name`, while the device exists.
pub fn node_named(name: &str) -> Option<std::path::PathBuf> {
    for entry in std::fs::read_dir("/sys/class/input").ok()?.flatten() {
        let file = entry.file_name();
        let Some(event) = file.to_str().and_then(|f| f.strip_prefix("event")) else {
            continue;
        };
        let name_file = entry.path().join("device/name");
        let Ok(found) = std::fs::read_to_string(name_file) else {
            continue;
        };
        if found.trim() == name {
            return Some(std::path::PathBuf::from(format!("/dev/input/event{event}")));
        }
    }
    None
}

/// Whether `/dev/uinput` can be opened; `doctor` reports it, and a session
/// keeps touch and scroll without it.
pub fn uinput_writable() -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .open("/dev/uinput")
        .map(|_| ())
}

/// A pen device and its protocol state.
pub struct Pen {
    device: Device,
    state: State,
}

impl Pen {
    pub fn open(map: Map, aspect: f64) -> io::Result<Self> {
        Ok(Self {
            device: Device::open(DEVICE_NAME, aspect)?,
            state: State::new(map),
        })
    }

    pub fn set_map(&mut self, map: Map) {
        self.state.set_map(map);
    }

    pub fn pencil(&mut self, p: &Pencil) -> io::Result<()> {
        self.device.emit(&self.state.pencil(p))
    }

    pub fn proximity(&mut self, p: &Proximity) -> io::Result<()> {
        self.device.emit(&self.state.proximity(p))
    }

    /// Best-effort tip-up/tool-leave before the device is destroyed.
    pub fn release(&mut self) -> io::Result<()> {
        self.device.emit(&self.state.release())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> LayoutRect {
        LayoutRect {
            x,
            y,
            width,
            height,
        }
    }

    fn pencil(phase: PencilPhase, x: f64, y: f64, pressure: f64) -> Pencil {
        Pencil {
            phase,
            x,
            y,
            pressure,
            azimuth: 0.0,
            altitude: std::f64::consts::FRAC_PI_2,
            rotation: 0.0,
            t: None,
        }
    }

    fn at(changes: &[Change], axis: Axis) -> Option<i32> {
        changes.iter().find_map(|c| match c {
            Change::Axis(a, v) if *a == axis => Some(*v),
            _ => None,
        })
    }

    fn pressed(changes: &[Change], button: Button) -> Option<bool> {
        changes.iter().find_map(|c| match c {
            Change::Button(b, down) if *b == button => Some(*down),
            _ => None,
        })
    }

    #[test]
    fn tilt_is_the_projected_angle_in_degrees() {
        use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        // Upright: no tilt.
        assert_eq!(tilt(0.0, FRAC_PI_2), (0, 0));
        // Flat, pointing along +x and +y (the two axes).
        assert_eq!(tilt(0.0, 0.0), (90, 0));
        assert_eq!(tilt(FRAC_PI_2, 0.0), (0, 90));
        assert_eq!(tilt(PI, 0.0), (-90, 0));
        // 45 degrees off vertical along +x: 45 degrees, no y tilt.
        assert_eq!(tilt(0.0, FRAC_PI_4), (45, 0));
        // 45 degrees off vertical at 45 degrees azimuth: 35/35, not 32/32.
        assert_eq!(tilt(FRAC_PI_4, FRAC_PI_4), (35, 35));
        // A flat diagonal pen is at 90 degrees on both axes.
        assert_eq!(tilt(FRAC_PI_4, -1.0), (90, 90));
        assert_eq!(tilt(f64::NAN, f64::NAN), (0, 0));
    }

    #[test]
    fn pressure_is_zero_to_65535() {
        assert_eq!(pressure_units(0.0), 0);
        assert_eq!(pressure_units(0.5), 32_768);
        assert_eq!(pressure_units(1.0), RANGE);
        assert_eq!(pressure_units(2.0), RANGE);
        assert_eq!(pressure_units(-1.0), 0);
        assert_eq!(pressure_units(f64::NAN), 0);
    }

    #[test]
    fn the_map_follows_the_output_inside_the_layout() {
        // A 1512x982 laptop at 0,0 and the iPad's 2732x2048 output at scale 2
        // to its right: logical 1366x1024 at 1512,0.
        let ipad = rect(1512, 0, 1366, 1024);
        let layout = rect(0, 0, 2878, 1024);
        let map = Map::within(ipad, layout);
        let (x, y) = map.point(0.0, 0.0);
        assert_eq!((x, y), (34_430, 0));
        let (x, y) = map.point(1.0, 1.0);
        assert_eq!((x, y), (RANGE, RANGE));
        // The middle of the iPad is not the middle of the desktop.
        let (x, _) = map.point(0.5, 0.5);
        assert!(x > 45_000, "{x}");
        // Out-of-range input clamps onto the output.
        assert_eq!(map.point(-1.0, 2.0), (34_430, RANGE));
    }

    #[test]
    fn a_full_map_is_the_output_alone() {
        let map = Map::full();
        assert_eq!(map.point(0.0, 0.0), (0, 0));
        assert_eq!(map.point(0.5, 0.5), (32_768, 32_768));
        assert_eq!(map.point(1.0, 1.0), (RANGE, RANGE));
        // A layout with no size falls back to the whole device range.
        assert_eq!(
            Map::within(rect(10, 10, 100, 100), rect(0, 0, 0, 0)),
            Map::full()
        );
    }

    #[test]
    fn a_stroke_hovers_draws_and_lifts() {
        let mut st = State::new(Map::full());
        let enter = st.proximity(&Proximity {
            entering: true,
            x: 0.25,
            y: 0.25,
        });
        assert_eq!(pressed(&enter, Button::ToolPen), Some(true));
        assert_eq!(at(&enter, Axis::Pressure), Some(0));
        assert_eq!(at(&enter, Axis::Distance), Some(HOVER_DISTANCE));

        let down = st.pencil(&pencil(PencilPhase::Down, 0.3, 0.4, 0.6));
        assert_eq!(pressed(&down, Button::Touch), Some(true));
        assert_eq!(at(&down, Axis::Pressure), Some(39_321));
        assert_eq!(at(&down, Axis::Distance), Some(0));

        let moved = st.pencil(&pencil(PencilPhase::Move, 0.5, 0.5, 0.8));
        assert_eq!(pressed(&moved, Button::Touch), None);
        assert_eq!(at(&moved, Axis::Pressure), Some(52_428));
        assert_eq!(at(&moved, Axis::X), Some(32_768));

        let up = st.pencil(&pencil(PencilPhase::Up, 0.5, 0.5, 0.0));
        assert_eq!(pressed(&up, Button::Touch), Some(false));
        assert_eq!(at(&up, Axis::Pressure), Some(0));
        assert_eq!(at(&up, Axis::Distance), Some(HOVER_DISTANCE));

        let leave = st.proximity(&Proximity {
            entering: false,
            x: 0.5,
            y: 0.5,
        });
        assert_eq!(pressed(&leave, Button::ToolPen), Some(false));
        assert_eq!(pressed(&leave, Button::Touch), None);
    }

    #[test]
    fn a_down_without_proximity_still_enters_range() {
        let mut st = State::new(Map::full());
        let down = st.pencil(&pencil(PencilPhase::Down, 0.5, 0.5, 0.5));
        assert_eq!(pressed(&down, Button::ToolPen), Some(true));
        assert_eq!(pressed(&down, Button::Touch), Some(true));
    }

    #[test]
    fn repeated_proximity_and_up_do_not_repeat_transitions() {
        let mut st = State::new(Map::full());
        let first = st.proximity(&Proximity {
            entering: true,
            x: 0.5,
            y: 0.5,
        });
        assert_eq!(pressed(&first, Button::ToolPen), Some(true));
        assert!(
            st.proximity(&Proximity {
                entering: true,
                x: 0.6,
                y: 0.6,
            })
            .iter()
            .all(|c| !matches!(c, Change::Button(..)))
        );
        assert!(
            st.pencil(&pencil(PencilPhase::Up, 0.5, 0.5, 0.0))
                .is_empty()
        );
        let leave = st.proximity(&Proximity {
            entering: false,
            x: 0.5,
            y: 0.5,
        });
        assert_eq!(pressed(&leave, Button::ToolPen), Some(false));
        assert!(
            st.proximity(&Proximity {
                entering: false,
                x: 0.5,
                y: 0.5,
            })
            .is_empty()
        );
    }

    #[test]
    fn hover_while_down_lifts_the_tip() {
        let mut st = State::new(Map::full());
        st.pencil(&pencil(PencilPhase::Down, 0.5, 0.5, 0.7));
        let hover = st.pencil(&pencil(PencilPhase::Hover, 0.6, 0.6, 0.0));
        assert_eq!(pressed(&hover, Button::Touch), Some(false));
        assert_eq!(at(&hover, Axis::Pressure), Some(0));
        assert_eq!(at(&hover, Axis::Distance), Some(HOVER_DISTANCE));
        assert!(pressed(&hover, Button::ToolPen).is_none());
    }

    #[test]
    fn leaving_while_down_releases_the_tip_first() {
        let mut st = State::new(Map::full());
        st.pencil(&pencil(PencilPhase::Down, 0.5, 0.5, 0.7));
        let leave = st.proximity(&Proximity {
            entering: false,
            x: 0.5,
            y: 0.5,
        });
        assert_eq!(
            leave,
            [
                Change::Button(Button::Touch, false),
                Change::Axis(Axis::Pressure, 0),
                Change::Button(Button::ToolPen, false),
            ]
        );
    }

    #[test]
    fn a_move_without_down_is_hover() {
        let mut st = State::new(Map::full());
        st.proximity(&Proximity {
            entering: true,
            x: 0.1,
            y: 0.1,
        });
        let moved = st.pencil(&pencil(PencilPhase::Move, 0.4, 0.4, 0.9));
        assert_eq!(pressed(&moved, Button::Touch), None);
        assert_eq!(at(&moved, Axis::Pressure), Some(0));
        assert_eq!(at(&moved, Axis::Distance), Some(HOVER_DISTANCE));
    }

    #[test]
    fn a_duplicate_enter_while_down_is_ignored() {
        let mut st = State::new(Map::full());
        st.pencil(&pencil(PencilPhase::Down, 0.5, 0.5, 0.7));
        let enter = st.proximity(&Proximity {
            entering: true,
            x: 0.6,
            y: 0.6,
        });
        assert!(enter.is_empty(), "{enter:?}");
    }

    #[test]
    fn non_finite_coordinates_do_not_move_the_pen() {
        let mut st = State::new(Map::full());
        st.proximity(&Proximity {
            entering: true,
            x: 0.2,
            y: 0.2,
        });
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(
                st.pencil(&pencil(PencilPhase::Move, bad, 0.5, 0.5))
                    .is_empty()
            );
            assert!(
                st.proximity(&Proximity {
                    entering: true,
                    x: bad,
                    y: bad,
                })
                .is_empty()
            );
        }
        // A valid event still works afterwards.
        let moved = st.pencil(&pencil(PencilPhase::Move, 0.4, 0.4, 0.0));
        assert_eq!(at(&moved, Axis::X), Some(26_214));

        // A bad up still lifts the tip.
        st.pencil(&pencil(PencilPhase::Down, 0.4, 0.4, 0.5));
        let up = st.pencil(&pencil(PencilPhase::Up, f64::NAN, 0.4, 0.0));
        assert_eq!(pressed(&up, Button::Touch), Some(false));
        assert_eq!(at(&up, Axis::Pressure), Some(0));
    }

    /// The uinput ABI is checked against the kernel where the host allows it;
    /// CI containers usually have no /dev/uinput, so skip there.
    #[test]
    fn release_lifts_tip_and_leaves_range() {
        let mut st = State::new(Map::full());
        st.proximity(&Proximity {
            entering: true,
            x: 0.5,
            y: 0.5,
        });
        st.pencil(&pencil(PencilPhase::Down, 0.5, 0.5, 0.7));
        let out = st.release();
        assert_eq!(pressed(&out, Button::Touch), Some(false));
        assert_eq!(at(&out, Axis::Pressure), Some(0));
        assert_eq!(pressed(&out, Button::ToolPen), Some(false));
        assert!(st.release().is_empty());
    }

    #[test]
    fn nan_hover_while_down_lifts_the_tip() {
        let mut st = State::new(Map::full());
        st.pencil(&pencil(PencilPhase::Down, 0.5, 0.5, 0.7));
        let out = st.pencil(&pencil(PencilPhase::Hover, f64::NAN, 0.5, 0.0));
        assert_eq!(pressed(&out, Button::Touch), Some(false));
        assert_eq!(at(&out, Axis::Pressure), Some(0));
    }

    #[test]
    fn the_uinput_device_is_a_direct_tablet() {
        if uinput_writable().is_err() {
            eprintln!("skipping: /dev/uinput is not writable here");
            return;
        }
        let name = format!("OpenDisplay Pen test {}", std::process::id());
        let device = Device::open(&name, 4.0 / 3.0).expect("create the pen device");
        let mut node = node_named(&name);
        for _ in 0..100 {
            if node.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            node = node_named(&name);
        }
        let node = node.expect("the event node appears in /sys/class/input");
        assert!(
            node.to_string_lossy().starts_with("/dev/input/event"),
            "{}",
            node.display()
        );
        let class = node
            .file_name()
            .and_then(|n| n.to_str())
            .expect("event node name");
        let properties =
            std::fs::read_to_string(format!("/sys/class/input/{class}/device/properties"))
                .expect("device properties");
        let properties = u32::from_str_radix(properties.trim().trim_start_matches("0x"), 16)
            .expect("hex properties");
        // The properties file is a bitmask; INPUT_PROP_DIRECT is a bit number.
        assert!(properties & (1 << INPUT_PROP_DIRECT) != 0);
        drop(device);
        // The kernel removes the node; udev may take a moment to drop sysfs.
        for _ in 0..50 {
            if node_named(&name).is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{name} stayed in /sys/class/input after UI_DEV_DESTROY");
    }
}
