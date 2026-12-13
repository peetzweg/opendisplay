//! The main window, laid out after the Mac app's: its buttons, painting and messages.

use super::*;

impl Ui {
    pub(crate) fn scaled(&self, v: i32) -> i32 {
        v * self.dpi as i32 / 96
    }

    /// Rows shown (the window has room for `MAX_ROWS`).
    pub(crate) fn shown_rows(&self) -> usize {
        self.rows.len().min(MAX_ROWS)
    }

    /// Where the part below the device rows starts, in 96-dpi units.
    pub(crate) fn body_top(&self) -> i32 {
        let note = if self.scan.usb_error.is_some() { USB_NOTE_H } else { 0 };
        ROWS_TOP + self.shown_rows().max(1) as i32 * ROW_H + note + 6
    }

    /// Status dot colour, caption and button text of row `i`.
    pub(crate) fn row_view(&self, i: usize) -> (COLORREF, String, &'static str) {
        let row = &self.rows[i];
        let transport = match (row.usb.is_some(), row.wifi.is_some()) {
            (true, true) => "USB · Wi-Fi",
            (true, false) => "USB",
            (false, true) => "Wi-Fi",
            (false, false) => "Not found",
        };
        let Some(saved) = self.picked(i).filter(|_| !self.paused) else {
            return (DOT_IDLE, transport.to_string(), "Connect");
        };
        let (dot, caption) = match self.session(&saved.to) {
            Some(TrayStatus::Status(Status::Streaming { usb, extended, width, height, .. })) => {
                let link = if *usb { "USB" } else { "Wi-Fi" };
                if *extended {
                    (DOT_ON, format!("{link} · Extending, {width}x{height}"))
                } else if self.settings.display == DisplayMode::Mirror {
                    (DOT_ON, format!("{link} · Mirroring"))
                } else {
                    (DOT_WAIT, format!("{link} · Mirroring: no free virtual screen"))
                }
            }
            Some(TrayStatus::Status(Status::DeviceAsleep)) => (DOT_WAIT, format!("{transport} · Device locked")),
            Some(TrayStatus::Status(Status::AppClosed)) => (DOT_WAIT, format!("{transport} · OpenDisplay is closed on it")),
            Some(TrayStatus::Error(e)) => (DOT_FAILED, format!("{transport} · Failed: {e}")),
            _ => (DOT_WAIT, format!("{transport} · Waiting: open OpenDisplay on it")),
        };
        (dot, caption, "Disconnect")
    }

    /// The footer: (dot colour, text).
    pub(crate) fn footer(&self) -> (COLORREF, String) {
        match self.streaming() {
            0 if self.paused => (DOT_IDLE, "Idle".to_string()),
            0 => (DOT_WAIT, self.status_text().0),
            1 => (DOT_ON, "1 device connected".to_string()),
            n => (DOT_ON, format!("{n} devices connected")),
        }
    }

    /// Place and label the buttons for the current rows, size the window to
    /// them and repaint it.
    pub(crate) fn update_window(&mut self) {
        let w = self.window;
        if w.hwnd.is_invalid() {
            return;
        }
        let s = |v: i32| self.scaled(v);
        let place = |c: HWND, x: i32, y: i32, cx: i32, cy: i32| unsafe {
            let _ = SetWindowPos(c, None, s(x), s(y), s(cx), s(cy), SWP_NOZORDER | SWP_NOACTIVATE);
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
                place(button, right - BUTTON_W, ROWS_TOP + i as i32 * ROW_H + 10, BUTTON_W, 28);
                place(w.size_buttons[i], right - BUTTON_W - 8 - SIZE_W, ROWS_TOP + i as i32 * ROW_H + 10, SIZE_W, 28);
            }
            show(button, i < self.shown_rows());
            // The size is a connected device's.
            show(w.size_buttons[i], i < self.shown_rows() && !self.paused && self.picked(i).is_some());
        }
        let running = !self.paused && (!self.settings.devices.is_empty() || !self.sessions.is_empty());
        let unconnected = (0..self.rows.len()).any(|i| {
            let r = &self.rows[i];
            (r.usb.is_some() || r.wifi.is_some()) && (self.paused || self.picked(i).is_none())
        });
        place(w.disconnect_all, right - 116, 24, 116, 28);
        show(w.disconnect_all, running);
        place(w.connect_all, right - BUTTON_W, HEADER_H + 8, BUTTON_W, 24);
        show(w.connect_all, unconnected);

