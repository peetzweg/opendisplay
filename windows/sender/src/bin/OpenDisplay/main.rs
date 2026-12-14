//! OpenDisplay tray app: runs the sender in the background with an icon in
//! the notification area (status, options, quit) instead of a console window.

#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use opendisplay_win::app::{self, RunConfig, SingleInstance};
use opendisplay_win::desktop::{DisplaySize, ScalePolicy};
use opendisplay_win::session::Status;
use opendisplay_win::{discover, display, driver, usbmux};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontIndirectW, CreateSolidBrush, DT_END_ELLIPSIS,
    DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect, GetMonitorInfoW,
    GetStockObject, HBRUSH, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, NULL_PEN,
    PAINTSTRUCT, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT, WHITE_BRUSH,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const WM_TRAY: u32 = WM_APP + 1;
const WM_STATUS: u32 = WM_APP + 2;
/// Open the menu next to the icon (keyboard activation, scripted screenshots).
const WM_MENU_AT_ICON: u32 = WM_APP + 3;
/// A device scan finished; the result is in `SCAN_RESULT`.
const WM_DEVICES: u32 = WM_APP + 4;
/// Show the main window (tray click, menu, or a second launch of the app).
const WM_OPEN_WINDOW: u32 = WM_APP + 5;
/// A driver command started by `run_cli` finished.
const WM_CLI_DONE: u32 = WM_APP + 6;

const TRAY_CLASS: PCWSTR = w!("OpenDisplayTray");
const WINDOW_CLASS: PCWSTR = w!("OpenDisplayWindow");

// Main window buttons. 2 is IDCANCEL (Esc).
const IDC_CLOSE: usize = 2;
const IDC_CONNECT_ALL: usize = 201;
const IDC_DISCONNECT_ALL: usize = 202;
const IDC_EXTEND: usize = 203;
const IDC_MIRROR: usize = 204;
const IDC_ARRANGE: usize = 205;
const IDC_LOGS: usize = 206;
const IDC_QUIT: usize = 207;
/// Connect / Disconnect of device row n: IDC_ROW + n.
const IDC_ROW: usize = 300;
/// Display size of device row n: IDC_SIZE + n.
const IDC_SIZE: usize = 400;
/// Rescans for devices.
const SCAN_TIMER: usize = 1;

const ID_STATUS: usize = 1;
const ID_OPEN: usize = 2;
const ID_TOGGLE: usize = 3;
const ID_EXTEND: usize = 10;
const ID_MIRROR: usize = 11;
/// Mirror one specific screen: ID_MIRROR_SCREEN + index into `MIRROR_CHOICES`.
const ID_MIRROR_SCREEN: usize = 100;
const ID_CONN_AUTO: usize = 20;
const ID_CONN_USB: usize = 21;
const ID_CONN_WIFI: usize = 22;
const ID_SAVER_OFF: usize = 40;
const ID_SAVER_ON: usize = 41;
const ID_SAVER_AUTO: usize = 42;
const ID_AUTOSTART: usize = 30;
const ID_LOG: usize = 31;
const ID_OPEN_LOG: usize = 32;
const ID_INSTALL_DRIVER: usize = 33;
const ID_REAL_SIZE: usize = 34;
const ID_QUIT: usize = 99;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("OpenDisplay");

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_into(dst: &mut [u16], s: &str) {
    let src: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..src.len()].copy_from_slice(&src);
    dst[src.len()] = 0;
}

mod controller;
mod devices;
mod logging;
mod settings;
mod tray;
mod ui;
mod window;

use controller::*;
use devices::*;
use logging::*;
use settings::*;
use tray::*;
use ui::*;
use window::*;

