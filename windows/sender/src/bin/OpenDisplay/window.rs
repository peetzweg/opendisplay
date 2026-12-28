//! The window, laid out after the Mac app's: a header, one row per device
//! with its state and a Connect / Disconnect button, the mode, the display
//! layout and a status footer. It opens next to the tray icon, and closing
//! it leaves the app running there.

use std::sync::atomic::Ordering;

use od_windows_sender::driver;
use od_windows_sender::session::Status;
use od_windows_sender::size::{self, DisplaySize, Sizing};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{
    ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, SetWindowTheme, TBM_SETPAGESIZE,
    TBM_SETPOS, TBM_SETRANGE, TBS_HORZ, TBS_NOTICKS,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SystemParametersInfoForDpi,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::tray::{
    DisplayMode, HWND_TRAY, LOG_ON, TrayStatus, Ui, dark_apps, icon_anchor, install_driver,
    log_path, open_path, quit, wide, with_ui,
};

/// Device rows the window has room for.
pub(crate) const MAX_ROWS: usize = 6;

const IDC_DISCONNECT_ALL: usize = 1001;
const IDC_EXTEND: usize = 1002;
const IDC_MIRROR: usize = 1003;
const IDC_ARRANGE: usize = 1004;
const IDC_LOGS: usize = 1005;
const IDC_QUIT: usize = 1006;
const IDC_ADD_SCREEN: usize = 1007;
const IDC_ADD_SIZE: usize = 1008;
const IDC_INSTALL_DRIVER: usize = 1009;
/// Brightness of row n: IDC_SUN + n.
const IDC_SUN: usize = 1300;
/// Connect / Disconnect of row n: IDC_ROW + n.
const IDC_ROW: usize = 1100;
/// Display size of row n: IDC_SIZE + n.
const IDC_SIZE: usize = 1200;

const CLASS: PCWSTR = w!("OpenDisplayWindow");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(
    WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0,
);
const EX_STYLE: WINDOW_EX_STYLE = WS_EX_CONTROLPARENT;

// In 96-dpi units.
const WIN_W: i32 = 460;
const PAD: i32 = 16;
const HEADER_H: i32 = 76;
const ROWS_TOP: i32 = HEADER_H + 38;
const ROW_H: i32 = 50;
const NOTE_H: i32 = 34;
/// Mode and display layout.
const BODY_H: i32 = 90;
const FOOTER_H: i32 = 44;
const BUTTON_W: i32 = 96;
const SIZE_W: i32 = 52;
const SUN_W: i32 = 34;
/// The brightness slider's own little window.
const SLIDER_W: i32 = 232;
const SLIDER_H: i32 = 44;
const SLIDER_CLASS: PCWSTR = w!("OpenDisplayBrightness");
/// The trackbar message that reads its position (commctrl.h: WM_USER).
const TBM_GETPOS: u32 = WM_USER;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}
/// The window's colours: Windows' light or dark mode for apps
/// (Settings > Personalization > Colors), followed when it changes.
#[derive(Clone, Copy)]
struct Theme {
    background: COLORREF,
    text: COLORREF,
    secondary: COLORREF,
    divider: COLORREF,
}

const LIGHT: Theme = Theme {
    background: rgb(255, 255, 255),
    text: rgb(28, 28, 30),
    secondary: rgb(110, 110, 115),
    divider: rgb(229, 229, 234),
};

/// The dark colours of Windows 11's own windows.
const DARK: Theme = Theme {
    background: rgb(32, 32, 32),
    text: rgb(255, 255, 255),
    secondary: rgb(170, 170, 175),
    divider: rgb(58, 58, 60),
};

static IS_DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn theme() -> Theme {
    if IS_DARK.load(Ordering::Relaxed) {
        DARK
    } else {
        LIGHT
    }
}
const DOT_ON: COLORREF = rgb(52, 199, 89);
const DOT_WAIT: COLORREF = rgb(255, 159, 10);
const DOT_FAILED: COLORREF = rgb(255, 69, 58);
const DOT_IDLE: COLORREF = rgb(190, 190, 195);

/// The window and its buttons (everything else is painted). All null when
/// it could not be created: the app then works from the tray menu alone.
#[derive(Clone, Copy, Default)]
pub(crate) struct Window {
    pub(crate) hwnd: HWND,
    disconnect_all: HWND,
    row_buttons: [HWND; MAX_ROWS],
    /// Display size of each device streamed to on a virtual screen.
    size_buttons: [HWND; MAX_ROWS],
    /// Opens the brightness slider of each device that offers its backlight.
    sun_buttons: [HWND; MAX_ROWS],
    /// The slider's window (hidden until a sun button opens it) and the
    /// slider in it.
    slider: HWND,
    track: HWND,
    add_screen: HWND,
    add_size: HWND,
    install_driver: HWND,
    extend: HWND,
    mirror: HWND,
    arrange: HWND,
    logs: HWND,
    quit: HWND,
}