        let top = self.body_top();
        place(w.extend, right - 176, top + 11, 88, 28);
        place(w.mirror, right - 88, top + 11, 88, 28);
        place(w.arrange, right - 150, top + 49, 150, 28);
        place(w.logs, right - 64 - 8 - 64, top + BODY_H + 9, 64, 26);
        place(w.quit, right - 64, top + BODY_H + 9, 64, 26);
        let mirror = self.settings.display == DisplayMode::Mirror;
        unsafe {
            SendMessageW(w.extend, BM_SETCHECK, Some(WPARAM(!mirror as usize)), None);
            SendMessageW(w.mirror, BM_SETCHECK, Some(WPARAM(mirror as usize)), None);
            let mut r = RECT { left: 0, top: 0, right: s(WIN_W), bottom: s(top + BODY_H + FOOTER_H) };
            let _ = AdjustWindowRectExForDpi(&mut r, WINDOW_STYLE_MAIN, false, WINDOW_EX_STYLE_MAIN, self.dpi);
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            // It sits above the taskbar: grow and shrink upwards.
            let mut now = RECT::default();
            if GetWindowRect(w.hwnd, &mut now).is_ok() && now.bottom - now.top != height && IsWindowVisible(w.hwnd).as_bool() {
                let _ = SetWindowPos(w.hwnd, None, now.left, now.bottom - height, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
            } else {
                let _ = SetWindowPos(w.hwnd, None, 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let _ = InvalidateRect(Some(w.hwnd), None, false);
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
            let mut ncm = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
            if SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, ncm.cbSize, Some(&mut ncm as *mut _ as _), 0, dpi).is_ok() {
                let base = ncm.lfMessageFont;
                let mut title = base;
                title.lfHeight = base.lfHeight * 3 / 2;
                title.lfWeight = 700;
                let mut small = base;
                small.lfHeight = base.lfHeight * 9 / 10;
                for (slot, lf) in [(&mut self.font, base), (&mut self.font_title, title), (&mut self.font_small, small)] {
                    let font = CreateFontIndirectW(&lf);
                    if !font.is_invalid() {
                        if !slot.is_invalid() {
                            let _ = DeleteObject((*slot).into());
                        }
                        *slot = font;
                    }
                }
            }
            let buttons = [w.disconnect_all, w.connect_all, w.extend, w.mirror, w.arrange, w.logs, w.quit];
            for c in buttons.iter().chain(w.row_buttons.iter()).chain(w.size_buttons.iter()) {
                SendMessageW(*c, WM_SETFONT, Some(WPARAM(self.font.0 as usize)), Some(LPARAM(1)));
            }
            let size = self.scaled(44);
            if let Ok(icon) = LoadImageW(Some(self.hinst), PCWSTR(1 as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR) {
                if !self.icon_large.is_invalid() {
                    let _ = DestroyIcon(self.icon_large);
                }
                self.icon_large = HICON(icon.0);
            }
        }
        self.update_window();
    }

    /// Draw everything that is not a button.
    pub(crate) fn paint(&self, hdc: HDC) {
        let s = |v: i32| self.scaled(v);
        let text = |font: HFONT, color: COLORREF, t: &str, l: i32, top: i32, r: i32, b: i32, wrap: bool| unsafe {
            let mut t: Vec<u16> = t.encode_utf16().collect();
            let mut rect = RECT { left: s(l), top: s(top), right: s(r), bottom: s(b) };
            SelectObject(hdc, font.into());
            SetTextColor(hdc, color);
            let format = if wrap { DT_WORDBREAK } else { DT_SINGLELINE | DT_END_ELLIPSIS };
            DrawTextW(hdc, &mut t, &mut rect, format | DT_NOPREFIX);
        };
        let line = |y: i32, from: i32| unsafe {
            let brush = CreateSolidBrush(DIVIDER);
            FillRect(hdc, &RECT { left: s(from), top: s(y), right: s(WIN_W), bottom: s(y) + 1 }, brush);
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
            let _ = DrawIconEx(hdc, s(PAD), s(16), self.icon_large, s(44), s(44), 0, None, DI_NORMAL);
        }
        // Header.
        text(self.font_title, TEXT, "OpenDisplay", 72, 15, right - 124, 43, false);
        text(self.font_small, SECONDARY, "Your iPads and iPhones as extra displays", 72, 44, right - 124, 62, false);
        line(HEADER_H, 0);

        // Devices.
        text(self.font, SECONDARY, "Devices", PAD, HEADER_H + 11, 200, HEADER_H + 31, false);
        let text_right = right - BUTTON_W - 8 - SIZE_W - 10;
        for i in 0..self.shown_rows() {
            let y = ROWS_TOP + i as i32 * ROW_H;
            let (color, caption, _) = self.row_view(i);
            dot(color, PAD + 2, y + 9);
            text(self.font, TEXT, &self.rows[i].name, 38, y + 3, text_right, y + 24, false);
            text(self.font_small, SECONDARY, &caption, 38, y + 25, text_right, y + 44, false);
            if i + 1 < self.shown_rows() {
                line(y + ROW_H - 1, 38);
            }
        }
        if self.rows.is_empty() {
            let hint = "No devices found. Plug one in via USB, or open the OpenDisplay app on a device on this Wi-Fi network.";
            text(self.font_small, SECONDARY, hint, PAD, ROWS_TOP + 6, right, ROWS_TOP + ROW_H, true);
        }
        if self.scan.usb_error.is_some() {
            let y = ROWS_TOP + self.shown_rows().max(1) as i32 * ROW_H;
            let note = "USB needs the Apple Devices app from the Microsoft Store.";
            text(self.font_small, SECONDARY, note, PAD, y + 4, right, y + USB_NOTE_H, false);
        }

        // Mode, display layout.
        let top = self.body_top();
        line(top, 0);
        text(self.font, TEXT, "Mode", PAD, top + 15, 200, top + 37, false);
        text(self.font, TEXT, "Display layout", PAD, top + 53, 200, top + 75, false);
        line(top + BODY_H, 0);

        // Footer.
        let (color, status) = self.footer();
        dot(color, PAD + 2, top + BODY_H + 17);
        text(self.font, TEXT, &status, 38, top + BODY_H + 12, right - 64 - 8 - 64 - 10, top + BODY_H + 34, false);
    }

}

pub(crate) const WINDOW_STYLE_MAIN: WINDOW_STYLE =
    WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0);
pub(crate) const WINDOW_EX_STYLE_MAIN: WINDOW_EX_STYLE = WS_EX_CONTROLPARENT;

// The layout follows the Mac app's window: a header, one row per device,
// the mode and display layout, a status footer. In 96-dpi units.
pub(crate) const WIN_W: i32 = 460;
pub(crate) const PAD: i32 = 16;
pub(crate) const HEADER_H: i32 = 76;
pub(crate) const ROWS_TOP: i32 = HEADER_H + 38;
pub(crate) const ROW_H: i32 = 50;
pub(crate) const USB_NOTE_H: i32 = 24;
/// Mode and display layout.
pub(crate) const BODY_H: i32 = 90;
pub(crate) const FOOTER_H: i32 = 44;
pub(crate) const BUTTON_W: i32 = 96;
pub(crate) const SIZE_W: i32 = 52;

pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}
pub(crate) const TEXT: COLORREF = rgb(28, 28, 30);
pub(crate) const SECONDARY: COLORREF = rgb(110, 110, 115);
pub(crate) const DIVIDER: COLORREF = rgb(229, 229, 234);
pub(crate) const DOT_ON: COLORREF = rgb(52, 199, 89);
pub(crate) const DOT_WAIT: COLORREF = rgb(255, 159, 10);
pub(crate) const DOT_FAILED: COLORREF = rgb(255, 69, 58);
pub(crate) const DOT_IDLE: COLORREF = rgb(190, 190, 195);

