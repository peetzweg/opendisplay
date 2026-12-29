//! Scale and position for our virtual monitor through
//! `org.gnome.Mutter.DisplayConfig.ApplyMonitorsConfig`. The call replaces the
//! whole layout, so every other logical monitor is passed through exactly
//! as `GetCurrentState` reported it before our virtual monitor existed: mode,
//! scale, transform, primary, and the per-monitor colour mode, RGB range and
//! underscanning. The pre-`RecordVirtual` snapshot matters because Mutter can
//! reset existing fractional scales when the virtual monitor is added (#627).
//! Method 1 (temporary): nothing is written to monitors.xml, and Mutter
//! restores the previous layout when the virtual monitor goes away.

use std::collections::HashMap;

use anyhow::{Result, bail};
use zbus::zvariant::{OwnedValue, Type, Value};

use super::mutter::State;
use crate::backend::Position;

/// One logical monitor of `ApplyMonitorsConfig`: `(iiduba(ssa{sv}))`.
#[derive(Debug, PartialEq, serde::Serialize, Type)]
pub struct LogicalConfig {
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    pub transform: u32,
    pub primary: bool,
    pub monitors: Vec<(String, String, HashMap<String, OwnedValue>)>,
}

/// `layout-mode` 1 positions in logical pixels, 2 in physical ones.
pub fn logical_layout(state: &State) -> bool {
    state
        .3
        .get("layout-mode")
        .and_then(|v| u32::try_from(v).ok())
        .is_none_or(|m| m == 1)
}

/// The scale nearest to `want` among the ones Mutter supports for the mode.
pub fn nearest_scale(supported: &[f64], want: f64) -> f64 {
    supported
        .iter()
        .copied()
        .min_by(|a, b| (a - want).abs().total_cmp(&(b - want).abs()))
        .unwrap_or(1.0)
}

/// The per-monitor properties `ApplyMonitorsConfig` takes, carried over from
/// `GetCurrentState` so the user's settings survive.
fn carried_props(props: &HashMap<String, OwnedValue>) -> HashMap<String, OwnedValue> {
    let mut out = HashMap::new();
    for (from, to) in [
        ("color-mode", "color-mode"),
        ("rgb-range", "rgb-range"),
        ("is-underscanning", "enable_underscanning"),
    ] {
        if let Some(v) = props.get(from).and_then(|v| v.try_clone().ok()) {
            out.insert(to.to_string(), v);
        }
    }
    out
}

/// Whether `before` can still be replayed on `current`: the same other
/// monitors are there, and each one's current mode is still one of its modes.
/// A monitor unplugged, added or reconfigured since the snapshot would make
/// Mutter reject the whole configuration.
pub fn compatible(current: &State, before: &State, ours: &str) -> bool {
    let current_others: Vec<_> = current.1.iter().filter(|m| m.0.0 != ours).collect();
    if current_others.len() != before.1.len() {
        return false;
    }
    before.1.iter().all(|m| {
        let Some(before_mode) = m.1.iter().find(|mode| mode.is_current()) else {
            return false;
        };
        current_others
            .iter()
            .any(|c| c.0 == m.0 && c.1.iter().any(|mode| mode.0 == before_mode.0))
    })
}