impl Ui {
    fn scaled(&self, v: i32) -> i32 {
        v * self.dpi as i32 / 96
    }

    fn shown_rows(&self) -> usize {
        self.rows.len().min(MAX_ROWS)
    }

    /// The notes under the rows, in order: what the user can do about a
    /// device that cannot be streamed to, or not at its size.
    fn notes(&self) -> Notes {
        Notes {
            driver: self.driver_missing,
            usb: self.scan.usb_error.is_some(),
            screen: self.wants_screen(),
            size: !self.modes_missing.is_empty(),
        }
    }

    /// Where the part below the rows and notes starts.
    fn body_top(&self) -> i32 {
        ROWS_TOP + self.shown_rows().max(1) as i32 * ROW_H + self.notes().count() * NOTE_H + 6
    }

    /// The note about sizes the driver lacks.
    fn size_note(&self) -> String {
        match self.size_gaps().as_slice() {
            [(i, (w, h), (now_w, now_h))] => format!(
                "{} runs at {now_w}x{now_h}, not {w}x{h}.",
                self.rows[*i].name
            ),
            _ => "Some screens run at another size than chosen.".into(),
        }
    }

    /// Status dot colour, caption and button text of row `i`.
    fn row_view(&self, i: usize) -> (COLORREF, String, &'static str) {
        let row = &self.rows[i];
        let transport = match (row.cable.is_some(), row.on_net) {
            (true, true) => "USB · Wi-Fi",
            (true, false) => "USB",
            (false, true) => "Wi-Fi",
            (false, false) => "Not found",
        };
        if !self.connected(i) {
            return (DOT_IDLE, transport.to_string(), "Connect");
        }
        let waiting = || {
            (
                DOT_WAIT,
                format!("{transport} · Waiting: open OpenDisplay on it"),
            )
        };
        let (dot, caption) = match self.run_of(i) {
            Some(TrayStatus::Status(Status::Streaming {
                usb,
                extended,
                source,
                width,
                height,
                ..
            })) => {
                let link = if *usb { "USB" } else { "Wi-Fi" };
                if *extended && self.settings.display == DisplayMode::Extend {
                    (DOT_ON, format!("{link} · Extending, {width}x{height}"))
                } else {
                    (DOT_ON, format!("{link} · Mirroring {source}"))
                }
            }
            Some(TrayStatus::Status(Status::NoScreen(why)))
                if why.starts_with(od_windows_sender::monitor::NO_DRIVER) =>
            {
                (DOT_WAIT, format!("{transport} · Needs the display driver"))
            }
            Some(TrayStatus::Status(Status::NoScreen(_))) if self.wants_screen() => (
                DOT_WAIT,
                format!("{transport} · Waiting for a virtual screen"),
            ),
            Some(TrayStatus::Status(Status::NoScreen(why))) => {
                (DOT_FAILED, format!("{transport} · Not streaming: {why}"))
            }
            Some(TrayStatus::Status(Status::DeviceAsleep)) => {
                (DOT_WAIT, format!("{transport} · Device locked"))
            }
            Some(TrayStatus::Status(Status::AppClosed)) => (
                DOT_WAIT,
                format!("{transport} · OpenDisplay is closed on it"),
            ),
            Some(TrayStatus::Error(e)) => (DOT_FAILED, format!("{transport} · Failed: {e}")),
            // Chosen, and not reachable the way the Connection choice allows.
            None => (DOT_WAIT, format!("{transport} · Waiting")),
            _ => waiting(),
        };
        (dot, caption, "Disconnect")
    }

    fn footer(&self) -> (COLORREF, String) {
        let any = (0..self.rows.len()).any(|i| self.connected(i));
        match self.streaming() {
            0 if !any && !self.rows.is_empty() => (DOT_IDLE, "Idle".to_string()),
            0 => (DOT_WAIT, self.status_text().0),
            1 => (DOT_ON, "1 device connected".to_string()),
            n => (DOT_ON, format!("{n} devices connected")),
        }
    }

