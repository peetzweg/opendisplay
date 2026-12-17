//! The virtual display driver's modes: the desktop the planner picks for
//! each receiver we ship, in both orientations, so the virtual monitor can
//! take it pixel for pixel. `install-driver` writes them to the driver's
//! `vdd_settings.xml`. No Windows API, so it unit-tests anywhere.

use opendisplay_proto::control::{Hello, Panel, VideoCap};

use crate::desktop::{self, DesktopOptions, ScalePolicy};

/// The MTT driver silently creates no monitor at all with more than about
/// 85 modes (measured: 84 worked, 88 did not). Every mode is one size at
/// 60 Hz, with no global refresh rates (each would add a mode per size).
pub const MAX_MODES: usize = 84;

/// A receiver panel in landscape, as its `hello.panel` says: pixels, scale
/// and "looks like" points (the Mac receiver sends them), plus the H.264 size
/// its decoder offers when that is below the panel.
struct Receiver(u32, u32, f64, Option<(u32, u32)>, Option<(u32, u32)>);

#[rustfmt::skip]
const RECEIVERS: &[Receiver] = &[
    // iPad
    Receiver(2752, 2064, 2.0, None, None), // Pro 13" (M4)
    Receiver(2732, 2048, 2.0, None, None), // Pro 12.9", Air 13"
    Receiver(2420, 1668, 2.0, None, None), // Pro 11" (M4)
    Receiver(2388, 1668, 2.0, None, None), // Pro 11" (1st-4th gen), Air 11"
    Receiver(2360, 1640, 2.0, None, None), // Air (4th/5th gen), iPad (10th/11th gen)
    Receiver(2266, 1488, 2.0, None, None), // mini (6th/7th gen)
    Receiver(2224, 1668, 2.0, None, None), // Pro 10.5", Air (3rd gen)
    Receiver(2160, 1620, 2.0, None, None), // iPad (7th-9th gen)
    Receiver(2048, 1536, 2.0, None, None), // mini 5, older iPads
    // iPhone
    Receiver(2868, 1320, 3.0, None, None), // 16 Pro Max
    Receiver(2796, 1290, 3.0, None, None), // 14 Pro Max, 15 Plus/Pro Max, 16 Plus
    Receiver(2778, 1284, 3.0, None, None), // 12/13 Pro Max, 14 Plus
    Receiver(2622, 1206, 3.0, None, None), // 16 Pro
    Receiver(2556, 1179, 3.0, None, None), // 14 Pro, 15, 15 Pro, 16
    Receiver(2532, 1170, 3.0, None, None), // 12, 13, 14
    Receiver(2436, 1125, 3.0, None, None), // X, XS, 11 Pro
    Receiver(2340, 1080, 3.0, None, None), // 12/13 mini
    Receiver(1792, 828, 2.0, None, None),  // XR, 11
    Receiver(1334, 750, 2.0, None, None),  // SE
    // Android (sizes from arifburhan/opendisplay-win d6599aa)
    Receiver(2560, 1600, 2.0, None, None),  // 16:10: Galaxy Tab S, Pixel Tablet, Xiaomi Pad
    Receiver(1920, 1200, 1.5, None, None),  // 16:10: Galaxy Tab A, most mid-range tablets
    Receiver(1280, 800, 1.0, None, None),   // 16:10: budget tablets
    Receiver(2000, 1200, 1.5, None, None),  // 5:3: Lenovo Tab P11/M10
    Receiver(2000, 1200, 1.5, None, Some((1800, 1080))), // the same with a 1080p decoder
    Receiver(2400, 1080, 2.75, None, None), // 20:9 phones
    // Mac receiver, full screen at the default "looks like". Notched
    // MacBooks announce the panel minus the menu-bar strip: not listed yet.
    Receiver(2560, 1600, 2.0, Some((1440, 900)), None),  // MacBook Air 13" (M1), 13" MacBook Pro
    Receiver(3072, 1920, 2.0, Some((1536, 960)), None),  // 16" MacBook Pro (Intel)
    Receiver(4480, 2520, 2.0, Some((2240, 1260)), None), // iMac 24" (H.264 caps it to 4096x2304)
    Receiver(5120, 2880, 2.0, Some((2560, 1440)), None), // Studio Display, iMac 27" 5K (same)
    // Monitors behind the Linux, Windows and Mac receivers
    Receiver(1920, 1080, 1.0, None, None),
    Receiver(2560, 1440, 1.0, None, None),
    Receiver(3840, 2160, 1.5, None, None),
];

