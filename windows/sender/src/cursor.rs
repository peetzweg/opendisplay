//! Cursor forwarding (§6.2): position at input rate and the sprite as a PNG,
//! separate from the video so the pointer moves at input latency.

use base64::Engine;
use opendisplay_proto::control::CursorImg;
use windows::Win32::Foundation::{HANDLE, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::monitor::Rect;

/// Base64 must stay under the §4 control-message limit.
const MAX_PNG: usize = 24_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CursorPos {
    pub x: f64,
    pub y: f64,
    pub visible: bool,
}

/// Where the pointer is relative to `rect`, and the current cursor handle.
pub fn poll(rect: &Rect) -> (CursorPos, Option<HCURSOR>) {
    unsafe {
        let mut ci = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if GetCursorInfo(&mut ci).is_err() {
            return (
                CursorPos {
                    x: 0.0,
                    y: 0.0,
                    visible: false,
                },
                None,
            );
        }
        let POINT { x, y } = ci.ptScreenPos;
        let inside = x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;
        let showing = ci.flags.0 & CURSOR_SHOWING.0 != 0;
        let w = (rect.right - rect.left).max(1) as f64;
        let h = (rect.bottom - rect.top).max(1) as f64;
        (
            CursorPos {
                x: (x - rect.left) as f64 / w,
                y: (y - rect.top) as f64 / h,
                visible: inside && showing,
            },
            (!ci.hCursor.is_invalid()).then_some(ci.hCursor),
        )
    }
}

/// Read a bitmap as top-down BGRA rows.
unsafe fn bitmap_bgra(bmp: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(
            bmp.into(),
            size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as _),
        ) == 0
        {
            return None;
        }
        let (w, h) = (bm.bmWidth as u32, bm.bmHeight as u32);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(
            dc,
            bmp,
            0,
            h,
            Some(buf.as_mut_ptr() as _),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        (lines > 0).then_some((w, h, buf))
    }
}

/// A cursor's image: size, top-down RGBA, hotspot.
struct Sprite {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
    hot: (u32, u32),
}

/// Read the image of `cursor`.
unsafe fn read_sprite(cursor: HCURSOR) -> Option<Sprite> {
    unsafe {
        let mut ii = ICONINFO::default();
        GetIconInfo(cursor.into(), &mut ii).ok()?;
        let color = (!ii.hbmColor.is_invalid())
            .then(|| bitmap_bgra(ii.hbmColor))
            .flatten();
        let mask = (!ii.hbmMask.is_invalid())
            .then(|| bitmap_bgra(ii.hbmMask))
            .flatten();
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor.into());
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask.into());
        }
        let (w, h, rgba) = match (color, mask) {
            (Some((w, h, bgra)), mask) => {
                let has_alpha = bgra.chunks(4).any(|p| p[3] != 0);
                let mut rgba = Vec::with_capacity(bgra.len());
                for (i, p) in bgra.chunks(4).enumerate() {
                    let a = if has_alpha {
                        p[3]
                    } else {
                        // Alpha from the AND mask: set bit = transparent.
                        match &mask {
                            Some((_, _, m)) if m[i * 4] != 0 => 0,
                            _ => 255,
                        }
                    };
                    rgba.extend_from_slice(&[p[2], p[1], p[0], a]);
                }
                (w, h, rgba)
            }
            (None, Some((w, h2, m))) => {
                // Monochrome: AND mask on top, XOR mask below.
                let h = h2 / 2;
                let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                for i in 0..(w * h) as usize {
                    let and = m[i * 4] != 0;
                    let xor = m[(i + (w * h) as usize) * 4] != 0;
                    rgba.extend_from_slice(match (and, xor) {
                        (true, false) => &[0, 0, 0, 0],
                        (false, false) => &[0, 0, 0, 255],
                        (false, true) => &[255, 255, 255, 255],
                        // Screen inversion has no PNG equivalent: draw it dark.
                        (true, true) => &[0, 0, 0, 200],
                    });
                }
                (w, h, rgba)
            }
            _ => return None,
        };
        Some(Sprite {
            w,
            h,
            rgba,
            hot: (ii.xHotspot, ii.yHotspot),
        })
    }
}

fn png_of(s: &Sprite) -> Option<Vec<u8>> {
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, s.w, s.h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&s.rgba).ok()?;
    }
    (png_bytes.len() <= MAX_PNG).then_some(png_bytes)
}

/// How much larger Windows draws the pointer on the monitor at `rect` than
/// the cursor's own image (see `monitor::pointer_scale`).
fn pointer_scale(rect: &Rect) -> f64 {
    unsafe {
        let r = RECT {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        };
        let monitor = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
        let (mut x, mut y) = (96u32, 96u32);
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_err() {
            return 1.0;
        }
        crate::monitor::pointer_scale(x, GetDpiForSystem())
    }
}

/// The sprite of `cursor` as a `cursorImg` message for a display of `rect`,
/// at the size Windows draws it there.
pub fn sprite(cursor: HCURSOR, rect: &Rect) -> Option<CursorImg> {
    unsafe {
        let base = read_sprite(cursor)?;
        let scale = pointer_scale(rect);
        // The size it has on that screen, in the screen's pixels.
        let (shown_w, shown_h) = (f64::from(base.w) * scale, f64::from(base.h) * scale);
        // A sharp image of that size, where the cursor comes with one (the
        // system's do); else the receiver stretches the small one.
        let large = (scale > 1.05)
            .then(|| {
                let copy = CopyImage(
                    HANDLE(cursor.0),
                    IMAGE_CURSOR,
                    shown_w.round() as i32,
                    shown_h.round() as i32,
                    LR_COPYFROMRESOURCE,
                )
                .ok()?;
                let copy = HCURSOR(copy.0);
                let sprite = read_sprite(copy);
                // The cursor itself is returned when it has no other size.
                if copy != cursor {
                    let _ = DestroyCursor(copy);
                }
                sprite.filter(|s| s.w > base.w)
            })
            .flatten();
        let (image, png_bytes) = match large.and_then(|s| png_of(&s).map(|p| (s, p))) {
            Some(sharp) => sharp,
            None => {
                let p = png_of(&base)?;
                (base, p)
            }
        };
        let dw = (rect.right - rect.left).max(1) as f64;
        let dh = (rect.bottom - rect.top).max(1) as f64;
        Some(CursorImg {
            nw: shown_w / dw,
            nh: shown_h / dh,
            ax: f64::from(image.hot.0) / f64::from(image.w),
            ay: f64::from(image.hot.1) / f64::from(image.h),
            png: base64::engine::general_purpose::STANDARD.encode(&png_bytes),
        })
    }
}
