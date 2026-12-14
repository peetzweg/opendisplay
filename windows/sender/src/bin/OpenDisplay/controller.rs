//! The sender sessions, run on a controller thread: one per connected device.

use super::*;

pub(crate) enum Control {
    /// Run exactly these sessions: stop the others, start the missing ones,
    /// and leave unchanged ones alone unless `restart` is set (the driver
    /// was installed or changed under them).
    Set { sessions: Vec<SessionSpec>, restart: bool },
    Quit(Sender<()>),
}

#[derive(Clone, PartialEq)]
pub(crate) enum TrayStatus {
    Starting,
    Status(Status),
    Error(String),
}

/// The state of each running session, by `SessionSpec::key`, in start order.
pub(crate) static STATUS: Mutex<Vec<(String, TrayStatus)>> = Mutex::new(Vec::new());
pub(crate) static HWND_TRAY: AtomicIsize = AtomicIsize::new(0);

/// Record a session's state (`None`: it is gone) and tell the UI.
pub(crate) fn post_status(key: &str, s: Option<TrayStatus>) {
    {
        let mut all = STATUS.lock().unwrap_or_else(|e| e.into_inner());
        let at = all.iter().position(|(k, _)| k == key);
        match (at, s) {
            (Some(i), Some(s)) => all[i].1 = s,
            (None, Some(s)) => all.push((key.to_string(), s)),
            (Some(i), None) => {
                all.remove(i);
            }
            (None, None) => {}
        }
    }
    let h = HWND_TRAY.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), WM_STATUS, WPARAM(0), LPARAM(0));
        }
    }
}

pub(crate) struct Running {
    pub(crate) key: String,
    pub(crate) signature: String,
    pub(crate) stop: Arc<AtomicBool>,
    pub(crate) handle: JoinHandle<()>,
}

/// Stop sessions: signal all of them first, so they wind down together.
pub(crate) fn stop_sessions(sessions: Vec<Running>) {
    for r in &sessions {
        r.stop.store(true, Ordering::Relaxed);
    }
    for r in sessions {
        let _ = r.handle.join();
        post_status(&r.key, None);
    }
}

pub(crate) fn start_session(spec: SessionSpec) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let (s, key, config) = (stop.clone(), spec.key.clone(), spec.config);
    post_status(&key, Some(TrayStatus::Starting));
    let handle = std::thread::spawn(move || {
        let k = key.clone();
        let status: opendisplay_win::session::StatusFn =
            Arc::new(move |st: Status| post_status(&k, Some(TrayStatus::Status(st))));
        if let Err(e) = app::run(&config, s, Some(status)) {
            tracing::error!("{e:#}");
            post_status(&key, Some(TrayStatus::Error(format!("{e:#}"))));
        }
    });
    Running { key: spec.key, signature: spec.signature, stop, handle }
}

pub(crate) fn controller(rx: Receiver<Control>) {
    let mut running: Vec<Running> = Vec::new();
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Control::Set { sessions, restart } => {
                let keep = |r: &Running| !restart && sessions.iter().any(|s| s.key == r.key && s.signature == r.signature);
                let (kept, gone): (Vec<_>, Vec<_>) = running.into_iter().partition(keep);
                stop_sessions(gone);
                running = kept;
                for spec in sessions {
                    if !running.iter().any(|r| r.key == spec.key) {
                        running.push(start_session(spec));
                    }
                }
            }
            Control::Quit(ack) => {
                stop_sessions(running);
                let _ = ack.send(());
                return;
            }
        }
    }
}