fn hello(
    (w, h): (u32, u32),
    scale: f64,
    points: Option<(u32, u32)>,
    h264: Option<(u32, u32)>,
) -> Hello {
    Hello {
        pv: Some(3),
        panel: Some(Panel {
            pixels_wide: Some(w),
            pixels_high: Some(h),
            scale: Some(scale),
            points_wide: points.map(|p| p.0),
            points_high: points.map(|p| p.1),
            ..Default::default()
        }),
        video_caps: h264.map(|(mw, mh)| {
            vec![VideoCap {
                codec: desktop::H264.into(),
                max_width: Some(mw),
                max_height: Some(mh),
                max_frame_rate: Some(60),
                max_pixels_per_second: None,
            }]
        }),
        ..Default::default()
    }
}

/// The modes, landscape and portrait, as the sender's default (`--scale
/// mac`, also the tray app's) plans them.
pub fn modes() -> Vec<(u32, u32)> {
    let opts = DesktopOptions {
        scale: ScalePolicy::Mac,
        max_fps: None,
        max_output_edge: None,
    };
    let mut out = Vec::new();
    let turn = |s: Option<(u32, u32)>| s.map(|(a, b)| (b, a));
    for &Receiver(w, h, scale, points, h264) in RECEIVERS {
        for hello in [
            hello((w, h), scale, points, h264),
            hello((h, w), scale, turn(points), turn(h264)),
        ] {
            if let Ok(p) = desktop::plan(&hello, &opts) {
                let mode = (p.output.width, p.output.height);
                if !out.contains(&mode) {
                    out.push(mode);
                }
            }
        }
    }
    out
}

/// The driver's `vdd_settings.xml`: one monitor with [`modes`]. The driver
/// renders on `<friendlyname>default</friendlyname>` unless install-driver
/// names a GPU there.
pub fn settings_xml() -> String {
    settings_xml_for(&modes())
}

/// [`modes`] and then `extra` (sizes a display size needs on this PC, see
/// `size`), as far as the driver's limit allows.
pub fn with_extra(extra: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut all = modes();
    for mode in extra {
        if !all.contains(mode) && all.len() < MAX_MODES {
            all.push(*mode);
        }
    }
    all
}

/// Whether adding `wanted` after the `extra` sizes already added on this PC
/// (`install-driver --modes`) gives the driver all of them: past
/// `MAX_MODES` the newest are left out, and asking again changes nothing.
pub fn fits(extra: &[(u32, u32)], wanted: &[(u32, u32)]) -> bool {
    let mut all = extra.to_vec();
    for mode in wanted {
        if !all.contains(mode) {
            all.push(*mode);
        }
    }
    let offered = with_extra(&all);
    wanted.iter().all(|m| offered.contains(m))
}

/// The lines of `opendisplay.modes`, `<width>x<height>` each.
pub fn parse_extra(text: &str) -> Vec<(u32, u32)> {
    let mode = |l: &str| {
        let (w, h) = l.trim().split_once('x')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    };
    text.lines().filter_map(mode).collect()
}

/// `vdd_settings.xml` with these modes.
pub fn settings_xml_for(modes: &[(u32, u32)]) -> String {
    let resolutions: String = modes
        .iter()
        .map(|(w, h)| {
            format!(
                "        <resolution>\n            <width>{w}</width>\n            \
                 <height>{h}</height>\n            <refresh_rate>60</refresh_rate>\n        \
                 </resolution>\n"
            )
        })
        .collect();
    format!(
        "<?xml version='1.0' encoding='utf-8'?>
<vdd_settings>
    <monitors>
        <count>1</count>
    </monitors>
    <gpu>
        <friendlyname>default</friendlyname>
    </gpu>
    <global>
        <!-- No global refresh rates: each one adds a mode per resolution, and
             the driver creates no monitor beyond ~85 modes. -->
    </global>
    <resolutions>
{resolutions}    </resolutions>
    <options>
        <CustomEdid>false</CustomEdid>
        <PreventSpoof>false</PreventSpoof>
        <EdidCeaOverride>false</EdidCeaOverride>
        <HardwareCursor>true</HardwareCursor>
        <SDR10bit>false</SDR10bit>
        <HDRPlus>false</HDRPlus>
        <logging>false</logging>
        <debuglogging>false</debuglogging>
    </options>
</vdd_settings>
"
    )
    .replace('\n', "\r\n")
}