    /// Place and label the buttons for the current rows, size the window
    /// to them and repaint it.
    pub(crate) fn update_window(&mut self) {
        self.refresh_driver();
        let w = self.window;
        if w.hwnd.is_invalid() {
            return;
        }
        let s = |v: i32| self.scaled(v);
        let place = |c: HWND, x: i32, y: i32, cx: i32, cy: i32| unsafe {
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(c, None, s(x), s(y), s(cx), s(cy), flags);
        };
        let show = |c: HWND, on: bool| unsafe {
            let _ = ShowWindow(c, if on { SW_SHOWNA } else { SW_HIDE });
        };
        let right = WIN_W - PAD;
        for (i, &button) in w.row_buttons.iter().enumerate() {
            if i < self.shown_rows() {
                let t = wide(self.row_view(i).2);
                unsafe {
                    let _ = SetWindowTextW(button, PCWSTR(t.as_ptr()));
                }
                let y = ROWS_TOP + i as i32 * ROW_H + 10;
                place(button, right - BUTTON_W, y, BUTTON_W, 28);
                place(
                    w.size_buttons[i],
                    right - BUTTON_W - 8 - SIZE_W,
                    y,
                    SIZE_W,
                    28,
                );
            }
            show(button, i < self.shown_rows());
            show(
                w.size_buttons[i],
                i < self.shown_rows() && self.size_of(i).is_some(),
            );
            if i < self.shown_rows() {
                let x = right - BUTTON_W - 8 - SIZE_W - 8 - SUN_W;
                let y = ROWS_TOP + i as i32 * ROW_H + 10;
                place(w.sun_buttons[i], x, y, SUN_W, 28);
            }
            show(
                w.sun_buttons[i],
                i < self.shown_rows() && self.brightness_of(i).is_some(),
            );
        }
        let any = (0..self.rows.len()).any(|i| self.connected(i));
        place(w.disconnect_all, right - 116, 24, 116, 28);
        show(w.disconnect_all, any);

        let notes = self.notes();
        let top = ROWS_TOP + self.shown_rows().max(1) as i32 * ROW_H;
        place(w.install_driver, right - 110, top + 3, 110, 28);
        show(w.install_driver, notes.driver);
        let screen_y = top + (notes.driver as i32 + notes.usb as i32) * NOTE_H;
        let size_y = screen_y + notes.screen as i32 * NOTE_H;
        place(w.add_screen, right - 110, screen_y + 3, 110, 28);
        show(w.add_screen, notes.screen && !self.screens_full);
        place(w.add_size, right - 110, size_y + 3, 110, 28);
        show(w.add_size, notes.size);

        let top = self.body_top();
        place(w.extend, right - 176, top + 11, 88, 28);
        place(w.mirror, right - 88, top + 11, 88, 28);
        place(w.arrange, right - 150, top + 49, 150, 28);
        place(w.logs, right - 64 - 8 - 64, top + BODY_H + 9, 64, 26);
        place(w.quit, right - 64, top + BODY_H + 9, 64, 26);
        let mirror = self.settings.display == DisplayMode::Mirror;
        unsafe {
            let _ =
                windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(w.extend, driver::EXTEND);
            SendMessageW(w.extend, BM_SETCHECK, Some(WPARAM(!mirror as usize)), None);
            SendMessageW(w.mirror, BM_SETCHECK, Some(WPARAM(mirror as usize)), None);
            let mut r = RECT {
                left: 0,
                top: 0,
                right: s(WIN_W),
                bottom: s(top + BODY_H + FOOTER_H),
            };
            let _ = AdjustWindowRectExForDpi(&mut r, STYLE, false, EX_STYLE, self.dpi);
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            // No copied bits: growing upwards would otherwise blit the old
            // client area (the Mode buttons' old place) over moved buttons.
            let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS;
            // It sits above the taskbar: grow and shrink upwards.
            let mut now = RECT::default();
            if GetWindowRect(w.hwnd, &mut now).is_ok()
                && now.bottom - now.top != height
                && IsWindowVisible(w.hwnd).as_bool()
            {
                let _ = SetWindowPos(
                    w.hwnd,
                    None,
                    now.left,
                    now.bottom - height,
                    width,
                    height,
                    flags,
                );
            } else {
                let _ = SetWindowPos(w.hwnd, None, 0, 0, width, height, SWP_NOMOVE | flags);
            }
            let _ = RedrawWindow(Some(w.hwnd), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
        }
    }

    /// Fonts and the header icon for `dpi`, then lay the window out.
    pub(crate) fn layout(&mut self, dpi: u32) {
        let w = self.window;
        if w.hwnd.is_invalid() {
            return;
        }
        self.dpi = dpi;
        unsafe {
            let mut ncm = NONCLIENTMETRICSW {
                cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
                ..Default::default()
            };
            let got = SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS.0,
                ncm.cbSize,
                Some(&mut ncm as *mut _ as _),
                0,
                dpi,
            );
            if got.is_ok() {
                let base = ncm.lfMessageFont;
                let mut title = base;
                title.lfHeight = base.lfHeight * 3 / 2;
                title.lfWeight = 700;
                let mut small = base;
                small.lfHeight = base.lfHeight * 9 / 10;
                let fonts = [
                    (&mut self.font, base),
                    (&mut self.font_title, title),
                    (&mut self.font_small, small),
                ];
                for (slot, lf) in fonts {
                    let font = CreateFontIndirectW(&lf);
                    if !font.is_invalid() {
                        if !slot.is_invalid() {
                            let _ = DeleteObject((*slot).into());
                        }
                        *slot = font;
                    }
                }
            }
            let buttons = [
                w.disconnect_all,
                w.add_screen,
                w.add_size,
                w.install_driver,
                w.extend,
                w.mirror,
                w.arrange,
                w.logs,
                w.quit,
            ];
            let rows = w.row_buttons.iter().chain(w.size_buttons.iter());
            let rows = rows.chain(w.sun_buttons.iter());
            for c in buttons.iter().chain(rows) {
                let font = Some(WPARAM(self.font.0 as usize));
                SendMessageW(*c, WM_SETFONT, font, Some(LPARAM(1)));
            }
            let size = self.scaled(44);
            let id = resource(1);
            if let Ok(icon) = LoadImageW(
                Some(self.hinst),
                id,
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            ) {
                if !self.icon_large.is_invalid() {
                    let _ = DestroyIcon(self.icon_large);
                }
                self.icon_large = HICON(icon.0);
            }
        }
        follow_system_theme(&w);
        // The sun on the brightness buttons, at this scaling: dark on a
        // light window (7), white on a dark one (8).
        unsafe {
            let side = self.scaled(16);
            let which = resource(if IS_DARK.load(Ordering::Relaxed) {
                8
            } else {
                7
            });
            if let Ok(sun) = LoadImageW(
                Some(self.hinst),
                which,
                IMAGE_ICON,
                side,
                side,
                LR_DEFAULTCOLOR,
            ) {
                for b in w.sun_buttons {
                    let image = Some(LPARAM(sun.0 as isize));
                    SendMessageW(b, BM_SETIMAGE, Some(WPARAM(IMAGE_ICON.0 as usize)), image);
                }
                if !self.icon_sun.is_invalid() {
                    let _ = DestroyIcon(self.icon_sun);
                }
                self.icon_sun = HICON(sun.0);
            }
        }
        self.update_window();
    }