/// A complete configuration with `connector` at `scale` (nearest supported)
/// and `position`; every other logical monitor comes from `before` (the state
/// before our virtual monitor existed), or from `current` when `before` is
/// stale. `current` supplies our monitor's mode and supported scales, the
/// layout mode, and the serial `ApplyMonitorsConfig` needs. Returns the
/// configs and the scale applied.
pub fn plan(
    current: &State,
    before: &State,
    connector: &str,
    scale: f64,
    position: Position,
) -> Result<(Vec<LogicalConfig>, f64)> {
    fn in_state<'a>(
        state: &'a State,
        connector: &str,
    ) -> Option<(&'a super::mutter::Monitor, &'a super::mutter::Mode)> {
        state.1.iter().find(|m| m.0.0 == connector).and_then(|m| {
            m.1.iter()
                .find(|mode| mode.is_current())
                .map(|mode| (m, mode))
        })
    }
    let Some((_, our_mode)) = in_state(current, connector) else {
        bail!("{connector} has no current mode");
    };
    let scale = nearest_scale(&our_mode.5, scale);
    let logical = logical_layout(current);
    // Size in layout units for a mode at a scale.
    let size = |w: i32, h: i32, s: f64| {
        if logical {
            ((w as f64 / s).round() as i32, (h as f64 / s).round() as i32)
        } else {
            (w, h)
        }
    };
    let (ow, oh) = size(our_mode.1, our_mode.2, scale);

    let replay = if compatible(current, before, connector) {
        before
    } else {
        current
    };
    let mut others = Vec::new();
    for l in &replay.2 {
        if l.5.iter().any(|(c, ..)| c == connector) {
            continue;
        }
        let mut monitors = Vec::new();
        let mut extent = (0, 0);
        for (c, ..) in &l.5 {
            let Some((m, mode)) = in_state(replay, c) else {
                bail!("{c} has no current mode");
            };
            // A rotated monitor swaps width and height in the layout.
            let (w, h) = if l.3 % 2 == 1 {
                (mode.2, mode.1)
            } else {
                (mode.1, mode.2)
            };
            let (w, h) = size(w, h, l.2);
            extent = (extent.0.max(w), extent.1.max(h));
            monitors.push((c.clone(), mode.0.clone(), carried_props(&m.2)));
        }
        others.push((
            LogicalConfig {
                x: l.0,
                y: l.1,
                scale: l.2,
                transform: l.3,
                primary: l.4,
                monitors,
            },
            extent,
        ));
    }

    let right = others.iter().map(|(c, e)| c.x + e.0).max().unwrap_or(0);
    let bottom = others.iter().map(|(c, e)| c.y + e.1).max().unwrap_or(0);
    let (mut x, mut y) = match position {
        Position::AutoRight => (right, 0),
        Position::AutoDown => (0, bottom),
        Position::AutoLeft => (-ow, 0),
        Position::AutoUp => (0, -oh),
        Position::At(x, y) => (x, y),
    };
    let mut configs: Vec<LogicalConfig> = others.into_iter().map(|(c, _)| c).collect();
    // Mutter wants the layout's top-left at 0,0: shift everything.
    let min_x = configs.iter().map(|c| c.x).chain([x]).min().unwrap_or(0);
    let min_y = configs.iter().map(|c| c.y).chain([y]).min().unwrap_or(0);
    for c in &mut configs {
        c.x -= min_x;
        c.y -= min_y;
    }
    x -= min_x;
    y -= min_y;
    configs.push(LogicalConfig {
        x,
        y,
        scale,
        transform: 0,
        primary: false,
        monitors: vec![(connector.to_string(), our_mode.0.clone(), HashMap::new())],
    });
    Ok((configs, scale))
}

/// Whether `configs` already matches `state`: every logical monitor,
/// not only our virtual one, is placed, scaled, transformed and made primary
/// as planned. Applying it otherwise would leave Mutter's fallback layout in
/// place for the whole session.
pub fn already(state: &State, configs: &[LogicalConfig]) -> bool {
    if state.2.len() != configs.len() {
        return false;
    }
    configs.iter().all(|cfg| {
        state.2.iter().any(|l| {
            l.0 == cfg.x
                && l.1 == cfg.y
                && (l.2 - cfg.scale).abs() < 1e-6
                && l.3 == cfg.transform
                && l.4 == cfg.primary
                && l.5.len() == cfg.monitors.len()
                && cfg.monitors.iter().all(|(c, mode, _)| {
                    l.5.iter().any(|(lc, ..)| lc == c)
                        && state
                            .1
                            .iter()
                            .find(|m| m.0.0 == *c)
                            .and_then(|m| m.1.iter().find(|mm| mm.is_current()))
                            .is_some_and(|mm| mm.0 == *mode)
                })
        })
    })
}

/// `ApplyMonitorsConfig(serial, 1 = temporary, configs, {})`.
pub fn body(
    state: &State,
    configs: Vec<LogicalConfig>,
) -> (
    u32,
    u32,
    Vec<LogicalConfig>,
    HashMap<String, Value<'static>>,
) {
    (state.0, 1, configs, HashMap::new())
}