/// The sizes in a `vdd_settings.xml`, ours or another tool's.
pub fn parse(xml: &str) -> Vec<(u32, u32)> {
    let value = |s: &str, tag: &str| {
        let start = s.find(&format!("<{tag}>"))? + tag.len() + 2;
        let end = start + s[start..].find('<')?;
        s[start..end].trim().parse().ok()
    };
    xml.split("<resolution>")
        .skip(1)
        .filter_map(|r| Some((value(r, "width")?, value(r, "height")?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_modes_follow_the_table_and_respect_the_limit() {
        let table = modes();
        let extra = parse_extra("810x1080\r\n1080x810\nnot a mode\n2048x1536\n");
        assert_eq!(extra, [(810, 1080), (1080, 810), (2048, 1536)]);
        let all = with_extra(&extra);
        // 2048x1536 is in the table already.
        assert_eq!(all.len(), table.len() + 2);
        assert_eq!(all[..table.len()], table[..]);
        assert_eq!(parse(&settings_xml_for(&all)), all);
        let many: Vec<(u32, u32)> = (0..200).map(|n| (3000 + 2 * n, 2000)).collect();
        assert_eq!(with_extra(&many).len(), MAX_MODES);
    }

    #[test]
    fn a_size_past_the_drivers_limit_does_not_fit() {
        let room = MAX_MODES - modes().len();
        assert!(room >= 2, "room for a size in both orientations");
        assert!(fits(&[], &[(810, 1080), (1080, 810)]));
        assert!(fits(&[], &[(2048, 1536)]), "in the table already");
        // The added sizes fill the rest: the next one would be left out.
        let full: Vec<(u32, u32)> = (0..room as u32).map(|n| (3000 + 2 * n, 2000)).collect();
        assert!(fits(&full, &full[..1]));
        assert!(!fits(&full, &[(810, 1080)]));
    }
    use opendisplay_proto::ControlMessage;

    /// The planner's hello fixtures, shared with the Linux sender.
    macro_rules! fixture {
        ($name:literal) => {
            (
                $name,
                include_str!(concat!(
                    "../../../linux/crates/opendisplay-session/tests/fixtures/hello/",
                    $name,
                    ".json"
                )),
            )
        };
    }

    const FIXTURES: &[(&str, &str)] = &[
        fixture!("ipad-air-2"),
        fixture!("ipad-pro-12.9"),
        fixture!("iphone-15-pro-landscape"),
        fixture!("iphone-15-pro-portrait"),
        fixture!("legacy-ipad"),
        fixture!("mac-1080p-1x"),
        fixture!("mac-5k"),
    ];

    /// The same receiver turned a quarter: every size swapped.
    fn turned(h: &Hello) -> Hello {
        let mut t = h.clone();
        (t.pixels_wide, t.pixels_high) = (h.pixels_high, h.pixels_wide);
        (t.max_encode_wide, t.max_encode_high) = (h.max_encode_high, h.max_encode_wide);
        if let Some(p) = &mut t.panel {
            (p.pixels_wide, p.pixels_high) = (p.pixels_high, p.pixels_wide);
            (p.points_wide, p.points_high) = (p.points_high, p.points_wide);
        }
        for c in t.video_caps.iter_mut().flatten() {
            (c.max_width, c.max_height) = (c.max_height, c.max_width);
        }
        t
    }

    #[test]
    fn every_fixture_plans_an_exact_mode_in_both_orientations() {
        let modes = modes();
        let opts = DesktopOptions {
            scale: ScalePolicy::Mac,
            max_fps: None,
            max_output_edge: None,
        };
        for (name, json) in FIXTURES {
            let Ok(ControlMessage::Hello(h)) = ControlMessage::parse(json.trim().as_bytes()) else {
                panic!("{name}: not a hello");
            };
            for (how, h) in [("as is", h.clone()), ("turned", turned(&h))] {
                let p = desktop::plan(&h, &opts).unwrap();
                let mode = (p.output.width, p.output.height);
                assert!(
                    modes.contains(&mode),
                    "{name} {how}: {mode:?} is not a mode"
                );
            }
        }
    }

    #[test]
    fn within_the_drivers_limit_and_no_duplicates() {
        let modes = modes();
        assert!(modes.len() <= MAX_MODES, "{} modes", modes.len());
        let mut sorted = modes.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), modes.len());
    }

    #[test]
    fn the_settings_list_every_mode_once() {
        let xml = settings_xml();
        assert_eq!(parse(&xml), modes());
        assert!(xml.contains("<width>2556</width>\r\n            <height>1176</height>"));
        assert!(xml.contains("<friendlyname>default</friendlyname>"));
        assert!(!xml.replace("\r\n", "").contains('\n'));
    }
}
