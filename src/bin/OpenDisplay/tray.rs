//! The notification area icon's menu, and the commands behind it.

use super::*;

impl Ui {
    /// The tray menu for the current state; the caller tracks and destroys it.
    pub(crate) fn build_menu(&self) -> Option<HMENU> {
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
            let add = |m: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str| {
                let t = wide(text);
                let _ = AppendMenuW(m, flags, id, PCWSTR(t.as_ptr()));
            };
            add(menu, MF_STRING | MF_GRAYED, ID_STATUS, &self.status_text().0);
            add(menu, MF_SEPARATOR, 0, "");
            if !self.window.hwnd.is_invalid() {
                add(menu, MF_STRING, ID_OPEN, "&Devices...");
                let _ = SetMenuDefaultItem(menu, ID_OPEN as u32, 0);
            }
            add(menu, MF_STRING, ID_TOGGLE, if self.paused { "Co&nnect" } else { "Disc&onnect" });
            add(menu, MF_SEPARATOR, 0, "");

            add(menu, MF_STRING | check(self.settings.display == DisplayMode::Extend), ID_EXTEND, "&Extend: use as a second screen");
            if let Ok(mirror) = CreatePopupMenu() {
                let mirroring = self.settings.display == DisplayMode::Mirror;
                let chosen = self.settings.mirror_screen.as_deref();
                add(mirror, MF_STRING | check(mirroring && chosen.is_none()), ID_MIRROR, "&Main screen");
                let screens = mirror_screens();
                for (i, (path, label)) in screens.iter().enumerate() {
                    let on = mirroring && chosen.is_some_and(|c| c.eq_ignore_ascii_case(path));
                    add(mirror, MF_STRING | check(on), ID_MIRROR_SCREEN + i, &format!("{label}"));
                }
                *MIRROR_CHOICES.lock().unwrap_or_else(|e| e.into_inner()) = screens;
                let label = if mirroring { "&Mirror a screen (active)" } else { "&Mirror a screen" };
                let t = wide(label);
                let _ = AppendMenuW(menu, MF_POPUP, mirror.0 as usize, PCWSTR(t.as_ptr()));
            }
            add(menu, MF_SEPARATOR, 0, "");

            if let Ok(conn) = CreatePopupMenu() {
                let c = self.settings.connection;
                add(conn, MF_STRING | check(c == Connection::Auto), ID_CONN_AUTO, "&Automatic (USB, else Wi-Fi)");
                add(conn, MF_STRING | check(c == Connection::Usb), ID_CONN_USB, "&USB cable only");
                add(conn, MF_STRING | check(c == Connection::Wifi), ID_CONN_WIFI, "&Wi-Fi only");
                let t = wide("&Connection");
                let _ = AppendMenuW(menu, MF_POPUP, conn.0 as usize, PCWSTR(t.as_ptr()));
            }
            if let Ok(saver) = CreatePopupMenu() {
                let b = self.settings.battery_saver;
                add(saver, MF_STRING | check(b == BatterySaver::Off), ID_SAVER_OFF, "O&ff: smoothest (up to 60 fps)");
                add(saver, MF_STRING | check(b == BatterySaver::On), ID_SAVER_ON, "&On: 30 fps, less GPU and battery use");
                add(saver, MF_STRING | check(b == BatterySaver::Auto), ID_SAVER_AUTO, "&Automatic: on when running on battery");
                let label = if self.settings.saver_active() { "&Battery saver (active)" } else { "&Battery saver" };
                let t = wide(label);
                let _ = AppendMenuW(menu, MF_POPUP, saver.0 as usize, PCWSTR(t.as_ptr()));
            }
            add(
                menu,
                MF_STRING | check(!self.settings.full_resolution),
                ID_REAL_SIZE,
                "Screens at their &real size (softer picture)",
            );
            add(menu, MF_STRING | check(autostart_enabled()), ID_AUTOSTART, "&Start with Windows");
            add(menu, MF_STRING | check(self.settings.log_file), ID_LOG, "Write &log file");
            if log_path().exists() {
                add(menu, MF_STRING, ID_OPEN_LOG, "O&pen log file");
            }
            if !driver::installed() {
                add(menu, MF_SEPARATOR, 0, "");
                add(menu, MF_STRING, ID_INSTALL_DRIVER, "&Install virtual display driver...");
            }
            add(menu, MF_SEPARATOR, 0, "");
            add(menu, MF_STRING, ID_QUIT, "&Quit OpenDisplay");

            Some(menu)
        }
    }

    pub(crate) fn command(&mut self, id: usize) -> Action {
        match id {
            ID_OPEN => return Action::OpenWindow,
            ID_TOGGLE => {
                self.paused = !self.paused;
                self.apply();
                return Action::None;
            }
            _ => {}
        }
        let s = &mut self.settings;
        match id {
            ID_EXTEND if s.display != DisplayMode::Extend => {
                s.display = DisplayMode::Extend;
                self.apply();
            }
            ID_MIRROR if s.display != DisplayMode::Mirror || s.mirror_screen.is_some() => {
                s.display = DisplayMode::Mirror;
                s.mirror_screen = None;
                s.mirror_label.clear();
                self.apply();
            }
            id if id >= ID_MIRROR_SCREEN && id < ID_MIRROR_SCREEN + 64 => {
                let choice = MIRROR_CHOICES
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(id - ID_MIRROR_SCREEN)
                    .cloned();
                if let Some((path, label)) = choice {
                    if s.display != DisplayMode::Mirror || s.mirror_screen.as_deref() != Some(path.as_str()) {
                        s.display = DisplayMode::Mirror;
                        s.mirror_screen = Some(path);
                        s.mirror_label = label;
                        self.apply();
                    }
                }
            }
            ID_CONN_AUTO | ID_CONN_USB | ID_CONN_WIFI => {
                let c = match id {
                    ID_CONN_USB => Connection::Usb,
                    ID_CONN_WIFI => Connection::Wifi,
                    _ => Connection::Auto,
                };
                if s.connection != c {
                    s.connection = c;
                    self.apply();
                }
            }
            ID_SAVER_OFF | ID_SAVER_ON | ID_SAVER_AUTO => {
                let b = match id {
                    ID_SAVER_ON => BatterySaver::On,
                    ID_SAVER_AUTO => BatterySaver::Auto,
                    _ => BatterySaver::Off,
                };
                if s.battery_saver != b {
                    s.battery_saver = b;
                    if self.settings.saver_active() != self.saver_applied {
                        self.apply();
                    } else {
                        self.settings.save();
                    }
                }
            }
            ID_REAL_SIZE => {
                s.full_resolution = !s.full_resolution;
                self.apply();
            }
            ID_AUTOSTART => set_autostart(!autostart_enabled()),
            ID_LOG => {
                s.log_file = !s.log_file;
                s.save();
                LOG_ON.store(s.log_file, Ordering::Relaxed);
                if !s.log_file {
                    *LOG_FILE.lock().unwrap_or_else(|e| e.into_inner()) = None;
                }
            }
            ID_OPEN_LOG => open_path(&log_path()),
            ID_INSTALL_DRIVER => {
                run_cli("install-driver".into());
            }
            ID_QUIT => return Action::Quit,
            _ => {}
        }
        Action::None
    }
}

