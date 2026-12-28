//! The borderless fullscreen window and its UI thread. Part of the small FFI layer: all window
//! `unsafe` lives here.
//!
//! The window has its own thread so its message loop never waits on decode. Input, display
//! changes, session lock and quit (Alt+F4 or the tray icon) are handed to the app as [`Event`]s.
//! The decode thread presents into the window (DXGI allows presenting from any thread) and polls
//! the flags in [`Ui`].

use crate::contact::{Act, At, Contacts, Pointer};
use crate::monitor::{self, MonitorInfo};
use opendisplay_proto::control::{ControlMessage, Pencil, PencilPhase, Proximity, Scroll, Touch};
use std::cell::{OnceCell, RefCell};
use std::ffi::c_void;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK,
    WTS_SESSIONSTATE_UNLOCK, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW,
    WTSRegisterSessionNotification, WTSSessionInfoEx, WTSUnRegisterSessionNotification,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_F2};
use windows::Win32::UI::Input::Pointer::{
    GetPointerInfo, GetPointerPenInfo, GetPointerType, POINTER_FLAG_CANCELED, POINTER_FLAG_PRIMARY,
    POINTER_FLAGS, POINTER_INFO, POINTER_PEN_INFO,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PWSTR, w};

/// Window pixels one wheel notch (120 units) scrolls: 3 lines of 16 px, like a default
/// Windows text view at 100% scale.
const NOTCH_PX: f64 = 48.0;
/// Window and tray icon: the app icon, rendered by tools/icon/export.py.
const ICO: &[u8] = include_bytes!("../assets/logo.ico");
/// Tray icon notifications.
const WM_TRAY: u32 = WM_APP + 1;
/// The video rect changed: show or hide the arrow even if the pointer does not move. wParam 1:
/// the picture went away.
const WM_VIDEO: u32 = WM_APP + 2;
const MENU_QUIT: usize = 1;
/// WM_POINTERUP's cancel flag in the high word of wParam ([IS_POINTER_CANCELED_WPARAM]): there
/// even when the pointer can no longer be queried.
///
/// [IS_POINTER_CANCELED_WPARAM]: https://learn.microsoft.com/en-us/windows/win32/inputmsg/wm-pointerup
const POINTER_MESSAGE_FLAG_CANCELED: usize = 0x8000;
/// Asks Windows again for the lock state while it is unknown.
const LOCK_TIMER: usize = 1;

/// What the UI thread reports to the app. The handler runs on the UI thread and must not block
/// for long.
pub enum Event {
    /// The monitor's size, position, refresh rate or DPI scale changed.
    DisplayChanged,
    /// Input for the sender, `t` unset, against the picture of this session generation.
    /// Boxed: a `ControlMessage` can be a large `hello`.
    Input(u64, Box<ControlMessage>),
    /// Windows cancelled the pen stroke against the picture of this generation; the owner ends
    /// it in the form the sender got it in.
    PenCancel(u64),
    /// The user quit. The window and tray icon are gone already; the app exits once the
    /// sender heard goodbye.
    Quit,
    /// The Windows session was locked (true) or unlocked (false).
    Locked(bool),
}

/// State shared with the decode thread.
pub struct Ui {
    hwnd: isize,
    /// The client area changed size; the presenter resizes its swap chain.
    pub resized: AtomicBool,
    /// F2 toggles the timing overlay.
    pub overlay: AtomicBool,
    /// The session was locked at start, or its state was not known yet ([`Event::Locked`]
    /// follows once it is).
    pub locked_at_start: bool,
    /// The picture on screen, which input is measured against.
    shown: Mutex<Shown>,
}

/// What is on screen. Read as one, so input never pairs one session's picture with another's.
#[derive(Clone, Copy, Default)]
struct Shown {
    /// Where the video is drawn in client pixels, x | y << 16 | w << 32 | h << 48; 0 while no video.
    rect: u64,
    /// Decoded video size, w | h << 32, to convert scroll deltas to video pixels.
    size: u64,
    /// The session generation the picture belongs to.
    generation: u64,
}