    /// Draw everything that is not a button.
    fn paint(&self, hdc: HDC) {
        let s = |v: i32| self.scaled(v);
        // (left, top, right, bottom)
        let text = |font: HFONT, color: COLORREF, t: &str, at: (i32, i32, i32, i32), wrap: bool| unsafe {
            let mut t: Vec<u16> = t.encode_utf16().collect();
            let mut rect = RECT {
                left: s(at.0),
                top: s(at.1),
                right: s(at.2),
                bottom: s(at.3),
            };
            SelectObject(hdc, font.into());
            SetTextColor(hdc, color);
            let format = if wrap {
                DT_WORDBREAK
            } else {
                DT_SINGLELINE | DT_END_ELLIPSIS
            };
            DrawTextW(hdc, &mut t, &mut rect, format | DT_NOPREFIX);
        };
        let line = |y: i32, from: i32| unsafe {
            let brush = CreateSolidBrush(theme().divider);
            let rect = RECT {
                left: s(from),
                top: s(y),
                right: s(WIN_W),
                bottom: s(y) + 1,
            };
            FillRect(hdc, &rect, brush);
            let _ = DeleteObject(brush.into());
        };
        let dot = |color: COLORREF, x: i32, y: i32| unsafe {
            let brush = CreateSolidBrush(color);
            let old_brush = SelectObject(hdc, brush.into());
            let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
            let _ = Ellipse(hdc, s(x), s(y), s(x + 10) + 1, s(y + 10) + 1);
            SelectObject(hdc, old_pen);
            SelectObject(hdc, old_brush);
            let _ = DeleteObject(brush.into());
        };
        let right = WIN_W - PAD;
        unsafe {
            SetBkMode(hdc, TRANSPARENT);
            let _ = DrawIconEx(
                hdc,
                s(PAD),
                s(16),
                self.icon_large,
                s(44),
                s(44),
                0,
                None,
                DI_NORMAL,
            );
        }
        // Header.
        text(
            self.font_title,
            theme().text,
            "OpenDisplay",
            (72, 15, right - 124, 43),
            false,
        );
        let about = "Your devices as extra displays";
        text(
            self.font_small,
            theme().secondary,
            about,
            (72, 44, right - 124, 62),
            false,
        );
        line(HEADER_H, 0);

        // Devices.
        text(
            self.font,
            theme().secondary,
            "Devices",
            (PAD, HEADER_H + 11, 200, HEADER_H + 31),
            false,
        );
        let text_right = right - BUTTON_W - 8 - SIZE_W - 8 - SUN_W - 10;
        for i in 0..self.shown_rows() {
            let y = ROWS_TOP + i as i32 * ROW_H;
            let (color, caption, _) = self.row_view(i);
            dot(color, PAD + 2, y + 9);
            text(
                self.font,
                theme().text,
                &self.rows[i].name,
                (38, y + 3, text_right, y + 24),
                false,
            );
            text(
                self.font_small,
                theme().secondary,
                &caption,
                (38, y + 25, text_right, y + 44),
                false,
            );
            if i + 1 < self.shown_rows() {
                line(y + ROW_H - 1, 38);
            }
        }
        if self.rows.is_empty() {
            let hint = "No devices found. Plug one in via USB, or open the OpenDisplay app on a \
                        device on this Wi-Fi network.";
            text(
                self.font_small,
                theme().secondary,
                hint,
                (PAD, ROWS_TOP + 6, right, ROWS_TOP + ROW_H),
                true,
            );
        }
        let notes = self.notes();
        let mut y = ROWS_TOP + self.shown_rows().max(1) as i32 * ROW_H;
        if notes.driver {
            let note = "Extend needs the virtual display driver.";
            text(
                self.font_small,
                theme().secondary,
                note,
                (PAD, y + 9, right - 120, y + NOTE_H),
                false,
            );
            y += NOTE_H;
        }
        if notes.usb {
            let note =
                "USB to an iPhone or iPad needs the Apple Devices app from the Microsoft Store.";
            text(
                self.font_small,
                theme().secondary,
                note,
                (PAD, y + 9, right, y + NOTE_H),
                false,
            );
            y += NOTE_H;
        }
        if notes.screen {
            let (note, end) = if self.screens_full {
                let note = format!(
                    "Each device needs a virtual screen; all {} are in use.",
                    driver::MAX_SCREENS
                );
                (note, right)
            } else {
                let note = "Each device needs a virtual screen of its own.".to_string();
                (note, right - 120)
            };
            text(
                self.font_small,
                theme().secondary,
                &note,
                (PAD, y + 9, end, y + NOTE_H),
                false,
            );
            y += NOTE_H;
        }
        if notes.size {
            let note = self.size_note();
            text(
                self.font_small,
                theme().secondary,
                &note,
                (PAD, y + 9, right - 120, y + NOTE_H),
                false,
            );
        }

        // Mode, display layout.
        let top = self.body_top();
        line(top, 0);
        text(
            self.font,
            theme().text,
            "Mode",
            (PAD, top + 15, 200, top + 37),
            false,
        );
        text(
            self.font,
            theme().text,
            "Display layout",
            (PAD, top + 53, 200, top + 75),
            false,
        );
        line(top + BODY_H, 0);

        // Footer.
        let (color, status) = self.footer();
        dot(color, PAD + 2, top + BODY_H + 17);
        let end = right - 64 - 8 - 64 - 10;
        text(
            self.font,
            theme().text,
            &status,
            (38, top + BODY_H + 12, end, top + BODY_H + 34),
            false,
        );
    }
}

