//! USB transport for iPhones and iPads through usbmuxd (PROTOCOL.md §2.2).
//!
//! usbmuxd lists the attached devices and, on `Connect`, turns its socket
//! into a transparent byte pipe to a TCP port on the device. Like the Mac
//! sender (`Mac/Usbmux.swift`), only devices on a cable count
//! (`ConnectionType` "USB"; usbmuxd also lists Wi-Fi-paired ones), and a
//! device is named by its UDID, which survives a replug, unlike usbmuxd's
//! `DeviceID`.
//!
//! udev starts usbmuxd when an Apple device is plugged in, and usbmuxd exits
//! after the last one is unplugged, usually leaving its socket file behind.
//! A missing socket or a refused connection therefore means "no device on a
//! cable", not "usbmuxd is not installed".

use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use plist::{Dictionary, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;
use tracing::{debug, warn};

/// Where libimobiledevice's usbmuxd (and macOS's) listens.
pub const SOCKET: &str = "/var/run/usbmuxd";
/// usbmuxd replies larger than this are refused (as on the Mac sender).
const MAX_MESSAGE: usize = 1 << 20;
/// usbmuxd answers at once; one that stays silent is wedged.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// lockdownd on the device: answers `DeviceName` without pairing.
const LOCKDOWN_PORT: u16 = 62078;
/// usbmuxd's plist message type (version 1 framing).
const PLIST_MESSAGE: u32 = 8;
/// How often a wait for a device asks usbmuxd. `Listen` would push attaches,
/// but there is no usbmuxd to listen to until a device is plugged in.
const POLL: Duration = Duration::from_millis(500);
/// How long a pinned device may be missing from usbmuxd's list before
/// another takes over: after a resume, a usbmuxd restart or a reseated
/// cable, devices come back one by one, so another may be listed first.
const PIN_GRACE: Duration = Duration::from_secs(10);
/// Where a usbmuxd binary is looked for besides `PATH`.
const BIN_DIRS: [&str; 4] = ["/usr/sbin", "/usr/bin", "/sbin", "/usr/local/sbin"];

/// An iPhone or iPad on a USB cable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbDevice {
    /// usbmuxd's handle for this attachment; changes on every replug.
    pub device_id: u64,
    /// The device's UDID: stable, and what `--to usb:<UDID>` names.
    pub udid: String,
}

/// Which device `--to usb[:<UDID>]` asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Whichever device on a cable accepts first.
    Any,
    Udid(String),
    /// The device an `Any` run chose ([`Target::pin`]): preferred while
    /// usbmuxd lists it, any device once it has been missing from the list
    /// (since the `Instant`) for [`PIN_GRACE`].
    Pinned(String, Option<Instant>),
}

impl Target {
    /// `usb` or `usb:<UDID>` (case-insensitive prefix; `usb:` alone is
    /// `usb`); anything else is not a USB target. A UDID never contains `/`:
    /// one there is a `-` that systemd's `%I` unescaped
    /// (`od-sender@usb:<UDID>.service` without `systemd-escape`).
    pub fn parse(to: &str) -> Option<Self> {
        let lower = to.to_ascii_lowercase();
        if lower == "usb" {
            return Some(Target::Any);
        }
        lower.strip_prefix("usb:").map(|_| match to[4..].trim() {
            "" => Target::Any,
            u => Target::Udid(u.replace('/', "-")),
        })
    }

    /// Prefer `dev` from now on: after a session with it, redials go to the
    /// same device instead of whichever accepts first, until it leaves the
    /// cable and another one connects. True when this changed the target; a
    /// UDID the user named is never changed.
    pub fn pin(&mut self, dev: &UsbDevice) -> bool {
        match self {
            Target::Udid(_) => false,
            Target::Pinned(u, _) if u.eq_ignore_ascii_case(&dev.udid) => false,
            _ => {
                *self = Target::Pinned(dev.udid.clone(), None);
                true
            }
        }
    }

    fn wants(&self, d: &UsbDevice) -> bool {
        match self {
            Target::Any => true,
            Target::Udid(u) | Target::Pinned(u, _) => d.udid.eq_ignore_ascii_case(u),
        }
    }
}

/// No device `target` names is on a cable (exit code 3, like a receiver
/// that discovery did not find).
#[derive(Debug)]
pub struct NoDevice {
    pub target: Target,
    /// UDIDs of the devices that are on a cable.
    pub attached: Vec<String>,
    pub timeout: Option<Duration>,
    /// Whether usbmuxd answered, or a usbmuxd binary exists here
    /// ([`usbmuxd_installed`]).
    pub installed: bool,
}