pub(crate) fn open_path(p: &std::path::Path) {
    let p = wide(&p.to_string_lossy());
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// A driver command is running (one administrator prompt at a time).
pub(crate) static CLI_BUSY: AtomicBool = AtomicBool::new(false);

/// Run a driver command of `opendisplay-win` (`install-driver`,
/// `set-monitors <n>`): it asks for admin rights itself and shows the
/// result. `WM_CLI_DONE` then restarts the sessions to pick the change up.
/// Returns false when it could not be started (one is running already).
pub(crate) fn run_cli(args: String) -> bool {
    let Some(cli) = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("opendisplay-win.exe"))) else {
        return false;
    };
    if !cli.exists() || CLI_BUSY.swap(true, Ordering::Relaxed) {
        return false;
    }
    std::thread::spawn(move || {
        let exe = wide(&cli.to_string_lossy());
        let args = wide(&args);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("open"),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe {
            if ShellExecuteExW(&mut info).is_ok() && !info.hProcess.is_invalid() {
                windows::Win32::System::Threading::WaitForSingleObject(info.hProcess, u32::MAX);
                let _ = windows::Win32::Foundation::CloseHandle(info.hProcess);
            }
        }
        CLI_BUSY.store(false, Ordering::Relaxed);
        let h = HWND_TRAY.load(Ordering::Relaxed);
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), WM_CLI_DONE, WPARAM(0), LPARAM(0));
        }
    });
    true
}

pub(crate) fn autostart_enabled() -> bool {
    unsafe {
        let mut len = 0u32;
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, RRF_RT_REG_SZ, None, None, Some(&mut len)).is_ok()
    }
}

pub(crate) fn set_autostart(on: bool) {
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let cmd = wide(&format!("\"{}\"", exe.display()));
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ.0,
                Some(cmd.as_ptr() as _),
                (cmd.len() * 2) as u32,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
        }
    }
}

/// Stop streaming (taking the virtual monitor down), remove the icon, exit.
pub(crate) fn quit() {
    let control = with_ui(|ui| {
        ui.paused = true;
        ui.notify(NIM_MODIFY, None);
        ui.control.clone()
    });
    if let Some(control) = control {
        let (ack, done) = mpsc::channel();
        if control.send(Control::Quit(ack)).is_ok() {
            let _ = done.recv_timeout(Duration::from_secs(8));
        }
    }
    with_ui(|ui| ui.notify(NIM_DELETE, None));
    unsafe { PostQuitMessage(0) };
}

/// Where the tray icon is on screen, if it is visible.
pub(crate) fn icon_anchor(hwnd: HWND) -> Option<POINT> {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    let r = unsafe { Shell_NotifyIconGetRect(&id).ok()? };
    Some(POINT { x: (r.left + r.right) / 2, y: r.top })
}

/// Show the tray menu (at the cursor, or above the icon) and run the chosen command.
pub(crate) fn show_menu(hwnd: HWND, at_icon: bool) {
    let Some(menu) = with_ui(|ui| ui.build_menu()).flatten() else { return };
    let cmd = unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        if at_icon {
            if let Some(p) = icon_anchor(hwnd) {
                pt = p;
            }
        }
        // Required so the menu closes when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        // Modal: pumps messages, so no UI borrow may be held here.
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, Some(0), hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        cmd.0 as usize
    };
    run_command(cmd);
}

pub(crate) fn run_command(id: usize) {
    if id == 0 {
        return;
    }
    match with_ui(|ui| ui.command(id)) {
        Some(Action::Quit) => quit(),
        Some(Action::OpenWindow) => open_window(),
        _ => {}
    }
}