/// Which notes the window shows under the rows.
struct Notes {
    /// Extend waits for the driver.
    driver: bool,
    /// USB to iPhones and iPads needs Apple's app.
    usb: bool,
    /// A device waits for a virtual screen of its own.
    screen: bool,
    /// The driver lacks a size a screen needs.
    size: bool,
}

impl Notes {
    fn count(&self) -> i32 {
        self.driver as i32 + self.usb as i32 + self.screen as i32 + self.size as i32
    }
}

/// The brush of the window's background in the current theme. Made once
/// for each theme and kept for the life of the app.
fn background() -> HBRUSH {
    static BRUSHES: [std::sync::atomic::AtomicIsize; 2] = [
        std::sync::atomic::AtomicIsize::new(0),
        std::sync::atomic::AtomicIsize::new(0),
    ];
    let dark = IS_DARK.load(Ordering::Relaxed);
    let slot = &BRUSHES[dark as usize];
    let mut brush = slot.load(Ordering::Relaxed);
    if brush == 0 {
        brush = unsafe { CreateSolidBrush(theme().background) }.0 as isize;
        slot.store(brush, Ordering::Relaxed);
    }
    HBRUSH(brush as _)
}

/// Follow Windows' light or dark mode: the title bar, the buttons and the
/// slider take it from Windows, everything painted here from `theme`.
/// True if the mode changed.
fn follow_system_theme(w: &Window) -> bool {
    let dark = dark_apps();
    let changed = IS_DARK.swap(dark, Ordering::Relaxed) != dark;
    let name = if dark {
        w!("DarkMode_Explorer")
    } else {
        w!("Explorer")
    };
    unsafe {
        // DWMWA_USE_IMMERSIVE_DARK_MODE: a dark title bar. Windows 10
        // before 20H1 does not know it and keeps its light one.
        let on = windows::core::BOOL::from(dark);
        for top in [w.hwnd, w.slider] {
            let _ = DwmSetWindowAttribute(
                top,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &on as *const _ as _,
                size_of::<windows::core::BOOL>() as u32,
            );
        }
        let buttons = [
            w.disconnect_all,
            w.add_screen,
            w.add_size,
            w.install_driver,
            w.extend,
            w.mirror,
            w.arrange,
            w.logs,
            w.quit,
            w.track,
        ];
        let rows = w
            .row_buttons
            .iter()
            .chain(&w.size_buttons)
            .chain(&w.sun_buttons);
        for c in buttons.iter().chain(rows) {
            let _ = SetWindowTheme(*c, name, PCWSTR::null());
        }
        if changed {
            for top in [w.hwnd, w.slider] {
                let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME;
                let _ = RedrawWindow(Some(top), None, None, flags);
            }
        }
    }
    changed
}