impl NoDevice {
    fn new(
        target: &Target,
        attached: &[UsbDevice],
        running: bool,
        timeout: Option<Duration>,
    ) -> Self {
        Self {
            target: target.clone(),
            attached: attached.iter().map(|d| d.udid.clone()).collect(),
            timeout,
            // A usbmuxd that answered is installed, wherever it lives (a
            // NixOS store path, /opt).
            installed: running || usbmuxd_installed(),
        }
    }
}

impl std::fmt::Display for NoDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let within = self
            .timeout
            .map(|t| format!(" within {t:?}"))
            .unwrap_or_default();
        match &self.target {
            Target::Any => write!(
                f,
                "no iPhone or iPad on a USB cable{within}: plug one in with a data cable, unlock it and trust this computer"
            )?,
            Target::Udid(u) | Target::Pinned(u, _) if self.attached.is_empty() => write!(
                f,
                "no device with UDID {u} on a USB cable{within} (none attached)"
            )?,
            Target::Udid(u) | Target::Pinned(u, _) => write!(
                f,
                "no device with UDID {u} on a USB cable{within} (attached: {})",
                self.attached.join(", ")
            )?,
        }
        if !self.installed {
            write!(f, "; {}", not_found())?;
        }
        Ok(())
    }
}

impl std::error::Error for NoDevice {}

/// Whether a usbmuxd binary is on `PATH` or in the usual system directories
/// (the service's `/usr/sbin` is often not on a user's `PATH`).
pub fn usbmuxd_installed() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(BIN_DIRS.map(Into::into))
        .any(|d| d.join("usbmuxd").is_file())
}

/// What [`usbmuxd_installed`] false means, without claiming more than it
/// checked (NixOS keeps usbmuxd elsewhere).
fn not_found() -> String {
    format!(
        "usbmuxd not found on PATH or in {} (install usbmuxd / libimobiledevice)",
        BIN_DIRS.join(", ")
    )
}

/// Whether `e` is the socket refusing us (its mode), not usbmuxd's absence:
/// waiting will not fix it.
fn denied(e: &anyhow::Error) -> bool {
    e.root_cause()
        .downcast_ref::<std::io::Error>()
        .is_some_and(|io| io.kind() == ErrorKind::PermissionDenied)
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::Any => write!(f, "usb"),
            Target::Udid(u) | Target::Pinned(u, _) => write!(f, "usb:{u}"),
        }
    }
}

fn request(kind: &str) -> Dictionary {
    let mut d = Dictionary::new();
    d.insert("MessageType".into(), kind.into());
    d.insert("ProgName".into(), "od-sender".into());
    d.insert(
        "ClientVersionString".into(),
        concat!("od-sender ", env!("CARGO_PKG_VERSION")).into(),
    );
    d
}

/// usbmuxd framing: length, version 1, message type, tag (all little
/// endian), then an XML plist.
fn encode(msg: Dictionary, tag: u32) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    Value::Dictionary(msg).to_writer_xml(&mut body)?;
    let len = u32::try_from(16 + body.len()).context("usbmuxd message too large")?;
    let mut out = Vec::with_capacity(len as usize);
    for word in [len, 1, PLIST_MESSAGE, tag] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&body);
    Ok(out)
}

fn word(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

async fn read_message<S: AsyncRead + Unpin>(s: &mut S) -> Result<Dictionary> {
    let mut hdr = [0u8; 16];
    s.read_exact(&mut hdr)
        .await
        .context("reading a usbmuxd reply")?;
    let total = word(&hdr[0..4]) as usize;
    if !(16..=MAX_MESSAGE).contains(&total) {
        bail!("usbmuxd sent a message of {total} bytes");
    }
    let kind = word(&hdr[8..12]);
    if kind != PLIST_MESSAGE {
        bail!("usbmuxd replied with message type {kind}, not a plist");
    }
    let mut body = vec![0u8; total - 16];
    s.read_exact(&mut body)
        .await
        .context("reading a usbmuxd reply")?;
    Value::from_reader(std::io::Cursor::new(body))
        .context("parsing a usbmuxd reply")?
        .into_dictionary()
        .ok_or_else(|| anyhow!("usbmuxd reply is not a dictionary"))
}

/// One request, one reply, bounded in time.
async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    msg: Dictionary,
    tag: u32,
) -> Result<Dictionary> {
    let packet = encode(msg, tag)?;
    tokio::time::timeout(REPLY_TIMEOUT, async {
        s.write_all(&packet).await.context("writing to usbmuxd")?;
        read_message(s).await
    })
    .await
    .map_err(|_| anyhow!("usbmuxd did not answer within {REPLY_TIMEOUT:?}"))?
}

