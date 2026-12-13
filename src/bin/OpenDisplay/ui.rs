//! The UI state (UI thread only) and what the app does with its devices.

use super::*;

/// Device rows the window has room for.
pub(crate) const MAX_ROWS: usize = 6;

/// The main window and its buttons (everything else is painted). All null
/// when it could not be created.
#[derive(Clone, Copy, Default)]
pub(crate) struct Window {
    pub(crate) hwnd: HWND,
    pub(crate) disconnect_all: HWND,
    pub(crate) connect_all: HWND,
    /// Connect / Disconnect of each device row.
    pub(crate) row_buttons: [HWND; MAX_ROWS],
    /// Display size of each connected device.
    pub(crate) size_buttons: [HWND; MAX_ROWS],
    pub(crate) extend: HWND,
    pub(crate) mirror: HWND,
    pub(crate) arrange: HWND,
    pub(crate) logs: HWND,
    pub(crate) quit: HWND,
}

pub(crate) struct Ui {
    pub(crate) hwnd: HWND,
    pub(crate) hinst: HINSTANCE,
    pub(crate) settings: Settings,
    pub(crate) control: Sender<Control>,
    /// The running sessions and their state, by key (a copy of `STATUS`).
    pub(crate) sessions: Vec<(String, TrayStatus)>,
    /// Battery saver state the running sessions were started with.
    pub(crate) saver_applied: bool,
    /// Disconnected by the user: nothing streams until Connect.
    pub(crate) paused: bool,
    pub(crate) window: Window,
    pub(crate) dpi: u32,
    pub(crate) font: HFONT,
    pub(crate) font_title: HFONT,
    pub(crate) font_small: HFONT,
    pub(crate) icon_large: HICON,
    /// What the last scan found.
    pub(crate) scan: ScanResult,
    /// The device rows of the window.
    pub(crate) rows: Vec<DeviceRow>,
    /// The last known `ip:port` of Wi-Fi receivers, by `WifiFound::to`.
    pub(crate) addresses: Vec<(String, String)>,
    /// The screen count the driver was last asked to provide: a declined
    /// administrator prompt is not repeated on its own.
    pub(crate) screens_asked: u32,
    /// The resolutions the driver was last asked to add, likewise.
    pub(crate) modes_asked: Vec<(u32, u32)>,
}