#[cfg(test)]
mod tests {
    use super::super::mutter::{Logical, Mode, Monitor};
    use super::*;

    fn mode(id: &str, w: i32, h: i32, scales: &[f64], current: bool) -> Mode {
        let mut p = HashMap::new();
        if current {
            p.insert("is-current".to_string(), OwnedValue::from(true));
        }
        Mode(id.into(), w, h, 60.0, 1.0, scales.to_vec(), p)
    }

    fn connector(c: &str) -> (String, String, String, String) {
        (c.into(), "v".into(), "p".into(), "s".into())
    }

    /// A laptop panel at 2x (rgb-range full), a rotated monitor at 1x, and
    /// our virtual monitor Mutter put on the right at 1x.
    fn state() -> State {
        let mut panel_props = HashMap::new();
        panel_props.insert("rgb-range".to_string(), OwnedValue::from(2u32));
        panel_props.insert("is-underscanning".to_string(), OwnedValue::from(false));
        panel_props.insert("display-name".to_string(), OwnedValue::from(true));
        let mut props = HashMap::new();
        props.insert("layout-mode".to_string(), OwnedValue::from(1u32));
        State(
            9,
            vec![
                Monitor(
                    connector("eDP-1"),
                    vec![mode("3024x1964@120", 3024, 1964, &[1.0, 2.0], true)],
                    panel_props,
                ),
                Monitor(
                    connector("DP-1"),
                    vec![mode("1920x1080@60", 1920, 1080, &[1.0], true)],
                    HashMap::new(),
                ),
                Monitor(
                    connector("Meta-1"),
                    vec![mode("1170x2532@120", 1170, 2532, &[1.0, 1.5, 2.0], true)],
                    HashMap::new(),
                ),
            ],
            vec![
                Logical(0, 0, 2.0, 0, true, vec![connector("eDP-1")], HashMap::new()),
                // Rotated 90 degrees: 1080 wide in the layout.
                Logical(
                    1512,
                    0,
                    1.0,
                    1,
                    false,
                    vec![connector("DP-1")],
                    HashMap::new(),
                ),
                Logical(
                    2592,
                    0,
                    1.0,
                    0,
                    false,
                    vec![connector("Meta-1")],
                    HashMap::new(),
                ),
            ],
            props,
        )
    }