async fn open(socket: &Path) -> Result<UnixStream> {
    UnixStream::connect(socket)
        .await
        .with_context(|| format!("connecting to usbmuxd at {}", socket.display()))
}

/// The devices on a cable in a `ListDevices` reply, in usbmuxd's order.
pub fn parse_device_list(reply: &Dictionary) -> Result<Vec<UsbDevice>> {
    let list = reply
        .get("DeviceList")
        .and_then(Value::as_array)
        .context("usbmuxd's ListDevices reply has no DeviceList")?;
    Ok(list
        .iter()
        .filter_map(|entry| {
            let props = entry.as_dictionary()?.get("Properties")?.as_dictionary()?;
            if props.get("ConnectionType")?.as_string()? != "USB" {
                return None;
            }
            Some(UsbDevice {
                device_id: props.get("DeviceID")?.as_unsigned_integer()?,
                udid: props.get("SerialNumber")?.as_string()?.to_string(),
            })
        })
        .collect())
}

/// iPhones and iPads on a cable; `None` when usbmuxd is not running (no
/// socket, or a stale one that refuses), which also means none.
pub async fn list_devices() -> Result<Option<Vec<UsbDevice>>> {
    list_devices_at(Path::new(SOCKET)).await
}

pub async fn list_devices_at(socket: &Path) -> Result<Option<Vec<UsbDevice>>> {
    let mut s = match UnixStream::connect(socket).await {
        Ok(s) => s,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
            return Ok(None);
        }
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            return Err(e).with_context(|| format!("cannot open {}", socket.display()));
        }
        Err(e) => {
            return Err(e)
                .with_context(|| format!("connecting to usbmuxd at {}", socket.display()));
        }
    };
    let reply = exchange(&mut s, request("ListDevices"), 1).await?;
    parse_device_list(&reply).map(Some)
}

/// What usbmuxd's `Connect` result code means for the user.
fn connect_error(code: Option<u64>, udid: &str, port: u16) -> anyhow::Error {
    match code {
        Some(2) => anyhow!("the device {udid} was unplugged"),
        Some(3) => anyhow!(
            "nothing is listening on port {port} of {udid}: open the OpenDisplay app on the device"
        ),
        Some(c) => anyhow!("usbmuxd could not connect to {udid} port {port} (result {c})"),
        None => anyhow!("usbmuxd sent no result code for Connect"),
    }
}

/// A byte pipe to `port` on `dev`.
async fn connect_device(socket: &Path, dev: &UsbDevice, port: u16) -> Result<UnixStream> {
    let mut s = open(socket).await?;
    let mut msg = request("Connect");
    msg.insert("DeviceID".into(), dev.device_id.into());
    // usbmuxd takes the port in network byte order.
    msg.insert("PortNumber".into(), u64::from(port.to_be()).into());
    let reply = exchange(&mut s, msg, 2).await?;
    if reply.get("MessageType").and_then(Value::as_string) != Some("Result") {
        bail!("usbmuxd answered Connect with something other than a Result");
    }
    match reply.get("Number").and_then(Value::as_unsigned_integer) {
        Some(0) => Ok(s),
        code => Err(connect_error(code, &dev.udid, port)),
    }
}

/// The devices to try for `target` among `devices`, in usbmuxd's order. A
/// pinned device that has been missing from the list for [`PIN_GRACE`]
/// gives way to any other; until then only it is dialed.
pub fn pick<'a>(devices: &'a [UsbDevice], target: &mut Target, now: Instant) -> Vec<&'a UsbDevice> {
    let picked: Vec<_> = devices.iter().filter(|d| target.wants(d)).collect();
    if let Target::Pinned(_, missing) = target {
        if !picked.is_empty() {
            *missing = None;
        } else if now.duration_since(*missing.get_or_insert(now)) >= PIN_GRACE {
            return devices.iter().collect();
        }
    }
    picked
}

/// Wait until a device `target` names is on a cable, at most `timeout`
/// (`None`: for good).
pub async fn wait_for(target: &Target, timeout: Option<Duration>) -> Result<()> {
    wait_for_at(Path::new(SOCKET), target, timeout).await
}

