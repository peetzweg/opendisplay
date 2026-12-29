//! USB to an Android receiver through ADB. The Android app listens on TCP
//! 9000 like on Wi-Fi; `adb forward tcp:<local> tcp:9000` carries that port
//! over the cable (the sender dials the receiver, so `forward`, not
//! `reverse`; see Android/README.md upstream). UDP cannot cross a forward, so
//! these sessions run as USB sessions: cursor on TCP only (§6.3).
//!
//! Needs `adb.exe` (Android SDK Platform-Tools) and USB debugging enabled on
//! the device. Without either, this module reports no devices and the other
//! transports carry on as before.

use std::io::{ErrorKind, Read};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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

/// The longest an `adb` command may run (a wedged server or device would
/// otherwise hold the dial loop forever).
const ADB_TIMEOUT: Duration = Duration::from_secs(10);

/// Forwards this process created, `(serial, local port)`: the only ones it
/// removes again. The ADB server is shared with other tools and left running.
static CREATED: Mutex<Vec<(String, u16)>> = Mutex::new(Vec::new());
/// The last failed attempt for each device asked for (`""`: any device),
/// so one device with the app closed does not hold up another.
static FAILURES: Mutex<Failures> = Mutex::new(Failures(Vec::new()));

/// Failed attempts by the device asked for: when, and why.
struct Failures(Vec<(String, Instant, String)>);

impl Failures {
    /// Why `key` failed less than `RETRY_AFTER` before `now`.
    fn recent(&self, key: &str, now: Instant) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, at, _)| k == key && now.saturating_duration_since(*at) < RETRY_AFTER)
            .map(|(_, _, why)| why.as_str())
    }

    /// The outcome of an attempt for `key` at `now`: `None` succeeded.
    fn record(&mut self, key: &str, now: Instant, failed: Option<String>) {
        self.0.retain(|(k, _, _)| k != key);
        if let Some(why) = failed {
            self.0.push((key.to_string(), now, why));
        }
    }
}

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

fn adb(args: &[&str]) -> Result<String> {
    let exe = adb_path().context("adb.exe not found")?;
    let mut cmd = command(exe);
    cmd.args(args);
    let (ok, stdout, stderr) =
        run_bounded(cmd, ADB_TIMEOUT).with_context(|| format!("adb {}", args.join(" ")))?;
    if !ok {
        bail!("adb {}: {}", args.join(" "), stderr.trim());
    }
    Ok(stdout)
}

/// Run `cmd` for at most `limit`, killing it after that: (success, stdout,
/// stderr).
fn run_bounded(mut cmd: Command, limit: Duration) -> Result<(bool, String, String)> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting it")?;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_string(&mut s);
            }
            s
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as _));
    let err = read(child.stderr.take().map(|p| Box::new(p) as _));
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("no answer within {limit:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    Ok((status.success(), stdout, stderr))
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
    let port: u16 = out
        .trim()
        .parse()
        .with_context(|| format!("adb forward printed {:?}, not a port", out.trim()))?;
    CREATED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((serial.to_string(), port));
    Ok(port)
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

/// The forwards in `created` to remove: those to `serial`, or all of them.
fn take_created(created: &mut Vec<(String, u16)>, serial: Option<&str>) -> Vec<(String, u16)> {
    let (gone, kept) = std::mem::take(created)
        .into_iter()
        .partition(|(s, _)| serial.is_none_or(|want| s == want));
    *created = kept;
    gone
}

/// Remove the forwards this process created, to `serial` (a run that ends
/// leaves another device's run its forward) or to every device. The ADB
/// server stays: other tools (Android Studio, scrcpy) may be using it,
/// whoever started it.
pub fn shutdown(serial: Option<&str>) {
    let created = take_created(
        &mut CREATED.lock().unwrap_or_else(|e| e.into_inner()),
        serial,
    );
    for (serial, port) in created {
        if let Err(e) = adb(&["-s", &serial, "forward", "--remove", &format!("tcp:{port}")]) {
            tracing::debug!("adb: {e:#}");
        }
    }
}

/// Dial the receiver on `serial` (or the first Android device that answers).
/// Succeeds only once the receiver's first bytes arrive: a forward accepts
/// the connection even when the app is closed, then drops it.
/// The forwarded socket and the device's serial.
pub fn connect(serial: Option<&str>) -> Result<(TcpStream, String)> {
    let key = serial.unwrap_or_default();
    // Not held while dialing: another device's run dials meanwhile.
    let failures = || FAILURES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(why) = failures().recent(key, Instant::now()) {
        bail!("{why}");
    }
    let r = connect_now(serial);
    let failed = r.as_ref().err().map(|e| format!("{e:#}"));
    failures().record(key, Instant::now(), failed);
    r
}

fn connect_now(serial: Option<&str>) -> Result<(TcpStream, String)> {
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
            Ok(s) => return Ok((s, d.serial.clone())),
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

    #[cfg(unix)]
    #[test]
    fn a_hung_adb_is_killed() {
        let mut sleep = std::process::Command::new("sleep");
        sleep.arg("5");
        let begin = std::time::Instant::now();
        assert!(super::run_bounded(sleep, std::time::Duration::from_millis(200)).is_err());
        assert!(begin.elapsed() < std::time::Duration::from_secs(2));
        let echo = std::process::Command::new("echo");
        let (ok, out, _) = super::run_bounded(echo, std::time::Duration::from_secs(2)).unwrap();
        assert!(ok && out == "\n");
    }

    #[test]
    fn one_device_failing_does_not_hold_up_another() {
        let mut f = Failures(Vec::new());
        let t0 = Instant::now();
        f.record("A", t0, Some("OpenDisplay is not open on A".into()));
        assert_eq!(f.recent("A", t0), Some("OpenDisplay is not open on A"));
        assert_eq!(f.recent("B", t0), None, "another device dials at once");
        assert_eq!(f.recent("", t0), None);
        assert_eq!(f.recent("A", t0 + RETRY_AFTER), None, "and A again later");
        f.record("B", t0, Some("no answer".into()));
        f.record("A", t0, None);
        assert_eq!(f.recent("A", t0), None, "a success clears it");
        assert_eq!(f.recent("B", t0), Some("no answer"));
    }

    #[test]
    fn a_run_that_ends_removes_only_its_own_forward() {
        let mut created = vec![("A".to_string(), 9100), ("B".to_string(), 9200)];
        assert_eq!(take_created(&mut created, Some("A")), [("A".into(), 9100)]);
        assert_eq!(created, [("B".to_string(), 9200)]);
        assert!(take_created(&mut created, Some("C")).is_empty());
        assert_eq!(take_created(&mut created, None), [("B".into(), 9200)]);
        assert!(created.is_empty());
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
