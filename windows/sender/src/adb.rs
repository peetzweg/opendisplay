//! USB to an Android receiver through ADB. The Android app listens on TCP
//! 9000 like on Wi-Fi; `adb forward tcp:<local> tcp:9000` carries that port
//! over the cable (the sender dials the receiver, so `forward`, not
//! `reverse`; see Android/README.md upstream). UDP cannot cross a forward, so
//! these sessions run as USB sessions: cursor on TCP only (§6.3).
//!
//! Needs `adb.exe` (Android SDK Platform-Tools) and USB debugging enabled on
//! the device. Without either, this module reports no devices and the other
//! transports carry on as before.

use std::io::ErrorKind;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use opendisplay_proto::DEFAULT_PORT;

/// `adb.exe` (a console program), without flashing a window when the tray
/// app, which has none, runs it.
fn command(exe: &Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// How long a forwarded connection may stay silent before we decide no
/// receiver is listening behind it. `hello` is the receiver's first message
/// on every connection (§6.1), and it arrives within milliseconds.
const HELLO_WAIT: Duration = Duration::from_secs(2);

/// After a failed USB attempt, skip ADB for this long: the dial loop retries
/// every second, and each attempt starts several `adb.exe` processes.
const RETRY_AFTER: Duration = Duration::from_secs(3);

/// The ADB server's port; it runs as a background process shared by every
/// ADB client on the PC.
const SERVER: ([u8; 4], u16) = ([127, 0, 0, 1], 5037);

/// Whether our first `adb` call started the ADB server (none was running).
static STARTED_SERVER: AtomicBool = AtomicBool::new(false);
static CHECKED_SERVER: OnceLock<()> = OnceLock::new();
static LAST_FAILURE: Mutex<Option<(Instant, String)>> = Mutex::new(None);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbDevice {
    pub serial: String,
    /// `model:` from `adb devices -l`, with underscores as spaces.
    pub model: Option<String>,
}

impl AdbDevice {
    pub fn label(&self) -> String {
        match &self.model {
            Some(m) => format!("{m} ({})", self.serial),
            None => self.serial.clone(),
        }
    }
}

/// `adb.exe`, looked up once. An adb the user already has (PATH, Android
/// SDK, winget) comes first: two different adb versions on one PC keep
/// killing each other's server. The copy bundled next to this executable is
/// the fallback.
pub fn adb_path() -> Option<&'static Path> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(find_adb).as_deref()
}

fn find_adb() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join("adb.exe")));
    }
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(sdk) = std::env::var_os(var) {
            candidates.push(PathBuf::from(sdk).join("platform-tools").join("adb.exe"));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        candidates.push(local.join(r"Android\Sdk\platform-tools\adb.exe"));
        // winget's command alias, then the package folder itself.
        candidates.push(local.join(r"Microsoft\WinGet\Links\adb.exe"));
        if let Ok(entries) = std::fs::read_dir(local.join(r"Microsoft\WinGet\Packages")) {
            for e in entries.flatten() {
                if e.file_name()
                    .to_string_lossy()
                    .starts_with("Google.PlatformTools")
                {
                    candidates.push(e.path().join(r"platform-tools\adb.exe"));
                }
            }
        }
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        candidates.push(dir.join("adb").join("adb.exe"));
        candidates.push(dir.join("platform-tools").join("adb.exe"));
    }
    let found = candidates.into_iter().find(|p| p.is_file());
    match &found {
        Some(p) => tracing::debug!("adb: {}", p.display()),
        None => tracing::debug!(
            "adb: not found (install Android SDK Platform-Tools for USB to Android)"
        ),
    }
    found
}

fn server_running() -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(SERVER), Duration::from_millis(300)).is_ok()
}

fn adb(args: &[&str]) -> Result<String> {
    let exe = adb_path().context("adb.exe not found")?;
    CHECKED_SERVER.get_or_init(|| STARTED_SERVER.store(!server_running(), Ordering::Relaxed));
    let out = command(exe)
        .args(args)
        .output()
        .with_context(|| format!("running {}", exe.display()))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("adb {}: {}", args.join(" "), stderr.trim());
    }
    Ok(stdout)
}

/// Devices that are attached by USB and authorized. Devices waiting for the
/// "Allow USB debugging?" prompt (`unauthorized`) are logged, not returned;
/// so are network transports (see `on_the_cable`).
pub fn list_devices() -> Result<Vec<AdbDevice>> {
    if adb_path().is_none() {
        return Ok(Vec::new());
    }
    Ok(parse_devices(&adb(&["devices", "-l"])?))
}

fn parse_devices(out: &str) -> Vec<AdbDevice> {
    let mut devices = Vec::new();
    for line in out
        .lines()
        .skip_while(|l| !l.starts_with("List of devices"))
        .skip(1)
    {
        let mut fields = line.split_whitespace();
        let (Some(serial), Some(state)) = (fields.next(), fields.next()) else {
            continue;
        };
        if !on_the_cable(serial) {
            tracing::debug!("Android device {serial}: not on a USB cable; skipped");
            continue;
        }
        match state {
            "device" => {}
            "unauthorized" => {
                tracing::warn!("Android device {serial}: allow USB debugging on the device");
                continue;
            }
            other => {
                tracing::debug!("Android device {serial}: {other}");
                continue;
            }
        }
        let model = fields
            .find_map(|f| f.strip_prefix("model:"))
            .map(|m| m.replace('_', " "));
        devices.push(AdbDevice {
            serial: serial.to_string(),
            model,
        });
    }
    devices
}