/// Create the (hidden) window with its buttons.
pub(crate) fn create(hinst: HINSTANCE) -> Window {
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: CLASS,
            hIcon: LoadIconW(Some(hinst), resource(1)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            // Painted whole in `paint`, in the theme's colour.
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            EX_STYLE,
            CLASS,
            w!("OpenDisplay"),
            STYLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            480,
            400,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            tracing::warn!("could not create the window");
            return Window::default();
        };
        let button = |text: PCWSTR, style: u32, id: usize| {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("BUTTON"),
                text,
                WINDOW_STYLE(WS_CHILD.0 | WS_TABSTOP.0 | style),
                0,
                0,
                0,
                0,
                Some(hwnd),
                Some(HMENU(id as _)),
                Some(hinst),
                None,
            )
            .unwrap_or_default()
        };
        let (slider, track) = create_slider(hinst, hwnd);
        let visible = WS_VISIBLE.0;
        // A segmented control: two push-like radio buttons.
        let segment = visible | (BS_AUTORADIOBUTTON | BS_PUSHLIKE) as u32;
        let mut row_buttons = [HWND::default(); MAX_ROWS];
        let mut size_buttons = [HWND::default(); MAX_ROWS];
        let mut sun_buttons = [HWND::default(); MAX_ROWS];
        for i in 0..MAX_ROWS {
            // A sun, as on the Mac app's button for it (`layout` sets it).
            sun_buttons[i] = button(w!("Brightness"), BS_ICON as u32, IDC_SUN + i);
            size_buttons[i] = button(w!("Size"), 0, IDC_SIZE + i);
            row_buttons[i] = button(w!("Connect"), 0, IDC_ROW + i);
        }
        Window {
            hwnd,
            disconnect_all: button(w!("Disconnect All"), 0, IDC_DISCONNECT_ALL),
            row_buttons,
            size_buttons,
            sun_buttons,
            slider,
            track,
            add_screen: button(w!("Add Screen..."), 0, IDC_ADD_SCREEN),
            add_size: button(w!("Add Size..."), 0, IDC_ADD_SIZE),
            install_driver: button(w!("Install Driver..."), 0, IDC_INSTALL_DRIVER),
            extend: button(w!("Extend"), segment | WS_GROUP.0, IDC_EXTEND),
            mirror: button(w!("Mirror"), segment, IDC_MIRROR),
            arrange: button(w!("Arrange Displays..."), visible | WS_GROUP.0, IDC_ARRANGE),
            logs: button(w!("Logs"), visible, IDC_LOGS),
            quit: button(w!("Quit"), visible, IDC_QUIT),
        }
    }
}

/// Put the window where Windows puts its own flyouts (the calendar, quick
/// settings): in the bottom right corner of the screen with the
/// notification area, above the taskbar. Not above the icon itself: in the
/// overflow that would be over the middle of the taskbar's flyout.
fn place_near_tray(window: HWND) {
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(window, &mut rect).is_err() {
            return;
        }
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let icon = icon_anchor(HWND(HWND_TRAY.load(Ordering::Relaxed) as _));
        let monitor = MonitorFromPoint(icon.unwrap_or_default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        // The work area leaves the taskbar out, wherever it is docked.
        let work = info.rcWork;
        let margin = 12 * GetDpiForWindow(window) as i32 / 96;
        let x = (work.right - w - margin).max(work.left);
        let y = (work.bottom - h - margin).max(work.top);
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(window, None, x, y, 0, 0, flags);
    }
}