pub(crate) fn white_brush() -> HBRUSH {
    HBRUSH(unsafe { GetStockObject(WHITE_BRUSH) }.0)
}

/// Create the (hidden) main window with its buttons.
pub(crate) fn create_window(hinst: HINSTANCE) -> Window {
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_wndproc),
            hInstance: hinst,
            lpszClassName: WINDOW_CLASS,
            hIcon: LoadIconW(Some(hinst), PCWSTR(1 as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: white_brush(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE_MAIN,
            WINDOW_CLASS,
            w!("OpenDisplay"),
            WINDOW_STYLE_MAIN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            480,
            400,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            tracing::warn!("could not create the main window");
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
        let visible = WS_VISIBLE.0;
        // A segmented control: two push-like radio buttons.
        let segment = visible | (BS_AUTORADIOBUTTON | BS_PUSHLIKE) as u32;
        let disconnect_all = button(w!("Disconnect All"), 0, IDC_DISCONNECT_ALL);
        let connect_all = button(w!("Connect All"), 0, IDC_CONNECT_ALL);
        let mut row_buttons = [HWND::default(); MAX_ROWS];
        let mut size_buttons = [HWND::default(); MAX_ROWS];
        for i in 0..MAX_ROWS {
            size_buttons[i] = button(w!("Size"), 0, IDC_SIZE + i);
            row_buttons[i] = button(w!("Connect"), 0, IDC_ROW + i);
        }
        Window {
            hwnd,
            disconnect_all,
            connect_all,
            row_buttons,
            size_buttons,
            extend: button(w!("Extend"), segment | WS_GROUP.0, IDC_EXTEND),
            mirror: button(w!("Mirror"), segment, IDC_MIRROR),
            arrange: button(w!("Arrange Displays..."), visible | WS_GROUP.0, IDC_ARRANGE),
            logs: button(w!("Logs"), visible, IDC_LOGS),
            quit: button(w!("Quit"), visible, IDC_QUIT),
        }
    }
}

/// Put the window next to the notification area, like a flyout: above the
/// tray icon when Windows tells where it is (not while it sits in the
/// overflow), else in the corner of the main screen next to the taskbar.
pub(crate) fn place_near_tray(window: HWND) {
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(window, &mut rect).is_err() {
            return;
        }
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let icon = icon_anchor(HWND(HWND_TRAY.load(Ordering::Relaxed) as _));
        let monitor = MonitorFromPoint(icon.unwrap_or_default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        // The work area leaves the taskbar out, wherever it is docked.
        let work = info.rcWork;
        let at = icon.unwrap_or(POINT { x: work.right, y: work.bottom });
        let margin = 12 * GetDpiForWindow(window) as i32 / 96;
        let x = (at.x - w / 2).min(work.right - w - margin).max(work.left + margin);
        let y = (at.y - h - margin).min(work.bottom - h - margin).max(work.top + margin);
        let _ = SetWindowPos(window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Show the main window and look for devices.
pub(crate) fn open_window() {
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
    start_scan(window.hwnd);
}

pub(crate) fn hide_window(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Paint into a memory bitmap first, so updates do not flicker.
pub(crate) fn paint_window(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let mem = CreateCompatibleDC(Some(hdc));
        let bitmap = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
        let old = SelectObject(mem, bitmap.into());
        FillRect(mem, &rc, white_brush());
        with_ui(|ui| ui.paint(mem));
        let _ = BitBlt(hdc, 0, 0, rc.right, rc.bottom, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(mem);
        let _ = EndPaint(hwnd, &ps);
    }
}

/// The "Size" button of row `i`: the Mac app's display size choices for
/// that device, each with the desktop it gives.
pub(crate) fn choose_size(window: HWND, i: usize) {
    let Some((current, button, outcomes)) = with_ui(|ui| {
        let outcomes: Vec<_> = DisplaySize::ALL.iter().map(|&s| ui.size_outcome(i, s)).collect();
        (ui.display_size(i), ui.window.size_buttons[i], outcomes)
    }) else {
        return;
    };
    let default = outcomes[DisplaySize::ALL.iter().position(|&s| s == DisplaySize::Default).unwrap_or(0)];
    let choice = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (n, (&size, outcome)) in DisplaySize::ALL.iter().zip(&outcomes).enumerate() {
            // As macOS labels its display sizes; the tab puts it in a second column.
            let caption = match outcome {
                Some((percent, (w, h))) => {
                    let same = size != DisplaySize::Default && default == Some((*percent, (*w, *h)));
                    format!("\tLooks like {w} × {h}{}", if same { " (same as Default)" } else { "" })
                }
                None => String::new(),
            };
            let t = wide(&format!("{}{caption}", size.title()));
            let checked = if size == current { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(menu, MF_STRING | checked, 1 + n, PCWSTR(t.as_ptr()));
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(button, &mut r);
        let _ = SetForegroundWindow(window);
        // Modal: pumps messages, so no UI borrow may be held here.
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, r.left, r.bottom, Some(0), window, None);
        let _ = DestroyMenu(menu);
        cmd.0 as usize
    };
    if let Some(&size) = choice.checked_sub(1).and_then(|n| DisplaySize::ALL.get(n)) {
        with_ui(|ui| ui.set_size(i, size));
    }
}

/// Scans since the app started (they are less frequent while the window is hidden).
pub(crate) static SCAN_TICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(crate) fn window_handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_COMMAND => {
            let id = wparam.0 & 0xffff;
            let code = ((wparam.0 >> 16) & 0xffff) as u32;
            if code != BN_CLICKED {
                return Some(LRESULT(0));
            }
            match id {
                IDC_CLOSE => hide_window(hwnd),
                IDC_CONNECT_ALL => {
                    with_ui(|ui| ui.connect_all());
                }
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
                    ShellExecuteW(None, w!("open"), w!("ms-settings:display"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                },
                // Logs are off by default: turn them on, and show where they go.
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
                id if (IDC_SIZE..IDC_SIZE + MAX_ROWS).contains(&id) => choose_size(hwnd, id - IDC_SIZE),
                id if (IDC_ROW..IDC_ROW + MAX_ROWS).contains(&id) => {
                    with_ui(|ui| ui.toggle_row(id - IDC_ROW));
                }
                _ => {}
            }
            Some(LRESULT(0))
        }
        WM_DEVICES => {
            with_ui(|ui| ui.on_devices());
            Some(LRESULT(0))
        }
        // Keep the device list current: a cable plugged in takes over from
        // Wi-Fi, and the other way round. Less often while the window is hidden.
        WM_TIMER => {
            let tick = SCAN_TICKS.fetch_add(1, Ordering::Relaxed);
            let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
            let paused = with_ui(|ui| ui.paused).unwrap_or(false);
            if visible || (!paused && tick.is_multiple_of(3)) {
                start_scan(hwnd);
            }
            Some(LRESULT(0))
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_PAINT => {
            paint_window(hwnd);
            Some(LRESULT(0))
        }
        // The corners around the themed buttons.
        WM_CTLCOLORBTN => Some(LRESULT(white_brush().0 as isize)),
        // The close button (and Alt+F4) keep the app running in the
        // notification area.
        WM_SYSCOMMAND if (wparam.0 & 0xfff0) == SC_CLOSE as usize => {
            hide_window(hwnd);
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
                unsafe {
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
            with_ui(|ui| ui.layout(dpi));
            Some(LRESULT(0))
        }
        _ => None,
    }
}

pub(crate) unsafe extern "system" fn window_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match std::panic::catch_unwind(|| window_handle(hwnd, msg, wparam, lparam)) {
        Ok(Some(r)) => r,
        Ok(None) => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        Err(_) => {
            tracing::error!("internal error handling window message {msg:#x}");
            LRESULT(0)
        }
    }
}