impl Ui {
    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut c_void)
    }

    /// Records what is on screen: the video's client rect and decoded size for session
    /// `generation`, or None without video.
    pub fn set_video(&self, rect: (u32, u32, u32, u32), size: Option<(u32, u32)>, generation: u64) {
        let (rect, size) = size.map_or((0, 0), |s| {
            let r = rect.0 as u64
                | (rect.1 as u64) << 16
                | (rect.2 as u64) << 32
                | (rect.3 as u64) << 48;
            (r, s.0 as u64 | (s.1 as u64) << 32)
        });
        let old = std::mem::replace(
            &mut *self.shown.lock().unwrap(),
            Shown {
                rect,
                size,
                generation,
            },
        );
        if old.rect != rect {
            let gone = WPARAM((rect == 0) as usize);
            // SAFETY: posting to our own window; nothing waits for it.
            let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_VIDEO, gone, LPARAM(0)) };
        }
    }

    fn shown(&self) -> Shown {
        *self.shown.lock().unwrap()
    }

    /// Hides the window and removes the tray icon, as Quit does; returns once done.
    pub fn close(&self) {
        // SAFETY: a message to our own window, handled on its thread.
        unsafe { SendMessageW(self.hwnd(), WM_CLOSE, None, None) };
    }

    /// Hides the window from any thread without waiting for the UI thread ([ShowWindowAsync]).
    ///
    /// [ShowWindowAsync]: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-showwindowasync
    pub fn hide(&self) {
        // SAFETY: posts a show request to our own window.
        let _ = unsafe { ShowWindowAsync(self.hwnd(), SW_HIDE) };
    }
}

/// The picture on screen, if the window is up.
fn shown() -> Option<Shown> {
    UI.with(|u| u.get().map(|u| u.shown()))
}

/// Client pixel -> normalized video position (clamped to 0..1), and whether it is inside the
/// video. None while no video is shown.
pub fn normalize(rect: u64, px: i32, py: i32) -> Option<(f64, f64, bool)> {
    let f = |shift: u32| (rect >> shift & 0xFFFF) as f64;
    let (rx, ry, rw, rh) = (f(0), f(16), f(32), f(48));
    if rw == 0.0 || rh == 0.0 {
        return None;
    }
    let (x, y) = ((px as f64 - rx) / rw, (py as f64 - ry) / rh);
    Some((
        x.clamp(0.0, 1.0),
        y.clamp(0.0, 1.0),
        (0.0..1.0).contains(&x) && (0.0..1.0).contains(&y),
    ))
}

/// Windows pen tilt (degrees from vertical along x and y; +y tilts toward the user) -> (azimuth,
/// altitude) in radians. Azimuth is the barrel's direction on screen as atan2(y, x) with y down;
/// altitude π/2 is perpendicular.
pub fn tilt(tx: f64, ty: f64) -> (f64, f64) {
    let (a, b) = (tx.to_radians().tan(), ty.to_radians().tan());
    let r = a.hypot(b);
    (if r == 0.0 { 0.0 } else { b.atan2(a) }, 1f64.atan2(r))
}

struct State {
    monitor: Option<MonitorInfo>,
    on_event: Box<dyn FnMut(Event)>,
    contacts: Contacts,
}