/// Show the window (or bring it to the front).
pub(crate) fn open() {
    let Some(window) = with_ui(|ui| {
        ui.update_window();
        ui.window
    }) else {
        return;
    };
    if window.hwnd.is_invalid() {
        return;
    }
    unsafe {
        if !IsWindowVisible(window.hwnd).as_bool() {
            place_near_tray(window.hwnd);
        }
        // Shows, or restores a minimised window.
        let _ = ShowWindow(window.hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(window.hwnd);
    }
}

fn hide(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Paint into a memory bitmap first, so updates do not flicker.
fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let mem = CreateCompatibleDC(Some(hdc));
        let bitmap = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
        let old = SelectObject(mem, bitmap.into());
        FillRect(mem, &rc, background());
        with_ui(|ui| ui.paint(mem));
        let _ = BitBlt(hdc, 0, 0, rc.right, rc.bottom, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(mem);
        let _ = EndPaint(hwnd, &ps);
    }
}

/// The Size button of row `i`: the Mac app's display sizes for that
/// device, each with the desktop it gives.
fn choose_size(window: HWND, i: usize) {
    let Some(Some((default, sizing, button))) = with_ui(|ui| {
        ui.size_of(i)
            .map(|(d, s)| (d, s, ui.window.size_buttons[i]))
    }) else {
        return;
    };
    let looks = |size| size::looks_like(&size::output(&default, Sizing { size, ..sizing }));
    let choice = unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        for (n, &size) in DisplaySize::ALL.iter().enumerate() {
            // As macOS labels its display sizes; the tab puts it in a
            // second column.
            let (w, h) = looks(size);
            let same = size != DisplaySize::Default && looks(DisplaySize::Default) == (w, h);
            let note = if same { " (same as Default)" } else { "" };
            let t = wide(&format!("{}\tLooks like {w} × {h}{note}", size.title()));
            let checked = if size == sizing.size {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            let _ = AppendMenuW(menu, MF_STRING | checked, 1 + n, PCWSTR(t.as_ptr()));
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(button, &mut r);
        let _ = SetForegroundWindow(window);
        // Modal: pumps messages, so no UI borrow may be held here.
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY;
        let cmd = TrackPopupMenu(menu, flags, r.left, r.bottom, Some(0), window, None);
        let _ = DestroyMenu(menu);
        cmd.0 as usize
    };
    if let Some(&size) = choice.checked_sub(1).and_then(|n| DisplaySize::ALL.get(n)) {
        with_ui(|ui| ui.set_size(i, size));
    }
}

/// The brightness slider: a small window of its own under the sun button,
/// like the Mac app's, that goes when the user clicks elsewhere.
fn create_slider(hinst: HINSTANCE, owner: HWND) -> (HWND, HWND) {
    unsafe {
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        });
        let wc = WNDCLASSW {
            lpfnWndProc: Some(slider_wndproc),
            hInstance: hinst,
            lpszClassName: SLIDER_CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(slider) = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            SLIDER_CLASS,
            w!("Brightness"),
            WS_POPUP | WS_BORDER,
            0,
            0,
            SLIDER_W,
            SLIDER_H,
            Some(owner),
            None,
            Some(hinst),
            None,
        ) else {
            return Default::default();
        };
        let style = WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | TBS_HORZ | TBS_NOTICKS;
        let track = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("msctls_trackbar32"),
            w!("Brightness"),
            WINDOW_STYLE(style),
            0,
            0,
            SLIDER_W,
            SLIDER_H,
            Some(slider),
            None,
            Some(hinst),
            None,
        )
        .unwrap_or_default();
        // 0 to 100: (min, max) in the two halves of the parameter.
        SendMessageW(
            track,
            TBM_SETRANGE,
            Some(WPARAM(1)),
            Some(LPARAM(100 << 16)),
        );
        SendMessageW(track, TBM_SETPAGESIZE, None, Some(LPARAM(10)));
        // No dotted focus frame around the slider: UIS_SET, UISF_HIDEFOCUS.
        SendMessageW(track, WM_UPDATEUISTATE, Some(WPARAM(1 | (1 << 16))), None);
        (slider, track)
    }
}

fn set_track(track: HWND, level: f64) {
    let pos = (level * 100.0).round() as isize;
    unsafe {
        SendMessageW(track, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(pos)));
    }
}

/// The sun button of row `i`: show the slider under it, at the device's
/// level.
fn open_slider(i: usize) {
    let Some(Some((level, w, dpi))) = with_ui(|ui| {
        let level = ui.open_brightness(i)?;
        Some((level, ui.window, ui.dpi))
    }) else {
        return;
    };
    if w.slider.is_invalid() {
        return;
    }
    let s = |v: i32| v * dpi as i32 / 96;
    set_track(w.track, level);
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(w.sun_buttons[i], &mut r);
        let (cx, cy) = (s(SLIDER_W), s(SLIDER_H));
        let _ = SetWindowPos(
            w.track,
            None,
            s(6),
            s(6),
            cx - s(12),
            cy - s(12),
            SWP_NOZORDER,
        );
        let x = (r.left + r.right) / 2 - cx / 2;
        let _ = SetWindowPos(w.slider, None, x, r.bottom + s(4), cx, cy, SWP_NOZORDER);
        let _ = ShowWindow(w.slider, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(w.slider);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(w.track));
    }
}

/// The level the device has changed, or it left: move the slider with it,
/// unless the user is holding it.
pub(crate) fn sync_slider() {
    let Some((level, w)) = with_ui(|ui| {
        ui.update_window();
        (ui.open_level(), ui.window)
    }) else {
        return;
    };
    unsafe {
        if w.slider.is_invalid() || !IsWindowVisible(w.slider).as_bool() {
            return;
        }
        let held = windows::Win32::UI::Input::KeyboardAndMouse::GetCapture() == w.track;
        match level {
            Some(level) if !held => set_track(w.track, level),
            Some(_) => {}
            None => hide(w.slider),
        }
    }
}