    fn find<'a>(c: &'a [LogicalConfig], name: &str) -> &'a LogicalConfig {
        c.iter().find(|l| l.monitors[0].0 == name).unwrap()
    }

    #[test]
    fn scale_snaps_to_what_mutter_supports() {
        assert_eq!(nearest_scale(&[1.0, 1.5, 2.0], 3.0), 2.0);
        assert_eq!(nearest_scale(&[1.0, 1.5, 2.0], 1.4), 1.5);
        assert_eq!(nearest_scale(&[], 2.0), 1.0);
    }

    #[test]
    fn others_pass_through_unchanged_and_ours_goes_right() {
        let (c, scale) = plan(&state(), &state(), "Meta-1", 3.0, Position::AutoRight).unwrap();
        assert_eq!(scale, 2.0);
        let panel = find(&c, "eDP-1");
        assert_eq!(
            (panel.x, panel.y, panel.scale, panel.primary),
            (0, 0, 2.0, true)
        );
        assert_eq!(panel.monitors[0].1, "3024x1964@120");
        // Only the settings ApplyMonitorsConfig takes, renamed where needed.
        let props = &panel.monitors[0].2;
        assert_eq!(props.len(), 2);
        assert_eq!(
            u32::try_from(props["rgb-range"].try_clone().unwrap()).unwrap(),
            2
        );
        assert!(props.contains_key("enable_underscanning"));
        let dp = find(&c, "DP-1");
        assert_eq!((dp.x, dp.transform), (1512, 1));
        // Right of the rotated monitor: 1512 + 1080.
        let ours = find(&c, "Meta-1");
        assert_eq!(
            (ours.x, ours.y, ours.scale, ours.primary),
            (2592, 0, 2.0, false)
        );
    }

    #[test]
    fn left_and_up_shift_the_others() {
        let (c, _) = plan(&state(), &state(), "Meta-1", 2.0, Position::AutoLeft).unwrap();
        // 1170 / 2 = 585 logical pixels wide.
        assert_eq!(find(&c, "Meta-1").x, 0);
        assert_eq!(find(&c, "eDP-1").x, 585);
        assert_eq!(find(&c, "DP-1").x, 1512 + 585);
        let (c, _) = plan(&state(), &state(), "Meta-1", 1.0, Position::AutoUp).unwrap();
        assert_eq!((find(&c, "Meta-1").x, find(&c, "Meta-1").y), (0, 0));
        assert_eq!(find(&c, "eDP-1").y, 2532);
    }

    #[test]
    fn an_unknown_connector_is_an_error() {
        assert!(plan(&state(), &state(), "Meta-9", 1.0, Position::AutoRight).is_err());
    }

    #[test]
    fn replays_other_monitors_from_before_virtual_monitor_was_added() {
        // Before RecordVirtual: DP-4 at 125% (2048 logical pixels wide).
        let before = State(
            9,
            vec![Monitor(
                connector("DP-4"),
                vec![mode("2560x1440@300", 2560, 1440, &[1.0, 1.25, 1.5], true)],
                HashMap::new(),
            )],
            vec![Logical(
                0,
                0,
                1.25,
                0,
                true,
                vec![connector("DP-4")],
                HashMap::new(),
            )],
            HashMap::new(),
        );
        // Right after RecordVirtual, Mutter reports DP-4 reset to 1.0 and
        // Meta-0 placed at x=2560.
        let current = State(
            10,
            vec![
                Monitor(
                    connector("DP-4"),
                    vec![mode("2560x1440@300", 2560, 1440, &[1.0, 1.25, 1.5], true)],
                    HashMap::new(),
                ),
                Monitor(
                    connector("Meta-0"),
                    vec![mode(
                        "1080x2400@120",
                        1080,
                        2400,
                        &[1.0, 2.6666667461395264],
                        true,
                    )],
                    HashMap::new(),
                ),
            ],
            vec![
                Logical(0, 0, 1.0, 0, true, vec![connector("DP-4")], HashMap::new()),
                Logical(
                    2560,
                    0,
                    1.0,
                    0,
                    false,
                    vec![connector("Meta-0")],
                    HashMap::new(),
                ),
            ],
            HashMap::new(),
        );
        let (c, scale) = plan(&current, &before, "Meta-0", 2.625, Position::AutoRight).unwrap();
        assert_eq!(scale, 2.6666667461395264);
        let dp = find(&c, "DP-4");
        assert_eq!((dp.x, dp.y, dp.scale, dp.primary), (0, 0, 1.25, true));
        let ours = find(&c, "Meta-0");
        // Right of DP-4's logical width 2560 / 1.25 = 2048, not 2560.
        assert_eq!(
            (ours.x, ours.y, ours.scale, ours.primary),
            (2048, 0, 2.6666667461395264, false)
        );
        // ApplyMonitorsConfig needs the current serial, not the old one.
        let b = body(&current, c);
        assert_eq!((b.0, b.1), (10, 1));
    }

    fn monitor(c: &str, id: &str, w: i32, h: i32) -> Monitor {
        Monitor(
            connector(c),
            vec![mode(id, w, h, &[1.0], true)],
            HashMap::new(),
        )
    }

    #[test]
    fn restores_physical_positions_and_primary_after_the_fallback_reorders_them() {
        // Before RecordVirtual: DP-2 secondary at 0,0, HDMI-1 primary at 1920,0.
        let before = State(
            7,
            vec![
                monitor("DP-2", "1920x1080@60", 1920, 1080),
                monitor("HDMI-1", "1920x1080@60", 1920, 1080),
            ],
            vec![
                Logical(0, 0, 1.0, 0, false, vec![connector("DP-2")], HashMap::new()),
                Logical(
                    1920,
                    0,
                    1.0,
                    0,
                    true,
                    vec![connector("HDMI-1")],
                    HashMap::new(),
                ),
            ],
            HashMap::new(),
        );
        // Mutter's create_linear fallback flips them and adds Meta-0.
        let current = State(
            8,
            vec![
                monitor("DP-2", "1920x1080@60", 1920, 1080),
                monitor("HDMI-1", "1920x1080@60", 1920, 1080),
                monitor("Meta-0", "1080x1920@60", 1080, 1920),
            ],
            vec![
                Logical(
                    0,
                    0,
                    1.0,
                    0,
                    true,
                    vec![connector("HDMI-1")],
                    HashMap::new(),
                ),
                Logical(
                    1920,
                    0,
                    1.0,
                    0,
                    false,
                    vec![connector("DP-2")],
                    HashMap::new(),
                ),
                Logical(
                    3840,
                    0,
                    1.0,
                    0,
                    false,
                    vec![connector("Meta-0")],
                    HashMap::new(),
                ),
            ],
            HashMap::new(),
        );
        let (c, scale) = plan(&current, &before, "Meta-0", 1.0, Position::AutoRight).unwrap();
        assert_eq!(scale, 1.0);
        let dp = find(&c, "DP-2");
        assert_eq!((dp.x, dp.y, dp.primary), (0, 0, false));
        let hdmi = find(&c, "HDMI-1");
        assert_eq!((hdmi.x, hdmi.y, hdmi.primary), (1920, 0, true));
        let ours = find(&c, "Meta-0");
        // Right of both outputs, where Mutter itself put it: the virtual-only
        // shortcut saw nothing to do and kept the swap.
        assert_eq!((ours.x, ours.y), (3840, 0));
        assert!(!already(&current, &c));
        let b = body(&current, c);
        assert_eq!((b.0, b.1), (8, 1));
    }

    #[test]
    fn already_requires_every_logical_monitor_to_match() {
        let (c, _) = plan(&state(), &state(), "Meta-1", 1.0, Position::AutoRight).unwrap();
        assert!(already(&state(), &c));
        let mut moved = state();
        moved.2[1].0 = 1600;
        assert!(!already(&moved, &c));
    }

    #[test]
    fn a_stale_before_keeps_the_current_layout_of_the_other_monitors() {
        let before = State(
            4,
            vec![Monitor(
                connector("DP-4"),
                vec![mode("2560x1440@300", 2560, 1440, &[1.0, 1.25], true)],
                HashMap::new(),
            )],
            vec![Logical(
                0,
                0,
                1.25,
                0,
                true,
                vec![connector("DP-4")],
                HashMap::new(),
            )],
            HashMap::new(),
        );
        // DP-4 no longer offers the snapshot's mode: replaying it would make
        // Mutter reject the whole configuration.
        let current = State(
            5,
            vec![
                monitor("DP-4", "1920x1080@60", 1920, 1080),
                Monitor(
                    connector("Meta-0"),
                    vec![mode("1080x2400@120", 1080, 2400, &[1.0], true)],
                    HashMap::new(),
                ),
            ],
            vec![
                Logical(0, 0, 1.0, 0, true, vec![connector("DP-4")], HashMap::new()),
                Logical(
                    1920,
                    0,
                    1.0,
                    0,
                    false,
                    vec![connector("Meta-0")],
                    HashMap::new(),
                ),
            ],
            HashMap::new(),
        );
        assert!(!compatible(&current, &before, "Meta-0"));
        let (c, _) = plan(&current, &before, "Meta-0", 1.0, Position::AutoRight).unwrap();
        let dp = find(&c, "DP-4");
        assert_eq!(
            (dp.x, dp.y, dp.scale, dp.monitors[0].1.as_str()),
            (0, 0, 1.0, "1920x1080@60")
        );
        assert_eq!(find(&c, "Meta-0").x, 1920);
    }

    #[test]
    fn the_body_has_mutters_signature() {
        use zbus::zvariant::DynamicType;
        let (c, _) = plan(&state(), &state(), "Meta-1", 1.0, Position::AutoRight).unwrap();
        let b = body(&state(), c);
        assert_eq!(b.signature().to_string(), "(uua(iiduba(ssa{sv}))a{sv})");
        assert_eq!((b.0, b.1), (9, 1));
    }
}