thread_local! {
    static UI: OnceCell<Arc<Ui>> = const { OnceCell::new() };
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Opens the window over the configured monitor, with a tray icon, on a new UI thread.
pub fn spawn(on_event: impl FnMut(Event) + Send + 'static) -> io::Result<Arc<Ui>> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new().name("ui".into()).spawn(move || {
        let m = monitor::current().ok();
        match create(m) {
            Ok(hwnd) => {
                // Without lock notifications a locked screen would keep serving: refuse to start.
                if let Err(e) = watch_lock(hwnd) {
                    let _ = tx.send(Err(io::Error::other(format!(
                        "Windows does not tell od-receiver when the screen locks ({e}). Start it again in a moment."
                    ))));
                    return;
                }
                // Not known yet: count it as locked, and ask again until Windows knows.
                let locked = session_locked();
                if locked.is_none() {
                    log::warn!("session lock state unknown: not taking senders until it is known");
                    // SAFETY: a timer on our own window.
                    if unsafe { SetTimer(Some(hwnd), LOCK_TIMER, 1000, None) } == 0 {
                        // SAFETY: our own window, registered above.
                        let _ = unsafe { WTSUnRegisterSessionNotification(hwnd) };
                        let _ = tx.send(Err(io::Error::other(
                            "Windows cannot say yet whether the screen is locked. Start od-receiver again in a moment.",
                        )));
                        return;
                    }
                }
                let ui = Arc::new(Ui {
                    hwnd: hwnd.0 as isize,
                    resized: AtomicBool::new(false),
                    overlay: AtomicBool::new(false),
                    locked_at_start: locked.unwrap_or(true),
                    shown: Mutex::default(),
                });
                UI.with(|u| u.set(ui.clone()).ok());
                STATE.set(Some(State {
                    monitor: m,
                    on_event: Box::new(on_event),
                    contacts: Contacts::default(),
                }));
                tray(hwnd, NIM_ADD);
                let _ = tx.send(Ok(ui));
                message_loop();
            }
            Err(e) => {
                let _ = tx.send(Err(io::Error::other(e)));
            }
        }
    })?;
    rx.recv().map_err(io::Error::other)?
}

/// Registers for lock and unlock notifications. Right after logon the session service may not
/// be up yet ([WTSRegisterSessionNotification] fails with RPC_S_INVALID_BINDING then): try again
/// for a few seconds.
///
/// [WTSRegisterSessionNotification]: https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification
fn watch_lock(hwnd: HWND) -> windows::core::Result<()> {
    let mut tries = 0;
    loop {
        // SAFETY: registering our own window for lock/unlock notifications.
        match unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) } {
            Err(e) if tries < 20 => {
                log::warn!("no session lock notifications yet ({e}); retrying");
                tries += 1;
                thread::sleep(std::time::Duration::from_millis(250));
            }
            r => return r,
        }
    }
}

/// What a complete [WTSINFOEXW] of `level` with `flags` says about the lock: Some only for a
/// level-1 record that says locked or unlocked. Windows may also say it does not know.
///
/// [WTSINFOEXW]: https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/ns-wtsapi32-wtsinfoex_level1_w
fn lock_state(level: u32, flags: i32) -> Option<bool> {
    if level != 1 {
        return None;
    }
    match flags as u32 {
        WTS_SESSIONSTATE_LOCK => Some(true),
        WTS_SESSIONSTATE_UNLOCK => Some(false),
        _ => None,
    }
}

/// Whether the Windows session is locked right now; None if Windows cannot say.
pub fn session_locked() -> Option<bool> {
    let mut buf = PWSTR::null();
    let mut len = 0;
    // SAFETY: WTS allocates `buf`; it is read as the documented WTSINFOEXW and freed below.
    unsafe {
        if let Err(e) = WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buf,
            &mut len,
        ) {
            log::warn!("session lock state unknown: {e}");
            return None;
        }
        let info = (len as usize >= size_of::<WTSINFOEXW>()).then(|| &*buf.0.cast::<WTSINFOEXW>());
        let locked = info.and_then(|i| lock_state(i.Level, i.Data.WTSInfoExLevel1.SessionFlags));
        WTSFreeMemory(buf.0.cast());
        if locked.is_none() {
            log::warn!("session lock state unknown");
        }
        locked
    }
}

/// Shows a fatal error and waits until it is dismissed (there is no console to print to).
pub fn error_box(text: &str) {
    // SAFETY: both strings outlive the call; no owner window.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("od-receiver"),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

/// Shows `text` in a message box on its own thread (so neither the caller nor the UI thread
/// blocks). At most one is open at a time.
pub fn alert(text: String) {
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = thread::Builder::new().name("alert".into()).spawn(move || {
        // SAFETY: both strings outlive the call; no owner window.
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(text),
                w!("od-receiver"),
                MB_OK | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND,
            );
        }
        OPEN.store(false, Ordering::Release);
    });
}