/// Whether an ADB transport is a device on a USB cable, judged by its
/// serial: `adb connect` transports are `host:port`, wireless debugging
/// ones mDNS service names, emulators `emulator-<port>`. (`adb devices -l`
/// prints no `usb:` path on Windows, so that cannot tell.) Only a cable
/// gets the cable's trust, priority and bitrate.
fn on_the_cable(serial: &str) -> bool {
    !(serial.contains(':') || serial.contains("._tcp") || serial.starts_with("emulator-"))
}

/// The local port forwarded to the receiver's port on `serial`, reusing a
/// forward that already exists so reconnects do not pile them up.
fn forward(serial: &str) -> Result<u16> {
    let remote = format!("tcp:{DEFAULT_PORT}");
    if let Ok(list) = adb(&["forward", "--list"])
        && let Some(port) = parse_forward_list(&list, serial, &remote)
    {
        return Ok(port);
    }
    let out = adb(&["-s", serial, "forward", "tcp:0", &remote])?;
    out.trim()
        .parse()
        .with_context(|| format!("adb forward printed {:?}, not a port", out.trim()))
}

/// `adb forward --list` lines: `<serial> tcp:<local> <remote>`.
fn parse_forward_list(list: &str, serial: &str, remote: &str) -> Option<u16> {
    list.lines().find_map(|l| {
        let mut f = l.split_whitespace();
        let (s, local, r) = (f.next()?, f.next()?, f.next()?);
        if s == serial && r == remote {
            local.strip_prefix("tcp:")?.parse().ok()
        } else {
            None
        }
    })
}

/// Stop the ADB server when this process started it, so quitting leaves no
/// `adb.exe` running (and the installer can replace the bundled copy). A
/// server someone else started (Android Studio, scrcpy) is left alone.
pub fn shutdown() {
    if STARTED_SERVER.swap(false, Ordering::Relaxed) && adb_path().is_some() {
        match adb(&["kill-server"]) {
            Ok(_) => tracing::debug!("adb: stopped the ADB server this app started"),
            Err(e) => tracing::debug!("adb: {e:#}"),
        }
    }
}

/// Dial the receiver on `serial` (or the first Android device that answers).
/// Succeeds only once the receiver's first bytes arrive: a forward accepts
/// the connection even when the app is closed, then drops it.
pub fn connect(serial: Option<&str>) -> Result<TcpStream> {
    let mut last = LAST_FAILURE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, why)) = last.as_ref()
        && at.elapsed() < RETRY_AFTER
    {
        bail!("{why}");
    }
    let r = connect_now(serial);
    *last = match &r {
        Ok(_) => None,
        Err(e) => Some((Instant::now(), format!("{e:#}"))),
    };
    r
}

fn connect_now(serial: Option<&str>) -> Result<TcpStream> {
    let devices = list_devices()?;
    let candidates: Vec<&AdbDevice> = match serial {
        Some(s) => devices.iter().filter(|d| d.serial == s).collect(),
        None => devices.iter().collect(),
    };
    if candidates.is_empty() {
        match serial {
            Some(s) => {
                bail!("Android device {s} is not attached over USB (or USB debugging is off)")
            }
            None => bail!("no Android device attached over USB with USB debugging on"),
        }
    }
    let mut last = None;
    for d in candidates {
        match connect_one(d) {
            Ok(s) => return Ok(s),
            Err(e) => {
                tracing::debug!("{}: {e:#}", d.label());
                last = Some(e);
            }
        }
    }
    Err(last.expect("at least one candidate"))
}

fn connect_one(d: &AdbDevice) -> Result<TcpStream> {
    let port = forward(&d.serial)?;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
        .with_context(|| format!("connecting to the forward on {addr}"))?;
    stream.set_read_timeout(Some(HELLO_WAIT))?;
    let mut probe = [0u8; 1];
    let r = stream.peek(&mut probe);
    stream.set_read_timeout(None)?;
    match r {
        Ok(n) if n > 0 => Ok(stream),
        Ok(_) => bail!("OpenDisplay is not open on {}", d.label()),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            bail!("no answer from OpenDisplay on {}", d.label())
        }
        Err(e) => Err(e).with_context(|| format!("reading from {}", d.label())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_devices() {
        let out = "* daemon started successfully\nList of devices attached\n\
            HA1WCWY2               device product:LAVIETab102K1 model:LAVIE_Tab_102K1 device:LAVIETab102K1 transport_id:1\n\
            R58N123                unauthorized usb:1-1 transport_id:2\n\
            emulator-5554          offline\n\
            0123456789ABCDEF       device usb:1-2 transport_id:3\n\
            192.168.1.40:5555      device product:x model:Tab transport_id:4\n\
            adb-R58N123-AbCdEf._adb-tls-connect._tcp device product:y transport_id:5\n\
            emulator-5556          device product:sdk transport_id:6\n\
            [fe80::1%eth0]:5555    device transport_id:7\n\n";
        assert_eq!(
            parse_devices(out),
            vec![
                AdbDevice {
                    serial: "HA1WCWY2".into(),
                    model: Some("LAVIE Tab 102K1".into())
                },
                AdbDevice {
                    serial: "0123456789ABCDEF".into(),
                    model: None
                },
            ]
        );
        assert!(parse_devices("List of devices attached\n\n").is_empty());
    }

    #[test]
    fn reuses_existing_forward() {
        let list =
            "HA1WCWY2 tcp:9100 tcp:9000\nHA1WCWY2 tcp:5555 tcp:8080\nOTHER tcp:9200 tcp:9000\n";
        assert_eq!(parse_forward_list(list, "HA1WCWY2", "tcp:9000"), Some(9100));
        assert_eq!(parse_forward_list(list, "OTHER", "tcp:9000"), Some(9200));
        assert_eq!(parse_forward_list(list, "NOPE", "tcp:9000"), None);
        assert_eq!(parse_forward_list("", "HA1WCWY2", "tcp:9000"), None);
    }
}