thread_local! {
    pub(crate) static UI: std::cell::RefCell<Option<Ui>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` on the UI state. Never call Win32 functions that pump messages
/// (TrackPopupMenu, MessageBox, waiting for the controller) inside `f`: the
/// window procedure re-enters and would find the state borrowed. A nested
/// call gets `None` instead of a panic.
pub(crate) fn with_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    UI.with(|u| match u.try_borrow_mut() {
        Ok(mut ui) => ui.as_mut().map(f),
        Err(_) => {
            tracing::warn!("UI state busy; event dropped");
            None
        }
    })
}

pub(crate) static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// What a menu command asks for beyond changing settings; done by the caller
/// after the UI state is released.
pub(crate) enum Action {
    None,
    OpenWindow,
    Quit,
}

impl Ui {
    /// The state of the session for `key`, if one is running.
    pub(crate) fn session(&self, key: &str) -> Option<&TrayStatus> {
        self.sessions.iter().find(|(k, _)| k == key).map(|(_, s)| s)
    }

    /// How many devices are being streamed to.
    pub(crate) fn streaming(&self) -> usize {
        self.sessions.iter().filter(|(_, s)| matches!(s, TrayStatus::Status(Status::Streaming { .. }))).count()
    }

    /// Text and icon (1 waiting, 2 active, 3 warning) for the tray and the window.
    pub(crate) fn status_text(&self) -> (String, u16) {
        let (text, icon) = self.base_status_text();
        if self.saver_applied && self.streaming() > 0 {
            (format!("{text} (battery saver)"), icon)
        } else {
            (text, icon)
        }
    }

    pub(crate) fn base_status_text(&self) -> (String, u16) {
        if self.paused {
            return ("Disconnected".into(), 1);
        }
        match self.sessions.as_slice() {
            [] => (self.waiting_text(AUTO_KEY), 1),
            [(key, status)] => self.session_text(key, status),
            all => {
                let warning = all.iter().any(|(k, s)| self.session_text(k, s).1 == 3);
                let on = self.streaming();
                let icon = if warning { 3 } else if on > 0 { 2 } else { 1 };
                (format!("{on} of {} devices connected", all.len()), icon)
            }
        }
    }

    pub(crate) fn waiting_text(&self, key: &str) -> String {
        if key != AUTO_KEY {
            return format!("Waiting for {} (open OpenDisplay on it)", self.settings.label_of(key));
        }
        match self.settings.connection {
            Connection::Usb => "Waiting for an iPad/iPhone on USB".into(),
            Connection::Wifi => "Looking for an iPad/iPhone on Wi-Fi".into(),
            Connection::Auto => "Waiting for an iPad/iPhone (open OpenDisplay on it)".into(),
        }
    }

    /// One session's state in words, and its icon.
    pub(crate) fn session_text(&self, key: &str, status: &TrayStatus) -> (String, u16) {
        let mirror_chosen = self.settings.display == DisplayMode::Mirror;
        match status {
            TrayStatus::Starting | TrayStatus::Status(Status::Searching) => (self.waiting_text(key), 1),
            TrayStatus::Status(Status::Streaming { device, usb, extended, width, height, .. }) => {
                let link = if *usb { "USB" } else { "Wi-Fi" };
                if *extended {
                    (format!("{device} over {link}: second screen {width}x{height}"), 2)
                } else {
                    let what = match (&self.settings.mirror_screen, mirror_chosen) {
                        (Some(_), true) if !self.settings.mirror_label.is_empty() => self.settings.mirror_label.clone(),
                        _ => "the main screen".into(),
                    };
                    (format!("{device} over {link}: mirroring {what}"), if mirror_chosen { 2 } else { 3 })
                }
            }
            TrayStatus::Status(Status::DeviceAsleep) => ("Device locked; reconnects when unlocked".into(), 1),
            TrayStatus::Status(Status::AppClosed) => ("OpenDisplay app closed on the device; waiting".into(), 1),
            TrayStatus::Status(Status::Stopped) => ("Stopped".into(), 1),
            TrayStatus::Error(e) => (format!("Error: {e}"), 3),
        }
    }

    pub(crate) fn icon(&self, id: u16) -> HICON {
        unsafe { LoadIconMetric(Some(self.hinst), PCWSTR(id as usize as *const u16), LIM_SMALL).unwrap_or_default() }
    }

    pub(crate) fn notify(&self, msg: NOTIFY_ICON_MESSAGE, balloon: Option<(&str, &str)>) {
        let (text, icon) = self.status_text();
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icon(icon),
            ..Default::default()
        };
        copy_into(&mut nid.szTip, &format!("OpenDisplay\n{text}"));
        if let Some((title, body)) = balloon {
            nid.uFlags |= NIF_INFO;
            nid.dwInfoFlags = NIIF_INFO;
            copy_into(&mut nid.szInfoTitle, title);
            copy_into(&mut nid.szInfo, body);
        }
        unsafe {
            let _ = Shell_NotifyIconW(msg, &nid);
            let _ = DestroyIcon(nid.hIcon);
        }
    }

    pub(crate) fn on_status(&mut self) {
        let new = STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let old = std::mem::replace(&mut self.sessions, new.clone());
        let was_streaming =
            |key: &str| old.iter().any(|(k, s)| k == key && matches!(s, TrayStatus::Status(Status::Streaming { .. })));
        let mut balloon = None;
        let mut learned = false;
        for (key, status) in &new {
            let TrayStatus::Status(Status::Streaming { device, id, usb, .. }) = status else { continue };
            if !was_streaming(key) {
                balloon = Some((format!("Connected to {device}"), self.session_text(key, status).0));
            }
            // Remember which receiver is on which cable: from then on its
            // Wi-Fi entry folds into the cabled device's row.
            if let (true, Some(id)) = (*usb, id) {
                let target = self.target_for(key).unwrap_or_default();
                if let Some(serial) = target.strip_prefix("usb:") {
                    if self.settings.install_ids.get(serial) != Some(id) {
                        self.settings.install_ids.insert(serial.to_string(), id.clone());
                        learned = true;
                    }
                }
            }
        }
        if learned {
            self.settings.save();
        }
        self.add_missing_modes();
        self.notify(NIM_MODIFY, balloon.as_ref().map(|(t, b)| (t.as_str(), b.as_str())));
        self.rebuild();
    }

    /// A device's screen runs at a size the driver's monitors do not offer
    /// (it then gets the nearest one): add it to the driver, in both
    /// orientations. An administrator prompt; `WM_CLI_DONE` restarts the
    /// sessions on the new resolutions.
    pub(crate) fn add_missing_modes(&mut self) {
        let mut modes = display::missing_modes();
        for (w, h) in modes.clone() {
            if !modes.contains(&(h, w)) {
                modes.push((h, w));
            }
        }
        if modes.is_empty() || modes == self.modes_asked || !driver::installed() || driver::has_modes(&modes) {
            return;
        }
        let list: Vec<String> = modes.iter().map(|(w, h)| format!("{w}x{h}")).collect();
        if run_cli(format!("configure-driver --modes {}", list.join(","))) {
            self.modes_asked = modes;
        }
    }

    /// The picked device shown in row `i`, if any.
    pub(crate) fn picked(&self, i: usize) -> Option<&SavedDevice> {
        self.settings.devices.iter().find(|s| row_of(&self.rows, &self.settings.install_ids, &s.to) == Some(i))
    }

    /// Where to dial a picked device now, if it can be reached the way the
    /// tray menu's Connection choice allows (see `dial_target`).
    pub(crate) fn target_for(&self, to: &str) -> Option<String> {
        dial_target(&self.rows, &self.settings.install_ids, &self.addresses, self.settings.connection, to)
    }

    /// The sessions that should be running now.
    pub(crate) fn specs(&self) -> Vec<SessionSpec> {
        if self.paused {
            return Vec::new();
        }
        self.settings.sessions(|to| self.target_for(to))
    }

    /// Tell the controller which sessions to run. When more devices extend
    /// the desktop than the driver has screens, add screens first (an
    /// administrator prompt); `WM_CLI_DONE` then starts the sessions.
    pub(crate) fn send_sessions(&mut self, restart: bool) {
        if CLI_BUSY.load(Ordering::Relaxed) {
            return;
        }
        let needed = if self.paused { 0 } else { self.settings.screens_needed().min(driver::MAX_MONITORS) };
        if needed > 1 && needed > self.screens_asked && driver::installed() && needed > driver::monitor_count() {
            self.screens_asked = needed;
            if run_cli(format!("set-monitors {needed}")) {
                return;
            }
        }
        let _ = self.control.send(Control::Set { sessions: self.specs(), restart });
    }

    /// Save the settings and bring everything in line with them.
    pub(crate) fn apply(&mut self) {
        self.settings.save();
        self.saver_applied = self.settings.saver_active();
        LOG_ON.store(self.settings.log_file, Ordering::Relaxed);
        self.rebuild();
    }

    /// Bring the rows, the picked devices, the sessions and the window in
    /// line with the settings, the last scan and the sessions' states.
    pub(crate) fn rebuild(&mut self) {
        self.rows = device_rows(&self.scan, &self.settings.install_ids, &self.settings.devices);
        // One session per physical device: a device picked twice (by its
        // cable and by its Wi-Fi name) keeps the first pick.
        let before = self.settings.devices.clone();
        let (rows, ids) = (&self.rows, &self.settings.install_ids);
        let mut seen: Vec<usize> = Vec::new();
        self.settings.devices.retain(|s| match row_of(rows, ids, &s.to) {
            Some(i) if seen.contains(&i) => false,
            Some(i) => {
                seen.push(i);
                true
            }
            None => true,
        });
        // Picked devices go by the name they have now.
        for s in &mut self.settings.devices {
            if let Some(r) = row_of(rows, ids, &s.to).map(|i| &rows[i]).filter(|r| r.usb.is_some() || r.wifi.is_some()) {
                if s.label != r.name {
                    s.label = r.name.clone();
                }
            }
        }
        // Nothing picked yet: take the first device found (cabled ones are
        // listed first).
        if !self.paused && self.settings.devices.is_empty() {
            if let Some(r) = self.rows.iter().find(|r| r.usb.is_some() || r.wifi.is_some()) {
                self.settings.devices.push(SavedDevice { to: r.key.clone(), label: r.name.clone() });
            }
        }
        if self.settings.devices != before {
            self.settings.save();
        }
        self.assign_screens();
        self.send_sessions(false);
        self.notify(NIM_MODIFY, None);
        self.update_window();
    }

    /// Give every picked device one of the driver's monitors for good.
    /// Otherwise each takes whichever is free, and two devices swap places
    /// on the desktop depending on which connects first.
    pub(crate) fn assign_screens(&mut self) {
        let mut changed = false;
        for s in self.settings.devices.clone() {
            if self.settings.screens.contains_key(&s.to) {
                continue;
            }
            // Known under another of its names (its cable, its Wi-Fi id)?
            let row = row_of(&self.rows, &self.settings.install_ids, &s.to).map(|i| self.rows[i].clone());
            let names: Vec<String> = row
                .iter()
                .flat_map(|r| [Some(r.key.clone()), r.usb.clone(), r.wifi.as_ref().map(|w| w.to.clone())])
                .flatten()
                .collect();
            let known = names.iter().find_map(|n| self.settings.screens.get(n).copied());
            let screen = known.unwrap_or_else(|| {
                // One no device has, else one no connected device has.
                let all: Vec<usize> = self.settings.screens.values().copied().collect();
                let connected: Vec<usize> =
                    self.settings.devices.iter().filter_map(|d| self.settings.screens.get(&d.to).copied()).collect();
                let max = driver::MAX_MONITORS as usize;
                (0..max).find(|n| !all.contains(n)).or_else(|| (0..max).find(|n| !connected.contains(n))).unwrap_or(0)
            });
            self.settings.screens.insert(s.to.clone(), screen);
            for n in names {
                self.settings.screens.entry(n).or_insert(screen);
            }
            changed = true;
        }
        if changed {
            self.settings.save();
        }
    }

    /// A scan finished: show what it found.
    pub(crate) fn on_devices(&mut self) {
        let Some(ScanOutcome { mut result, learned, network }) = SCAN_RESULT.lock().unwrap_or_else(|e| e.into_inner()).take()
        else {
            return;
        };
        if !network {
            // Only the cable was listed: the network is as it was.
            result.wifi = self.scan.wifi.clone();
        }
        let news = !learned.is_empty();
        for (serial, id) in learned {
            self.settings.install_ids.insert(serial, id);
        }
        if news {
            self.settings.save();
        }
        for w in &result.wifi {
            match self.addresses.iter_mut().find(|(k, _)| *k == w.to) {
                Some(known) => known.1 = w.address.clone(),
                None => self.addresses.push((w.to.clone(), w.address.clone())),
            }
        }
        if result == self.scan && !news {
            return;
        }
        self.scan = result;
        self.rebuild();
    }

    /// What the next scan should do (see `ScanRequest`).
    pub(crate) fn scan_request(&self) -> ScanRequest {
        let visible = unsafe { IsWindowVisible(self.window.hwnd).as_bool() };
        let on_cable = |s: &SavedDevice| {
            matches!(self.session(&s.to), Some(TrayStatus::Status(Status::Streaming { usb: true, .. })))
        };
        let all_on_cable = !self.paused && !self.settings.devices.is_empty() && self.settings.devices.iter().all(on_cable);
        let mut settled: Vec<String> = self.settings.install_ids.keys().cloned().collect();
        if !self.paused {
            let names = self.settings.devices.iter().flat_map(|s| self.names_of(&s.to));
            settled.extend(names.filter_map(|n| n.strip_prefix("usb:").map(str::to_owned)));
        }
        ScanRequest {
            network: visible || !all_on_cable,
            // The automatic session may be on any cabled device.
            ask: self.session(AUTO_KEY).is_none(),
            settled,
        }
    }

    /// Every name the device of a picked entry goes by: what it was picked
    /// as, its cable, its Wi-Fi id.
    pub(crate) fn names_of(&self, to: &str) -> Vec<String> {
        let mut names = vec![to.to_string()];
        if let Some(r) = row_of(&self.rows, &self.settings.install_ids, to).map(|i| &self.rows[i]) {
            for n in [Some(r.key.clone()), r.usb.clone(), r.wifi.as_ref().map(|w| w.to.clone())].into_iter().flatten() {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        names
    }

    /// The display size picked for the device in row `i`.
    pub(crate) fn display_size(&self, i: usize) -> DisplaySize {
        let Some(saved) = self.picked(i) else { return DisplaySize::Default };
        self.names_of(&saved.to).iter().find_map(|n| self.settings.sizes.get(n).copied()).unwrap_or_default()
    }

    pub(crate) fn set_size(&mut self, i: usize, size: DisplaySize) {
        let Some(to) = self.picked(i).map(|s| s.to.clone()) else { return };
        for n in self.names_of(&to) {
            if size == DisplaySize::Default {
                self.settings.sizes.remove(&n);
            } else {
                self.settings.sizes.insert(n, size);
            }
        }
        self.apply();
    }

    /// What a display size gives on the device in row `i` while it is
    /// streaming: (Windows scaling in percent, desktop it looks like).
    pub(crate) fn size_outcome(&self, i: usize, size: DisplaySize) -> Option<(u32, (u32, u32))> {
        let saved = self.picked(i)?;
        let Some(TrayStatus::Status(Status::Streaming { extended: true, sizes, .. })) = self.session(&saved.to) else {
            return None;
        };
        let (_, percent, (width, height)) = sizes.iter().find(|(s, ..)| *s == size)?;
        let percent = display::scaling_step(*percent);
        Some((percent, (width * 100 / percent, height * 100 / percent)))
    }

    /// The button of row `i`: disconnect a connected device, else connect it.
    pub(crate) fn toggle_row(&mut self, i: usize) {
        let Some(row) = self.rows.get(i).cloned() else { return };
        if !self.paused && self.picked(i).is_some() {
            let (rows, ids) = (&self.rows, &self.settings.install_ids);
            self.settings.devices.retain(|s| row_of(rows, ids, &s.to) != Some(i));
            // With nothing picked the first device found would be taken again.
            self.paused = self.settings.devices.is_empty();
        } else {
            if self.paused {
                self.settings.devices.clear();
                self.paused = false;
            }
            self.settings.devices.push(SavedDevice { to: row.key, label: row.name });
            self.screens_asked = 0;
        }
        self.apply();
    }

    /// Connect to every device found, each as its own screen.
    pub(crate) fn connect_all(&mut self) {
        self.settings.devices = self
            .rows
            .iter()
            .take(MAX_ROWS)
            .filter(|r| r.usb.is_some() || r.wifi.is_some())
            .map(|r| SavedDevice { to: r.key.clone(), label: r.name.clone() })
            .collect();
        self.paused = false;
        self.screens_asked = 0;
        self.apply();
    }

    pub(crate) fn disconnect_all(&mut self) {
        self.settings.devices.clear();
        self.paused = true;
        self.apply();
    }

    pub(crate) fn set_mode(&mut self, mode: DisplayMode) {
        if self.settings.display != mode {
            self.settings.display = mode;
            self.apply();
        } else {
            self.update_window();
        }
    }

}