fn create(m: Option<MonitorInfo>) -> windows::core::Result<HWND> {
    let m = m.unwrap_or(MonitorInfo::FALLBACK);
    // SAFETY: class and window creation with static strings and our own wndproc; the class
    // struct is fully initialized and lives across the call.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: icon(GetSystemMetrics(SM_CXICON)),
            hIconSm: icon(GetSystemMetrics(SM_CXSMICON)),
            lpszClassName: w!("od-receiver"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        // A plain popup exactly covering the monitor is what DWM promotes to independent flip.
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("od-receiver"),
            w!("od-receiver"),
            WS_POPUP | WS_VISIBLE,
            m.left,
            m.top,
            m.width as i32,
            m.height as i32,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

fn message_loop() {
    let mut msg = MSG::default();
    // SAFETY: standard message pump on the thread that owns the window.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ui = || UI.with(|u| u.get().cloned());
    // Signed client coordinates from a mouse message.
    let (mx, my) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    match msg {
        WM_SIZE => {
            if let Some(ui) = ui() {
                ui.resized.store(true, Ordering::Release);
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 == VK_F2.0 as usize => {
            if let Some(ui) = ui() {
                ui.overlay.fetch_xor(true, Ordering::AcqRel);
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            display_changed(hwnd);
            LRESULT(0)
        }
        // The sender's cursor is drawn over the video, so the arrow is hidden there only; the
        // idle screen, the black bars and everything else keep it.
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT && over_video(hwnd) => {
            // SAFETY: hiding the cursor while it is over our own client area.
            unsafe { SetCursor(None) };
            LRESULT(1)
        }
        WM_VIDEO => {
            if wp.0 != 0 {
                // SAFETY: releasing our own capture, if we hold it: a drag over a picture that
                // went away ends now, not when the button comes up.
                let _ = unsafe { ReleaseCapture() };
            }
            refresh_cursor(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if touch(Pointer::Mouse, Act::Down, Some((mx, my))) {
                // SAFETY: capturing the mouse for our own window.
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            touch(Pointer::Mouse, Act::Move, Some((mx, my)));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            touch(Pointer::Mouse, Act::Up, Some((mx, my)));
            // SAFETY: releasing our own capture. The contact already ended, so the resulting
            // WM_CAPTURECHANGED sends nothing.
            let _ = unsafe { ReleaseCapture() };
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            touch(Pointer::Mouse, Act::Cancel, None);
            LRESULT(0)
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            scroll(msg == WM_MOUSEHWHEEL, (wp.0 >> 16) as i16 as f64);
            LRESULT(0)
        }
        WM_POINTERDOWN
        | WM_POINTERUPDATE
        | WM_POINTERUP
        | WM_POINTERENTER
        | WM_POINTERLEAVE
        | WM_POINTERCAPTURECHANGED => {
            // Touch and pen are read here; anything else gets the default (mouse) promotion.
            if pointer(hwnd, msg, wp) {
                LRESULT(0)
            } else {
                // SAFETY: default handling with the arguments we were given.
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            }
        }
        WM_TRAY if matches!(lp.0 as u32 & 0xFFFF, WM_RBUTTONUP | WM_CONTEXTMENU) => {
            if tray_menu(hwnd) {
                quit(hwnd);
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == LOCK_TIMER => {
            if let Some(locked) = session_locked() {
                // SAFETY: our own window's timer.
                let _ = unsafe { KillTimer(Some(hwnd), LOCK_TIMER) };
                emit(Event::Locked(locked));
            }
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE if matches!(wp.0 as u32, WTS_SESSION_LOCK | WTS_SESSION_UNLOCK) => {
            emit(Event::Locked(wp.0 as u32 == WTS_SESSION_LOCK));
            LRESULT(0)
        }
        // Alt+F4.
        WM_CLOSE => {
            quit(hwnd);
            LRESULT(0)
        }
        // The swap chain covers everything; skipping GDI's erase avoids a white flash.
        WM_ERASEBKGND => LRESULT(1),
        // SAFETY: default handling with the arguments we were given.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Mouse / touch contact `act` at client pixel `px` (None: position unknown). A contact that
/// begins outside the video is ignored until it ends. Returns true if a phase was sent.
fn touch(p: Pointer, act: Act, px: Option<(i32, i32)>) -> bool {
    let Some(v) = shown() else {
        return false;
    };
    STATE.with_borrow_mut(|s| {
        let Some(s) = s else { return false };
        let at = px.and_then(|(x, y)| normalize(v.rect, x, y));
        let Some((phase, x, y)) = s.contacts.touch(v.generation, p, act, at) else {
            return false;
        };
        (s.on_event)(Event::Input(
            v.generation,
            Box::new(ControlMessage::Touch(Touch {
                phase,
                x,
                y,
                t: None,
            })),
        ));
        true
    })
}

/// Whether the pointer is over the live video in our client area.
fn over_video(hwnd: HWND) -> bool {
    let Some(v) = shown() else { return false };
    let mut p = POINT::default();
    // SAFETY: cursor position into a local, converted for our own window.
    let known = unsafe { GetCursorPos(&mut p).is_ok() && ScreenToClient(hwnd, &mut p).as_bool() };
    known && matches!(normalize(v.rect, p.x, p.y), Some((_, _, true)))
}

/// Video appeared, moved or went away under a pointer that may not move: set the cursor now
/// rather than at the next WM_SETCURSOR.
fn refresh_cursor(hwnd: HWND) {
    let mut p = POINT::default();
    // SAFETY: cursor queries; the cursor is set only while it is over our own window.
    unsafe {
        if GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == hwnd {
            SetCursor(if over_video(hwnd) {
                None
            } else {
                LoadCursorW(None, IDC_ARROW).ok()
            });
        }
    }
}

/// Wheel delta (120 per notch) -> `scroll` in video pixels with natural sign (§6.1): wheel
/// forward (positive) moves content down, so +dy; wheel right (positive) moves content left, so -dx.
fn scroll(horizontal: bool, delta: f64) {
    let Some(Shown {
        rect,
        size,
        generation,
    }) = shown()
    else {
        return;
    };
    let (rw, rh) = ((rect >> 32 & 0xFFFF) as f64, (rect >> 48) as f64);
    if rw == 0.0 || rh == 0.0 {
        return;
    }
    let px = delta / 120.0 * NOTCH_PX;
    let msg = if horizontal {
        ControlMessage::Scroll(Scroll {
            dx: -px * (size & 0xFFFF_FFFF) as f64 / rw,
            dy: 0.0,
        })
    } else {
        ControlMessage::Scroll(Scroll {
            dx: 0.0,
            dy: px * (size >> 32) as f64 / rh,
        })
    };
    emit(Event::Input(generation, Box::new(msg)));
}

fn emit(e: Event) {
    STATE.with_borrow_mut(|s| {
        if let Some(s) = s {
            (s.on_event)(e);
        }
    });
}

/// Hides the window and the tray icon at once, then asks the app to quit. Nothing here waits:
/// the goodbye to the sender happens on the session owner's thread, and the app exits when
/// that is done, while this thread keeps pumping messages (which DXGI may need meanwhile).
fn quit(hwnd: HWND) {
    // SAFETY: hiding our own window on its own thread, and ending the lock notifications
    // `spawn` registered it for.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = WTSUnRegisterSessionNotification(hwnd);
    }
    tray(hwnd, NIM_DELETE);
    emit(Event::Quit);
}

/// Adds or removes the tray icon.
/// shortcut: not re-added if Explorer restarts (TaskbarCreated); handle it if that matters.
fn tray(hwnd: HWND, op: NOTIFY_ICON_MESSAGE) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        // Only adding needs an icon.
        hIcon: if op == NIM_ADD {
            // SAFETY: reading a system metric.
            icon(unsafe { GetSystemMetrics(SM_CXSMICON) })
        } else {
            HICON::default()
        },
        ..Default::default()
    };
    for (d, c) in nid.szTip.iter_mut().zip(crate::NAME_VERSION.encode_utf16()) {
        *d = c;
    }
    // SAFETY: `nid` is fully initialized and outlives the call.
    if !unsafe { Shell_NotifyIconW(op, &nid) }.as_bool() && op == NIM_ADD {
        log::warn!("tray icon could not be added");
    }
    if !nid.hIcon.is_invalid() {
        // SAFETY: the shell keeps its own copy of the icon; ours is no longer used.
        let _ = unsafe { DestroyIcon(nid.hIcon) };
    }
}

/// The `.ico` image best suited to `size` px: the smallest at least that big, else the largest.
fn ico_entry(ico: &[u8], size: u32) -> Option<&[u8]> {
    let u32_at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let count = u16::from_le_bytes([*ico.get(4)?, *ico.get(5)?]) as usize;
    (0..count)
        .filter_map(|i| {
            let e = ico.get(6 + 16 * i..22 + 16 * i)?;
            let side = if e[0] == 0 { 256 } else { e[0] as u32 };
            let (len, off) = (u32_at(e, 8) as usize, u32_at(e, 12) as usize);
            Some((side, ico.get(off..off.checked_add(len)?)?))
        })
        .min_by_key(|&(side, _)| (side < size, side.abs_diff(size)))
        .map(|(_, data)| data)
}

/// `bytes` in DWORD-aligned storage, as [CreateIconFromResourceEx] requires: an entry inside the
/// embedded .ico starts wherever the file puts it.
///
/// [CreateIconFromResourceEx]: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-createiconfromresourceex
fn aligned(bytes: &[u8]) -> Vec<u32> {
    let mut words = vec![0u32; bytes.len().div_ceil(4)];
    for (w, b) in words.iter_mut().zip(bytes.chunks(4)) {
        let mut le = [0; 4];
        le[..b.len()].copy_from_slice(b);
        *w = u32::from_ne_bytes(le);
    }
    words
}

/// The app icon at `size` px; the default (no icon) if it cannot be built.
fn icon(size: i32) -> HICON {
    let Some(data) = ico_entry(ICO, size as u32) else {
        return HICON::default();
    };
    let words = aligned(data);
    // SAFETY: the words hold `data`'s bytes in order and outlive the call.
    let data = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), data.len()) };
    // SAFETY: `data` is one complete icon image (PNG or DIB) from our embedded .ico.
    unsafe { CreateIconFromResourceEx(data, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR) }
        .unwrap_or_default()
}

/// Shows the tray menu at the cursor; true if Quit was chosen.
fn tray_menu(hwnd: HWND) -> bool {
    // SAFETY: a menu we create, show modally and destroy; our own window owns it.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return false;
        };
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit od-receiver"));
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Required so the menu closes when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        cmd.0 == MENU_QUIT as i32
    }
}

/// What a pointer message means for the contact: None for messages that change nothing.
/// `cancelled` is the message's own cancel flag.
fn act(msg: u32, flags: POINTER_FLAGS, cancelled: bool) -> Option<Act> {
    match msg {
        WM_POINTERDOWN => Some(Act::Down),
        WM_POINTERUPDATE | WM_POINTERENTER => Some(Act::Move),
        WM_POINTERUP if cancelled || flags.contains(POINTER_FLAG_CANCELED) => Some(Act::Cancel),
        WM_POINTERUP => Some(Act::Up),
        WM_POINTERLEAVE => Some(Act::Leave),
        _ => None,
    }
}

/// Handles a touch or pen pointer message; returns false for other pointer types.
fn pointer(hwnd: HWND, msg: u32, wp: WPARAM) -> bool {
    let id = (wp.0 & 0xFFFF) as u32;
    let cancelled = msg == WM_POINTERUP && (wp.0 >> 16) & POINTER_MESSAGE_FLAG_CANCELED != 0;
    // How a contact ends when the pointer cannot be queried: by id alone, where it was last seen.
    let up = if cancelled { Act::Cancel } else { Act::Up };
    let end = |act| {
        let touched = touch(Pointer::Touch(id), act, None);
        pen_event(id, act, None, None) || touched
    };
    // Capture loss: the pointer may be gone, so no query.
    if msg == WM_POINTERCAPTURECHANGED {
        return end(Act::Cancel);
    }
    let mut ty = POINTER_INPUT_TYPE::default();
    // SAFETY: querying a pointer id from the current message.
    if unsafe { GetPointerType(id, &mut ty) }.is_err() {
        // The end of a contact is never lost; anything else gets the default handling.
        return msg == WM_POINTERUP && end(up);
    }
    let client = |info: &POINTER_INFO| {
        let mut p = info.ptPixelLocation;
        // SAFETY: converting a point for our own window.
        let _ = unsafe { ScreenToClient(hwnd, &mut p) };
        (p.x, p.y)
    };
    if ty == PT_TOUCH {
        let mut info = POINTER_INFO::default();
        // SAFETY: as above, with a local out-param.
        if unsafe { GetPointerInfo(id, &mut info) }.is_err() {
            // Nothing known but that it ended: end it where it was last seen.
            if msg == WM_POINTERUP {
                touch(Pointer::Touch(id), up, None);
            }
            return true;
        }
        match act(msg, info.pointerFlags, cancelled) {
            // The protocol carries one finger: only the primary contact begins one.
            Some(Act::Down) if !info.pointerFlags.contains(POINTER_FLAG_PRIMARY) => {}
            Some(Act::Leave) | None => {}
            Some(a) => {
                touch(Pointer::Touch(id), a, Some(client(&info)));
            }
        }
        return true;
    }
    if ty != PT_PEN {
        return false;
    }
    let mut pen = POINTER_PEN_INFO::default();
    // SAFETY: as above, with a local out-param.
    if unsafe { GetPointerPenInfo(id, &mut pen) }.is_err() {
        if msg == WM_POINTERUP {
            pen_event(id, up, None, None);
        }
        return true;
    }
    if let Some(a) = act(msg, pen.pointerInfo.pointerFlags, cancelled) {
        pen_event(id, a, Some(client(&pen.pointerInfo)), Some(&pen));
    }
    true
}

/// Pen pointer `id` did `act` at client pixel `px` (None: unknown); `pen` has its pressure and
/// tilt. Returns true if anything was sent.
fn pen_event(id: u32, act: Act, px: Option<(i32, i32)>, pen: Option<&POINTER_PEN_INFO>) -> bool {
    let Some(v) = shown() else {
        return false;
    };
    let at: At = px.and_then(|(x, y)| normalize(v.rect, x, y));
    // Each axis only if Windows says it is valid.
    let has = |m| pen.is_some_and(|p| p.penMask & m != 0);
    let axis = |m, d: i32| if has(m) { d.clamp(-90, 90) as f64 } else { 0.0 };
    let (tx, ty) = pen.map_or((0.0, 0.0), |p| {
        (
            axis(PEN_MASK_TILT_X, p.tiltX),
            axis(PEN_MASK_TILT_Y, p.tiltY),
        )
    });
    let (azimuth, altitude) = tilt(tx, ty);
    let pressure = match pen {
        Some(p) if has(PEN_MASK_PRESSURE) => (p.pressure as f64 / 1024.0).min(1.0),
        _ => 1.0,
    };
    STATE.with_borrow_mut(|s| {
        let Some(s) = s else { return false };
        let out = s.contacts.pen(v.generation, id, act, at);
        let (x, y) = (out.x, out.y);
        if act == Act::Cancel && out.pencil == Some(PencilPhase::Up) {
            (s.on_event)(Event::PenCancel(v.generation));
        } else if let Some(phase) = out.pencil {
            let pressure = match phase {
                PencilPhase::Down | PencilPhase::Move => pressure,
                PencilPhase::Up | PencilPhase::Hover => 0.0,
            };
            (s.on_event)(Event::Input(
                v.generation,
                Box::new(ControlMessage::Pencil(Pencil {
                    phase,
                    x,
                    y,
                    pressure,
                    azimuth,
                    altitude,
                    rotation: 0.0,
                    t: None,
                })),
            ));
        }
        if let Some(entering) = out.proximity {
            (s.on_event)(Event::Input(
                v.generation,
                Box::new(ControlMessage::Proximity(Proximity { entering, x, y })),
            ));
        }
        out.pencil.is_some() || out.proximity.is_some()
    })
}

fn display_changed(hwnd: HWND) {
    let Ok(m) = monitor::current() else { return };
    // Not borrowed across SetWindowPos, which re-enters wndproc with WM_SIZE.
    let changed =
        STATE.with_borrow_mut(|s| s.as_mut().is_some_and(|s| s.monitor.replace(m) != Some(m)));
    if !changed {
        return;
    }
    // SAFETY: repositioning our own window.
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            m.left,
            m.top,
            m.width as i32,
            m.height as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    emit(Event::DisplayChanged);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

    #[test]
    fn normalize_against_video_rect() {
        let ui = Ui {
            hwnd: 0,
            resized: false.into(),
            overlay: false.into(),
            locked_at_start: false,
            shown: Mutex::default(),
        };
        assert_eq!(normalize(ui.shown().rect, 10, 10), None, "no video yet");
        ui.set_video((96, 0, 1728, 1080), Some((1920, 1200)), 7); // pillarboxed
        assert_eq!(ui.shown().generation, 7);
        let r = ui.shown().rect;
        assert_eq!(normalize(r, 96, 0), Some((0.0, 0.0, true)));
        assert_eq!(
            normalize(r, 96 + 1728, 1080),
            Some((1.0, 1.0, false)),
            "one past the edge"
        );
        assert_eq!(normalize(r, 96 + 864, 540), Some((0.5, 0.5, true)));
        assert_eq!(
            normalize(r, 10, 540),
            Some((0.0, 0.5, false)),
            "black bar clamps"
        );
        ui.set_video((96, 0, 1728, 1080), None, 8);
        assert_eq!(normalize(ui.shown().rect, 500, 500), None);
    }

    #[test]
    fn picks_icon_size() {
        let side = |s| ico_entry(ICO, s).map(<[u8]>::as_ptr);
        let sizes: Vec<_> = [16, 20, 24, 32, 40, 48, 64, 128, 256]
            .iter()
            .map(|&s| side(s))
            .collect();
        assert!(
            sizes.iter().all(Option::is_some),
            "every size present: {sizes:?}"
        );
        assert_ne!(side(18), side(16), "not the smaller one");
        assert_eq!(side(18), side(20), "rounds up");
        assert_eq!(side(500), side(256), "largest when nothing is big enough");
        assert_eq!(ico_entry(b"short", 16), None);
        for s in [16, 24, 32, 48] {
            let data = ico_entry(ICO, s).unwrap();
            let words = aligned(data);
            // SAFETY: reading the words' own bytes.
            let bytes =
                unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), data.len()) };
            assert_eq!(bytes, data, "{s} px kept byte for byte");
        }
    }

    /// Only a level-1 record that says locked or unlocked is an answer; unknown (-1), any other
    /// value or level leaves the receiver offline until Windows knows.
    #[test]
    fn lock_state_needs_a_definite_answer() {
        assert_eq!(lock_state(1, 0), Some(true));
        assert_eq!(lock_state(1, 1), Some(false));
        assert_eq!(lock_state(1, -1), None, "WTS_SESSIONSTATE_UNKNOWN");
        assert_eq!(lock_state(1, 2), None);
        assert_eq!(lock_state(2, 1), None, "another level");
    }

    #[test]
    fn tilt_to_azimuth_altitude() {
        let close =
            |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9;
        assert!(close(tilt(0.0, 0.0), (0.0, FRAC_PI_2)), "upright");
        assert!(close(tilt(45.0, 0.0), (0.0, FRAC_PI_4)), "leaning right");
        assert!(
            close(tilt(0.0, 45.0), (FRAC_PI_2, FRAC_PI_4)),
            "leaning toward the user (down)"
        );
        assert!(
            close(tilt(-45.0, 0.0), (std::f64::consts::PI, FRAC_PI_4)),
            "leaning left"
        );
    }
}