pub async fn wait_for_at(socket: &Path, target: &Target, timeout: Option<Duration>) -> Result<()> {
    let deadline = timeout.map(|t| Instant::now() + t);
    let mut first = true;
    let mut warned = false;
    loop {
        let (attached, running) = match list_devices_at(socket).await {
            Ok(Some(d)) if d.iter().any(|d| target.wants(d)) => return Ok(()),
            Ok(Some(d)) => (d, true),
            Ok(None) => {
                // Waiting for good: the timeout's error would never come to
                // say that usbmuxd is missing.
                if first && timeout.is_none() && !usbmuxd_installed() {
                    warn!("{}; waiting anyway", not_found());
                }
                (Vec::new(), false)
            }
            Err(e) if denied(&e) => return Err(e),
            // usbmuxd starting up or shutting down, or broken: say so once,
            // and ask again.
            Err(e) => {
                if warned {
                    debug!("usbmuxd: {e:#}");
                } else {
                    warn!("usbmuxd: {e:#}");
                    warned = true;
                }
                (Vec::new(), true)
            }
        };
        first = false;
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(NoDevice::new(target, &attached, running, timeout).into());
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Dial the receiver on `target` through usbmuxd: OpenDisplay's port (§1),
/// then the socket carries the protocol exactly as TCP would (§2.2). For
/// [`Target::Any`], each device on a cable in turn until one accepts (the
/// first may have its app closed while another's is open).
pub async fn connect(target: &mut Target) -> Result<(UnixStream, UsbDevice)> {
    connect_at(Path::new(SOCKET), target).await
}

pub async fn connect_at(socket: &Path, target: &mut Target) -> Result<(UnixStream, UsbDevice)> {
    let listed = list_devices_at(socket).await?;
    let devices = listed.as_deref().unwrap_or_default();
    let candidates = pick(devices, target, Instant::now());
    if candidates.is_empty() {
        return Err(NoDevice::new(target, devices, listed.is_some(), None).into());
    }
    let mut errors = Vec::new();
    for dev in candidates {
        match connect_device(socket, dev, opendisplay_proto::DEFAULT_PORT).await {
            Ok(s) => {
                debug!("connected to {} over USB (usbmuxd)", dev.udid);
                return Ok((s, dev.clone()));
            }
            Err(e) => {
                debug!("usbmuxd connect to {}: {e:#}", dev.udid);
                errors.push(e);
            }
        }
    }
    if errors.len() == 1 {
        return Err(errors.remove(0));
    }
    let all: Vec<String> = errors.iter().map(|e| format!("{e:#}")).collect();
    bail!("no device on a USB cable accepted: {}", all.join("; "))
}

/// The device's own name ("Alice's iPhone") from lockdownd, which answers
/// `GetValue DeviceName` without a pairing session. Lockdown framing is a
/// big-endian length, then an XML plist. Best effort: `None` on any error.
pub async fn device_name(dev: &UsbDevice) -> Option<String> {
    device_name_at(Path::new(SOCKET), dev).await
}

async fn device_name_at(socket: &Path, dev: &UsbDevice) -> Option<String> {
    let ask = async {
        let mut s = connect_device(socket, dev, LOCKDOWN_PORT).await?;
        let mut q = Dictionary::new();
        q.insert("Request".into(), "GetValue".into());
        q.insert("Key".into(), "DeviceName".into());
        q.insert("Label".into(), "od-sender".into());
        let mut body = Vec::new();
        Value::Dictionary(q).to_writer_xml(&mut body)?;
        s.write_all(&(body.len() as u32).to_be_bytes()).await?;
        s.write_all(&body).await?;
        let mut len = [0u8; 4];
        s.read_exact(&mut len).await?;
        let len = u32::from_be_bytes(len) as usize;
        if len == 0 || len >= 1 << 16 {
            bail!("lockdown reply of {len} bytes");
        }
        let mut reply = vec![0u8; len];
        s.read_exact(&mut reply).await?;
        let v = Value::from_reader(std::io::Cursor::new(reply))?;
        let name = v
            .as_dictionary()
            .and_then(|d| d.get("Value"))
            .and_then(Value::as_string)
            .filter(|n| !n.is_empty())
            .context("no DeviceName")?;
        anyhow::Ok(name.to_string())
    };
    tokio::time::timeout(REPLY_TIMEOUT, ask).await.ok()?.ok()
}

/// A device on a cable, with its name when lockdownd gave one.
pub type Named = (UsbDevice, Option<String>);

/// For `list` and `doctor`, which run without a runtime: the devices on a
/// cable with their names when lockdownd gives them; `None` when usbmuxd is
/// not running.
pub fn attached_blocking() -> Result<Option<Vec<Named>>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let Some(devices) = list_devices().await? else {
            return Ok(None);
        };
        let mut out = Vec::new();
        for d in devices {
            let name = device_name(&d).await;
            out.push((d, name));
        }
        Ok(Some(out))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use tokio::net::UnixListener;

    /// The shape usbmuxd really sends: devices under DeviceList, their
    /// details in a nested Properties dictionary, Wi-Fi-paired devices
    /// listed alongside cabled ones.
    const DEVICE_LIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>DeviceList</key>
	<array>
		<dict>
			<key>DeviceID</key><integer>4</integer>
			<key>MessageType</key><string>Attached</string>
			<key>Properties</key>
			<dict>
				<key>ConnectionType</key><string>Network</string>
				<key>DeviceID</key><integer>4</integer>
				<key>EscapedFullServiceName</key><string>aa:bb._apple-mobdev2._tcp.local.</string>
				<key>InterfaceIndex</key><integer>11</integer>
				<key>SerialNumber</key><string>00008130-NETWORK</string>
			</dict>
		</dict>
		<dict>
			<key>DeviceID</key><integer>7</integer>
			<key>MessageType</key><string>Attached</string>
			<key>Properties</key>
			<dict>
				<key>ConnectionSpeed</key><integer>480000000</integer>
				<key>ConnectionType</key><string>USB</string>
				<key>DeviceID</key><integer>7</integer>
				<key>LocationID</key><integer>0</integer>
				<key>ProductID</key><integer>4776</integer>
				<key>SerialNumber</key><string>00008130-001A196A3AA0001C</string>
				<key>USBSerialNumber</key><string>00008130001A196A3AA0001C</string>
			</dict>
		</dict>
		<dict>
			<key>DeviceID</key><integer>9</integer>
			<key>MessageType</key><string>Attached</string>
			<key>Properties</key>
			<dict>
				<key>ConnectionType</key><string>USB</string>
				<key>DeviceID</key><integer>9</integer>
				<key>SerialNumber</key><string>00008120-00061D2A01080032</string>
			</dict>
		</dict>
	</array>
</dict>
</plist>"#;

    fn list() -> Dictionary {
        Value::from_reader_xml(DEVICE_LIST.as_bytes())
            .unwrap()
            .into_dictionary()
            .unwrap()
    }

    #[test]
    fn only_cabled_devices_are_listed_with_their_udid() {
        let devices = parse_device_list(&list()).unwrap();
        assert_eq!(
            devices,
            [
                UsbDevice {
                    device_id: 7,
                    udid: "00008130-001A196A3AA0001C".into()
                },
                UsbDevice {
                    device_id: 9,
                    udid: "00008120-00061D2A01080032".into()
                },
            ]
        );
    }

    #[test]
    fn targets_parse_and_pick_by_udid() {
        assert_eq!(Target::parse("usb"), Some(Target::Any));
        assert_eq!(Target::parse("USB"), Some(Target::Any));
        assert_eq!(Target::parse("usb:"), Some(Target::Any));
        assert_eq!(Target::parse("usb: "), Some(Target::Any));
        assert_eq!(
            Target::parse("usb:00008120-00061D2A01080032"),
            Some(Target::Udid("00008120-00061D2A01080032".into()))
        );
        assert_eq!(Target::parse("iMac"), None);
        assert_eq!(Target::parse("usbstick"), None);
        // systemd's %I unescapes `-` to `/` in an unescaped unit name.
        assert_eq!(
            Target::parse("usb:00008120/00061D2A01080032"),
            Some(Target::Udid("00008120-00061D2A01080032".into()))
        );

        let devices = parse_device_list(&list()).unwrap();
        let ids = |t: &Target| -> Vec<u64> {
            pick(&devices, &mut t.clone(), Instant::now())
                .iter()
                .map(|d| d.device_id)
                .collect()
        };
        assert_eq!(ids(&Target::Any), [7, 9]);
        assert_eq!(ids(&Target::Udid("00008120-00061d2a01080032".into())), [9]);
        assert_eq!(
            ids(&Target::Pinned("00008120-00061d2a01080032".into(), None)),
            [9]
        );
        // A pinned device that left gives way to any; a named one does not.
        // (missing since long ago: past the grace period)
        let long_ago = Instant::now().checked_sub(PIN_GRACE).unwrap();
        assert_eq!(ids(&Target::Pinned("GONE".into(), Some(long_ago))), [7, 9]);
        assert!(ids(&Target::Udid("GONE".into())).is_empty());
        // A Wi-Fi-paired device is not a USB target.
        assert!(ids(&Target::Udid("00008130-NETWORK".into())).is_empty());
        assert!(pick(&[], &mut Target::Any, Instant::now()).is_empty());
    }

    #[test]
    fn pinning_turns_any_into_the_chosen_udid() {
        let a = UsbDevice {
            device_id: 7,
            udid: "A".into(),
        };
        let b = UsbDevice {
            device_id: 9,
            udid: "B".into(),
        };
        let mut t = Target::Any;
        assert!(t.pin(&a));
        assert_eq!(t, Target::Pinned("A".into(), None));
        assert!(!t.pin(&a));
        // Only reached when A left the cable and B connected instead.
        assert!(t.pin(&b));
        assert_eq!(t, Target::Pinned("B".into(), None));
        assert_eq!(t.to_string(), "usb:B");
        let mut named = Target::Udid("B".into());
        assert!(!named.pin(&a));
        assert_eq!(named, Target::Udid("B".into()));
    }

    #[test]
    fn a_pinned_device_gets_a_grace_period_before_giving_way() {
        let dev = |id, udid: &str| UsbDevice {
            device_id: id,
            udid: udid.into(),
        };
        let both = [dev(7, "A"), dev(9, "B")];
        let only_b = [dev(9, "B")];
        let ids = |v: Vec<&UsbDevice>| -> Vec<u64> { v.iter().map(|d| d.device_id).collect() };
        let t0 = Instant::now();
        let mut t = Target::Pinned("A".into(), None);
        // After a resume B is listed first, A a moment later: stay with A.
        assert!(pick(&only_b, &mut t, t0).is_empty());
        assert_eq!(t, Target::Pinned("A".into(), Some(t0)));
        assert_eq!(ids(pick(&both, &mut t, t0 + Duration::from_secs(1))), [7]);
        assert_eq!(t, Target::Pinned("A".into(), None));
        // Missing again: the grace period starts over, and B only gets its
        // turn once A has been gone for all of it.
        let t1 = t0 + Duration::from_secs(5);
        assert!(pick(&only_b, &mut t, t1).is_empty());
        assert!(pick(&only_b, &mut t, t1 + PIN_GRACE - Duration::from_millis(1)).is_empty());
        assert_eq!(ids(pick(&only_b, &mut t, t1 + PIN_GRACE)), [9]);
    }

    #[test]
    fn no_device_says_install_only_without_usbmuxd() {
        let mut e = NoDevice {
            target: Target::Any,
            attached: Vec::new(),
            timeout: Some(Duration::from_secs(10)),
            installed: true,
        };
        let msg = e.to_string();
        assert!(
            msg.starts_with("no iPhone or iPad on a USB cable within 10s"),
            "{msg}"
        );
        assert!(!msg.contains("install"), "{msg}");
        e.installed = false;
        assert!(e.to_string().contains("install usbmuxd"), "{e}");
        // A usbmuxd that answered is installed, wherever its binary lives.
        assert!(NoDevice::new(&Target::Any, &[], true, None).installed);
        e.target = Target::Udid("X".into());
        e.timeout = None;
        assert!(
            e.to_string()
                .starts_with("no device with UDID X on a USB cable (none attached)"),
            "{e}"
        );
    }

    #[test]
    fn framing_round_trips() {
        let packet = encode(request("ListDevices"), 42).unwrap();
        assert_eq!(word(&packet[0..4]) as usize, packet.len());
        assert_eq!(word(&packet[4..8]), 1);
        assert_eq!(word(&packet[8..12]), PLIST_MESSAGE);
        assert_eq!(word(&packet[12..16]), 42);
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let msg = rt
            .block_on(read_message(&mut std::io::Cursor::new(packet)))
            .unwrap();
        assert_eq!(
            msg.get("MessageType").and_then(Value::as_string),
            Some("ListDevices")
        );
    }

    #[tokio::test]
    async fn oversized_and_foreign_replies_are_refused() {
        let mut huge = Vec::new();
        for w in [u32::MAX, 1, PLIST_MESSAGE, 1] {
            huge.extend_from_slice(&w.to_le_bytes());
        }
        let e = read_message(&mut std::io::Cursor::new(huge))
            .await
            .unwrap_err();
        assert!(e.to_string().contains("bytes"), "{e}");
        let mut binary = Vec::new();
        for w in [16u32, 1, 1, 1] {
            binary.extend_from_slice(&w.to_le_bytes());
        }
        assert!(
            read_message(&mut std::io::Cursor::new(binary))
                .await
                .is_err()
        );
    }

    /// A fake usbmuxd: answers ListDevices with [`DEVICE_LIST`] (devices 7
    /// and 9 on a cable), then Connect with success for the device ids in
    /// `accept` and "nothing listening" for the rest; an accepted socket
    /// becomes an echo pipe, as usbmuxd's does. Returns the socket and the
    /// device ids Connect was asked for, in order.
    fn fake_usbmuxd(dir: &Path, accept: &'static [u64]) -> (PathBuf, Arc<Mutex<Vec<u64>>>) {
        let path = dir.join("usbmuxd");
        let listener = UnixListener::bind(&path).unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    return;
                };
                let log = log.clone();
                tokio::spawn(async move {
                    let Ok(req) = read_message(&mut s).await else {
                        return;
                    };
                    let mut ok = false;
                    let reply = match req.get("MessageType").and_then(Value::as_string) {
                        Some("ListDevices") => list(),
                        Some("Connect") => {
                            assert_eq!(
                                req.get("PortNumber").and_then(Value::as_unsigned_integer),
                                Some(u64::from(9000u16.to_be())),
                                "port in network byte order"
                            );
                            let id = req
                                .get("DeviceID")
                                .and_then(Value::as_unsigned_integer)
                                .unwrap();
                            log.lock().unwrap().push(id);
                            ok = accept.contains(&id);
                            let mut d = Dictionary::new();
                            d.insert("MessageType".into(), "Result".into());
                            d.insert("Number".into(), (if ok { 0u64 } else { 3 }).into());
                            d
                        }
                        _ => return,
                    };
                    s.write_all(&encode(reply, 1).unwrap()).await.unwrap();
                    if ok {
                        let (mut r, mut w) = s.split();
                        let _ = tokio::io::copy(&mut r, &mut w).await;
                    }
                });
            }
        });
        (path, asked)
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("od-usbmux-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const IPAD: &str = "00008120-00061D2A01080032";

    #[tokio::test]
    async fn connect_tunnels_to_the_named_device() {
        let dir = temp_dir("ok");
        let (sock, asked) = fake_usbmuxd(&dir, &[7, 9]);
        let (mut s, dev) = connect_at(&sock, &mut Target::Udid(IPAD.into()))
            .await
            .unwrap();
        assert_eq!(dev.device_id, 9);
        assert_eq!(*asked.lock().unwrap(), [9]);
        s.write_all(b"hello").await.unwrap();
        let mut buf = [0u8; 5];
        s.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"hello");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_closed_app_is_explained() {
        let dir = temp_dir("refused");
        let (sock, _) = fake_usbmuxd(&dir, &[]);
        let e = connect_at(&sock, &mut Target::Udid(IPAD.into()))
            .await
            .unwrap_err();
        assert!(e.to_string().contains("open the OpenDisplay app"), "{e}");
        // With several devices, each one's reason.
        let e = connect_at(&sock, &mut Target::Any).await.unwrap_err();
        let msg = e.to_string();
        assert!(msg.contains("00008130-001A196A3AA0001C"), "{msg}");
        assert!(msg.contains(IPAD), "{msg}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn any_skips_a_device_whose_app_is_closed() {
        let dir = temp_dir("any");
        // Device 7 is listed first but its app is closed; 9's is open.
        let (sock, asked) = fake_usbmuxd(&dir, &[9]);
        let mut target = Target::Any;
        let (_s, dev) = connect_at(&sock, &mut target).await.unwrap();
        assert_eq!(dev.udid, IPAD);
        assert_eq!(*asked.lock().unwrap(), [7, 9]);
        // Pinned, a redial goes to 9 only, even when 7 would accept.
        assert!(target.pin(&dev));
        assert_eq!(target, Target::Pinned(IPAD.into(), None));
        asked.lock().unwrap().clear();
        let (_s, dev) = connect_at(&sock, &mut target).await.unwrap();
        assert_eq!(dev.device_id, 9);
        assert_eq!(*asked.lock().unwrap(), [9]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_pinned_device_is_not_swapped_for_another() {
        let dir = temp_dir("pinned");
        // 9 was chosen, then its app closed; 7 accepts but is not 9, and 9
        // is still on the cable.
        let (sock, asked) = fake_usbmuxd(&dir, &[7]);
        let e = connect_at(&sock, &mut Target::Pinned(IPAD.into(), None))
            .await
            .unwrap_err();
        assert!(e.to_string().contains("open the OpenDisplay app"), "{e}");
        assert_eq!(*asked.lock().unwrap(), [9]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_pinned_device_that_left_gives_way_to_another() {
        let dir = temp_dir("left");
        // The pinned iPhone was unplugged; 7 and 9 are on the cable, 7's app
        // is closed and 9's is open.
        let (sock, asked) = fake_usbmuxd(&dir, &[9]);
        // Missing from usbmuxd's list for longer than the grace period.
        let long_ago = Instant::now().checked_sub(PIN_GRACE).unwrap();
        let mut target = Target::Pinned("00008101-UNPLUGGED".into(), Some(long_ago));
        let (_s, dev) = connect_at(&sock, &mut target).await.unwrap();
        assert_eq!(dev.udid, IPAD);
        assert_eq!(*asked.lock().unwrap(), [7, 9]);
        assert!(target.pin(&dev));
        assert_eq!(target, Target::Pinned(IPAD.into(), None));
        // A UDID the user named does not give way.
        let e = connect_at(&sock, &mut Target::Udid("00008101-UNPLUGGED".into()))
            .await
            .unwrap_err();
        assert!(e.downcast_ref::<NoDevice>().is_some(), "{e}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn no_usbmuxd_or_a_stale_socket_means_no_device() {
        let missing = Path::new("/nonexistent/usbmuxd");
        assert_eq!(list_devices_at(missing).await.unwrap(), None);
        let e = connect_at(missing, &mut Target::Any).await.unwrap_err();
        assert!(e.downcast_ref::<NoDevice>().is_some(), "{e}");
        assert!(
            e.to_string().contains("no iPhone or iPad on a USB cable"),
            "{e}"
        );

        // usbmuxd exited and left its socket file: connections are refused.
        let dir = temp_dir("stale");
        let stale = dir.join("usbmuxd");
        drop(UnixListener::bind(&stale).unwrap());
        assert!(stale.exists());
        assert_eq!(list_devices_at(&stale).await.unwrap(), None);
        let e = connect_at(&stale, &mut Target::Any).await.unwrap_err();
        assert!(e.downcast_ref::<NoDevice>().is_some(), "{e}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_socket_we_may_not_open_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("denied");
        let (sock, _) = fake_usbmuxd(&dir, &[]);
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o000)).unwrap();
        match list_devices_at(&sock).await {
            // root (CI containers) is not refused: nothing to check.
            Ok(Some(_)) => {}
            r => {
                let e = r.unwrap_err();
                let msg = format!("{e:#}");
                assert!(msg.starts_with("cannot open "), "{msg}");
                assert!(msg.to_lowercase().contains("permission denied"), "{msg}");
                // Waiting will not fix it: no 10 s wait, no "plug one in".
                let started = Instant::now();
                let e = wait_for_at(&sock, &Target::Any, Some(Duration::from_secs(10)))
                    .await
                    .unwrap_err();
                assert!(started.elapsed() < Duration::from_secs(2));
                assert!(e.downcast_ref::<NoDevice>().is_none(), "{e:#}");
                assert!(denied(&e), "{e:#}");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn waiting_gives_up_after_the_timeout() {
        let dir = temp_dir("timeout");
        let (sock, _) = fake_usbmuxd(&dir, &[]);
        let started = Instant::now();
        let e = wait_for_at(
            &sock,
            &Target::Udid("ABSENT".into()),
            Some(Duration::from_millis(700)),
        )
        .await
        .unwrap_err();
        assert!(started.elapsed() >= Duration::from_millis(700));
        let nd = e.downcast_ref::<NoDevice>().expect("NoDevice");
        assert_eq!(nd.attached.len(), 2);
        // A device that is there needs no wait.
        wait_for_at(&sock, &Target::Udid(IPAD.into()), Some(Duration::ZERO))
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn waiting_sees_usbmuxd_start_when_a_device_is_plugged_in() {
        let dir = temp_dir("plug");
        let sock = dir.join("usbmuxd");
        let started = Instant::now();
        let plug = {
            let dir = dir.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(600)).await;
                fake_usbmuxd(&dir, &[]);
                // Keep the fake's runtime task alive until the test ends.
                tokio::time::sleep(Duration::from_secs(10)).await;
            })
        };
        // A regression fails here instead of hanging the test run.
        tokio::time::timeout(
            Duration::from_secs(5),
            wait_for_at(&sock, &Target::Any, None),
        )
        .await
        .expect("still waiting after 5 s")
        .unwrap();
        assert!(started.elapsed() >= Duration::from_millis(600));
        plug.abort();
        let _ = std::fs::remove_dir_all(dir);
    }
}