fn slider_handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        // Every step of a drag, a click on the track, the arrow keys.
        WM_HSCROLL => {
            let track = HWND(lparam.0 as _);
            let pos = unsafe { SendMessageW(track, TBM_GETPOS, None, None) }.0;
            with_ui(|ui| ui.pick_brightness(pos as f64 / 100.0));
            Some(LRESULT(0))
        }
        // A click elsewhere: the slider goes, and the level is kept for
        // the next time this device connects.
        WM_ACTIVATE if (wparam.0 & 0xffff) == WA_INACTIVE as usize => {
            hide(hwnd);
            with_ui(|ui| ui.close_brightness());
            Some(LRESULT(0))
        }
        // The slider's window is its background and nothing else.
        WM_ERASEBKGND => {
            let mut rc = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rc);
                FillRect(HDC(wparam.0 as _), &rc, background());
            }
            Some(LRESULT(1))
        }
        WM_CTLCOLORSTATIC => Some(LRESULT(background().0 as isize)),
        _ => None,
    }
}

unsafe extern "system" fn slider_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match std::panic::catch_unwind(|| slider_handle(hwnd, msg, wparam, lparam)) {
        Ok(Some(r)) => r,
        Ok(None) => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        Err(_) => LRESULT(0),
    }
}

fn handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_COMMAND => {
            let id = wparam.0 & 0xffff;
            let code = ((wparam.0 >> 16) & 0xffff) as u32;
            if code != BN_CLICKED {
                return Some(LRESULT(0));
            }
            match id {
                IDC_DISCONNECT_ALL => {
                    with_ui(|ui| ui.disconnect_all());
                }
                IDC_EXTEND => {
                    with_ui(|ui| ui.set_mode(DisplayMode::Extend));
                }
                IDC_MIRROR => {
                    with_ui(|ui| ui.set_mode(DisplayMode::Mirror));
                }
                IDC_ARRANGE => unsafe {
                    ShellExecuteW(
                        None,
                        w!("open"),
                        w!("ms-settings:display"),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOWNORMAL,
                    );
                },
                // As the tray menu's item: x64 only (no Extend on Arm).
                IDC_INSTALL_DRIVER if driver::EXTEND => install_driver(None),
                IDC_ADD_SIZE => {
                    with_ui(|ui| ui.add_sizes());
                }
                IDC_ADD_SCREEN => {
                    if with_ui(|ui| !ui.screens_full).unwrap_or(false) {
                        install_driver(Some(driver::screens() + 1));
                    }
                }
                // The log file is off by default: turn it on, and show
                // where it goes.
                IDC_LOGS => {
                    with_ui(|ui| {
                        if !ui.settings.log_file {
                            ui.settings.log_file = true;
                            ui.settings.save();
                            LOG_ON.store(true, Ordering::Relaxed);
                            tracing::info!("log file turned on from the window");
                        }
                    });
                    if let Some(dir) = log_path().parent() {
                        let _ = std::fs::create_dir_all(dir);
                        open_path(dir);
                    }
                }
                IDC_QUIT => quit(),
                id if (IDC_SIZE..IDC_SIZE + MAX_ROWS).contains(&id) => {
                    choose_size(hwnd, id - IDC_SIZE)
                }
                id if (IDC_SUN..IDC_SUN + MAX_ROWS).contains(&id) => open_slider(id - IDC_SUN),
                id if (IDC_ROW..IDC_ROW + MAX_ROWS).contains(&id) => {
                    with_ui(|ui| ui.toggle_row(id - IDC_ROW));
                }
                _ => {}
            }
            Some(LRESULT(0))
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_PAINT => {
            paint(hwnd);
            Some(LRESULT(0))
        }
        // The corners around the themed buttons.
        WM_CTLCOLORBTN => Some(LRESULT(background().0 as isize)),
        // Light or dark mode was switched in Settings.
        WM_SETTINGCHANGE => {
            with_ui(|ui| {
                if follow_system_theme(&ui.window) {
                    ui.layout(ui.dpi);
                }
            });
            None
        }
        // The close button (and Alt+F4) leave the app running in the
        // notification area.
        WM_SYSCOMMAND if (wparam.0 & 0xfff0) == SC_CLOSE as usize => {
            hide(hwnd);
            Some(LRESULT(0))
        }
        // `taskkill` without /F, uninstallers: quit cleanly like the menu item.
        WM_CLOSE => {
            quit();
            Some(LRESULT(0))
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xffff) as u32;
            let suggested = lparam.0 as *const RECT;
            if !suggested.is_null() {
                let r = unsafe { *suggested };
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        flags,
                    );
                }
            }
            with_ui(|ui| ui.layout(dpi));
            Some(LRESULT(0))
        }
        _ => None,
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // A panic must not unwind into Windows (that aborts the process).
    match std::panic::catch_unwind(|| handle(hwnd, msg, wparam, lparam)) {
        Ok(Some(r)) => r,
        Ok(None) => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        Err(_) => {
            tracing::error!("internal error handling window message {msg:#x}");
            LRESULT(0)
        }
    }
}

/// A resource of this executable by its number (MAKEINTRESOURCE); 1 is the
/// app icon (assets/opendisplay.rc).
fn resource(id: u16) -> PCWSTR {
    PCWSTR(id as usize as *const u16)
}