fn handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_TRAY => {
            let event = lparam.0 as u32;
            if event == WM_LBUTTONUP {
                // Without a window (it could not be created) the menu is all there is.
                if with_ui(|ui| ui.window.hwnd.is_invalid()).unwrap_or(true) {
                    show_menu(hwnd, false);
                } else {
                    open_window();
                }
            } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                show_menu(hwnd, false);
            }
            Some(LRESULT(0))
        }
        WM_OPEN_WINDOW => {
            open_window();
            Some(LRESULT(0))
        }
        // The driver was installed or got more screens: start over on it.
        WM_CLI_DONE => {
            with_ui(|ui| {
                let _ = ui.control.send(Control::Set { sessions: ui.specs(), restart: true });
            });
            Some(LRESULT(0))
        }
        WM_MENU_AT_ICON => {
            show_menu(hwnd, true);
            Some(LRESULT(0))
        }
        // Menu commands also arrive this way (e.g. posted by tests or scripts).
        WM_COMMAND => {
            run_command(wparam.0 & 0xffff);
            Some(LRESULT(0))
        }
        WM_STATUS => {
            with_ui(|ui| ui.on_status());
            Some(LRESULT(0))
        }
        // `taskkill` without /F, uninstallers: quit cleanly like the menu item.
        WM_CLOSE => {
            quit();
            Some(LRESULT(0))
        }
        // Charger plugged in/out or energy saver toggled: follow it in Automatic.
        WM_POWERBROADCAST => {
            if wparam.0 == PBT_APMPOWERSTATUSCHANGE as usize {
                with_ui(|ui| {
                    if ui.settings.battery_saver == BatterySaver::Auto && ui.settings.saver_active() != ui.saver_applied {
                        tracing::info!("power source changed; battery saver {}", if on_battery() { "on" } else { "off" });
                        ui.apply();
                    }
                });
            }
            Some(LRESULT(1))
        }
        WM_QUERYENDSESSION => Some(LRESULT(1)),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                quit();
            }
            Some(LRESULT(0))
        }
        // Explorer restarted: put the icon back.
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            with_ui(|ui| ui.notify(NIM_ADD, None));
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

fn message_box(text: &str) {
    let t = wide(text);
    unsafe {
        MessageBoxW(None, PCWSTR(t.as_ptr()), w!("OpenDisplay"), MB_OK | MB_ICONINFORMATION);
    }
}

fn main() {
    app::set_dpi_awareness();
    let _instance = match SingleInstance::acquire() {
        Ok(i) => i,
        Err(e) => {
            // Started a second time: bring the running app's window up.
            match unsafe { FindWindowW(TRAY_CLASS, PCWSTR::null()) } {
                Ok(running) if !running.is_invalid() => unsafe {
                    let _ = PostMessageW(Some(running), WM_OPEN_WINDOW, WPARAM(0), LPARAM(0));
                },
                _ => message_box(&format!("{e:#}")),
            }
            return;
        }
    };
    init_logging();
    let settings = Settings::load();
    LOG_ON.store(settings.log_file, Ordering::Relaxed);
    tracing::info!("OpenDisplay {} starting", env!("CARGO_PKG_VERSION"));

    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class = TRAY_CLASS;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("OpenDisplay"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            message_box("Could not create the tray window.");
            return;
        };
        HWND_TRAY.store(hwnd.0 as isize, Ordering::Relaxed);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);

        let (tx, rx) = mpsc::channel();
        let ctl = std::thread::Builder::new()
            .name("controller".into())
            .spawn(move || controller(rx))
            .expect("controller thread");

        UI.with(|u| {
            *u.borrow_mut() = Some(Ui {
                hwnd,
                hinst,
                settings,
                control: tx,
                sessions: Vec::new(),
                saver_applied: false,
                paused: false,
                window: Window::default(),
                dpi: 96,
                font: HFONT::default(),
                font_title: HFONT::default(),
                font_small: HFONT::default(),
                icon_large: HICON::default(),
                scan: ScanResult::default(),
                rows: Vec::new(),
                addresses: Vec::new(),
                screens_asked: 0,
                modes_asked: Vec::new(),
            })
        });
        // Created after the UI state exists: its messages look the state up.
        let window = create_window(hinst);
        with_ui(|ui| {
            ui.window = window;
            ui.notify(NIM_ADD, None);
            ui.saver_applied = ui.settings.saver_active();
            let dpi = if window.hwnd.is_invalid() { GetDpiForSystem() } else { GetDpiForWindow(window.hwnd) };
            ui.layout(dpi);
            ui.rebuild();
        });
        if !window.hwnd.is_invalid() {
            SetTimer(Some(window.hwnd), SCAN_TIMER, 5000, None);
            start_scan(window.hwnd);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // Tab, Enter and Esc in the main window.
            if !window.hwnd.is_invalid() && IsDialogMessageW(window.hwnd, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        UI.with(|u| *u.borrow_mut() = None);
        let _ = ctl.join();
    }
}
