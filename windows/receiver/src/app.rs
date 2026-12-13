//! The od-receiver tray app: config, logging, Bonjour, the session owner and the video worker.

use od_windows_receiver::config::Config;
use od_windows_receiver::monitor::{self, MonitorInfo};
use od_windows_receiver::{logfile, net, owner, path, video, window};
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::{env, io};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::PCWSTR;

pub fn main() {
    // Before anything else: a second start would replace the running one's log and cover its
    // picture with a window of its own.
    let started = single_instance().and_then(|instance| {
        init_log();
        run().map(|stopped| (instance, stopped))
    });
    match started {
        Ok((_, None)) => {}
        // Video failed for good: gone from the tray and free to start again before the reason
        // is read.
        Ok((instance, Some(why))) => {
            // SAFETY: our own mutex handle, closed once.
            let _ = unsafe { CloseHandle(instance) };
            window::error_box(&format!(
                "od-receiver stopped because it cannot show video any more:\n\n{why}\n\nStart it again."
            ));
            std::process::exit(1);
        }
        Err(e) => {
            log::error!("{e}");
            window::error_box(&format!("od-receiver could not start:\n\n{e}"));
            std::process::exit(1);
        }
    }
}

/// One receiver per data folder (its log and id). A second start with the same folder would
/// replace the running one's log and cover its picture; an instance started with its own
/// `LOCALAPPDATA` (a second monitor) runs alongside. The mutex stays held until the process
/// exits, or until the returned handle is closed.
fn single_instance() -> Result<HANDLE, Box<dyn Error>> {
    let dir = data_dir()?;
    // Paths are case-insensitive, and a mutex name takes no backslash after its namespace.
    let key = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
    let key = key.display().to_string().to_lowercase().replace('\\', "/");
    let name = format!("Local\\od-receiver:{key}");
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: a named mutex with default security; `name` is NUL-terminated and outlives the
    // call. GetLastError is read right after the call that set it.
    unsafe {
        let mutex = CreateMutexW(None, false, PCWSTR(name.as_ptr()))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Err(format!(
                "od-receiver is already running with {} (see its tray icon).",
                dir.display()
            )
            .into());
        }
        Ok(mutex)
    }
}

/// `%LOCALAPPDATA%\od-receiver`, created if missing.
fn data_dir() -> io::Result<PathBuf> {
    let dir = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into()))
        .join("od-receiver");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Release builds log to `%LOCALAPPDATA%\od-receiver\od-receiver.log`, started afresh on each
/// start with the previous one kept as `od-receiver.old.log`, and capped ([`logfile`]).
fn init_log() {
    let mut b = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    if !cfg!(debug_assertions)
        && let Ok(f) = data_dir().and_then(|d| logfile::open(&d.join("od-receiver.log")))
    {
        b.target(env_logger::Target::Pipe(Box::new(f)));
    }
    b.init();
}

/// Runs until the user quits (None) or video fails for good (the reason).
fn run() -> Result<Option<String>, Box<dyn Error>> {
    log::info!("{}", od_windows_receiver::NAME_VERSION);
    monitor::enable_dpi_awareness();
    let path = Config::path();
    let cfg = Config::load(&path)?;
    log::info!("config {}: {cfg:?}", path.display());
    for (i, m) in monitor::all()?.iter().enumerate() {
        log::info!(
            "monitor {i}: {} {}x{} at ({}, {}) {} Hz{}",
            m.name(),
            m.width,
            m.height,
            m.left,
            m.top,
            m.refresh_hz,
            if m.primary { " primary" } else { "" }
        );
    }
    monitor::select(cfg.monitor.clone());
    let id = load_or_create_id()?;
    let name = cfg
        .name
        .clone()
        .unwrap_or_else(|| env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into()));
    let shared = Arc::new(owner::Shared::default());
    let (cmd, cmds) = owner::channel();
    let (work, work_rx) = mpsc::channel();
    // Returns once video works: nothing is advertised or accepted before that.
    let ui = video::spawn(
        name.clone(),
        cfg.decoder.clone(),
        cmd,
        shared.clone(),
        work_rx,
    )?;
    let max = (cfg.max_encode_wide, cfg.max_encode_high);
    let advert = net::Advert::new(&name, &id, cfg.port)?;
    let hooks = owner::Hooks {
        hello: Box::new({
            let (id, shared) = (id.clone(), shared.clone());
            move || {
                let software = shared.software_decode.load(Ordering::Acquire);
                hello(&id, path::ceiling(software, max))
            }
        }),
        alert: Box::new(window::alert),
        advertise: Box::new(move |on| advert.set(on)),
    };
    // Known once the window registered for lock notifications, so no change is missed; an
    // unknown state counts as locked until the window learns it.
    let locked = ui.locked_at_start;
    let config = owner::Config {
        port: cfg.port,
        cursor_udp: true,
        locked,
    };
    log::info!(
        "TCP {} as {name:?}, id {id}, display {:?}{}",
        cfg.port,
        monitor::current().map(|m| m.name()),
        if locked {
            ", session locked (or not known yet)"
        } else {
            ""
        }
    );
    let stopped = owner::spawn(config, hooks, cmds, shared, work)?.join();
    if stopped.is_some() {
        ui.close();
    }
    Ok(stopped)
}

/// The current `hello`; the session owner fills in `cursorPort`.
fn hello(id: &str, max_encode: (u32, u32)) -> opendisplay_proto::control::Hello {
    let m = monitor::current().unwrap_or_else(|e| {
        log::warn!("monitor query failed ({e}); announcing 1920x1080@60");
        MonitorInfo::FALLBACK
    });
    net::hello(
        id,
        (m.width, m.height, m.scale),
        m.refresh_hz,
        max_encode,
        0,
    )
}

/// Stable per-install UUID, shared by the TXT record and hello (§2.1).
fn load_or_create_id() -> io::Result<String> {
    let path = data_dir()?.join("id");
    if let Ok(s) = fs::read_to_string(&path)
        && uuid::Uuid::parse_str(s.trim()).is_ok()
    {
        return Ok(s.trim().into());
    }
    let id = uuid::Uuid::new_v4().to_string();
    fs::write(&path, &id)?;
    Ok(id)
}
