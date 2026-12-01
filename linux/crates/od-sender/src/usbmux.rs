//! USB transport for iPhones and iPads through usbmuxd (PROTOCOL.md §2.2).
//!
//! usbmuxd lists the attached devices and, on `Connect`, turns its socket
//! into a transparent byte pipe to a TCP port on the device. Like the Mac
//! sender (`Mac/Usbmux.swift`), only devices on a cable count
//! (`ConnectionType` "USB"; usbmuxd also lists Wi-Fi-paired ones), and a
//! device is named by its UDID, which survives a replug, unlike usbmuxd's
//! `DeviceID`.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use plist::{Dictionary, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;
use tracing::info;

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
    /// The first device on a cable.
    Any,
    Udid(String),
}

impl Target {
    /// `usb` or `usb:<UDID>` (case-insensitive prefix); anything else is not
    /// a USB target.
    pub fn parse(to: &str) -> Option<Self> {
        let lower = to.to_ascii_lowercase();
        if lower == "usb" {
            return Some(Target::Any);
        }
        lower
            .strip_prefix("usb:")
            .map(|_| Target::Udid(to[4..].trim().to_string()))
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::Any => write!(f, "usb"),
            Target::Udid(u) => write!(f, "usb:{u}"),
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
    UnixStream::connect(socket).await.with_context(|| {
        format!(
            "connecting to usbmuxd at {} (is usbmuxd installed and running?)",
            socket.display()
        )
    })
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

/// iPhones and iPads on a cable. No usbmuxd socket means none.
pub async fn list_devices() -> Result<Vec<UsbDevice>> {
    list_devices_at(Path::new(SOCKET)).await
}

pub async fn list_devices_at(socket: &Path) -> Result<Vec<UsbDevice>> {
    if !socket.exists() {
        return Ok(Vec::new());
    }
    let mut s = open(socket).await?;
    let reply = exchange(&mut s, request("ListDevices"), 1).await?;
    parse_device_list(&reply)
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

/// The device `target` names among `devices`.
pub fn pick<'a>(devices: &'a [UsbDevice], target: &Target) -> Result<&'a UsbDevice> {
    match target {
        Target::Any => devices.first().context(
            "no iPhone or iPad on a USB cable: plug one in with a data cable, unlock it and trust this computer",
        ),
        Target::Udid(u) => devices
            .iter()
            .find(|d| d.udid.eq_ignore_ascii_case(u))
            .with_context(|| {
                let have: Vec<&str> = devices.iter().map(|d| d.udid.as_str()).collect();
                format!("no device with UDID {u} on a USB cable (attached: {have:?})")
            }),
    }
}

/// Dial the receiver on `target` through usbmuxd: OpenDisplay's port (§1),
/// then the socket carries the protocol exactly as TCP would (§2.2).
pub async fn connect(target: &Target) -> Result<(UnixStream, UsbDevice)> {
    connect_at(Path::new(SOCKET), target).await
}

pub async fn connect_at(socket: &Path, target: &Target) -> Result<(UnixStream, UsbDevice)> {
    if !socket.exists() {
        bail!(
            "usbmuxd is not running ({} is missing); install usbmuxd (libimobiledevice)",
            socket.display()
        );
    }
    let devices = list_devices_at(socket).await?;
    let dev = pick(&devices, target)?.clone();
    let s = connect_device(socket, &dev, opendisplay_proto::DEFAULT_PORT).await?;
    info!("connected to {} over USB (usbmuxd)", dev.udid);
    Ok((s, dev))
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

/// For `list` and `doctor`, which run without a runtime: the devices on a
/// cable with their names when lockdownd gives them.
pub fn attached_blocking() -> Result<Vec<(UsbDevice, Option<String>)>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let mut out = Vec::new();
        for d in list_devices().await? {
            let name = device_name(&d).await;
            out.push((d, name));
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(
            Target::parse("usb:00008120-00061D2A01080032"),
            Some(Target::Udid("00008120-00061D2A01080032".into()))
        );
        assert_eq!(Target::parse("iMac"), None);
        assert_eq!(Target::parse("usbstick"), None);

        let devices = parse_device_list(&list()).unwrap();
        assert_eq!(pick(&devices, &Target::Any).unwrap().device_id, 7);
        let ipad = Target::Udid("00008120-00061d2a01080032".into());
        assert_eq!(pick(&devices, &ipad).unwrap().device_id, 9);
        // A Wi-Fi-paired device is not a USB target.
        let net = Target::Udid("00008130-NETWORK".into());
        assert!(pick(&devices, &net).is_err());
        assert!(pick(&[], &Target::Any).is_err());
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

    /// A fake usbmuxd: answers ListDevices, then Connect with `result`; on
    /// success the socket becomes an echo pipe, as usbmuxd's does.
    async fn fake_usbmuxd(dir: &Path, result: u64) -> std::path::PathBuf {
        let path = dir.join("usbmuxd");
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let Ok(req) = read_message(&mut s).await else {
                        return;
                    };
                    let reply = match req.get("MessageType").and_then(Value::as_string) {
                        Some("ListDevices") => list(),
                        Some("Connect") => {
                            assert_eq!(
                                req.get("PortNumber").and_then(Value::as_unsigned_integer),
                                Some(u64::from(9000u16.to_be())),
                                "port in network byte order"
                            );
                            assert_eq!(
                                req.get("DeviceID").and_then(Value::as_unsigned_integer),
                                Some(9)
                            );
                            let mut d = Dictionary::new();
                            d.insert("MessageType".into(), "Result".into());
                            d.insert("Number".into(), result.into());
                            d
                        }
                        _ => return,
                    };
                    s.write_all(&encode(reply, 1).unwrap()).await.unwrap();
                    if result == 0 {
                        let (mut r, mut w) = s.split();
                        let _ = tokio::io::copy(&mut r, &mut w).await;
                    }
                });
            }
        });
        path
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("od-usbmux-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[tokio::test]
    async fn connect_tunnels_to_the_named_device() {
        let dir = temp_dir("ok");
        let sock = fake_usbmuxd(&dir, 0).await;
        let target = Target::Udid("00008120-00061D2A01080032".into());
        let (mut s, dev) = connect_at(&sock, &target).await.unwrap();
        assert_eq!(dev.device_id, 9);
        s.write_all(b"hello").await.unwrap();
        let mut buf = [0u8; 5];
        s.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"hello");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_closed_app_is_explained() {
        let dir = temp_dir("refused");
        let sock = fake_usbmuxd(&dir, 3).await;
        let target = Target::Udid("00008120-00061D2A01080032".into());
        let e = connect_at(&sock, &target).await.unwrap_err();
        assert!(e.to_string().contains("open the OpenDisplay app"), "{e}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn no_usbmuxd_means_no_devices_and_a_clear_dial_error() {
        let missing = Path::new("/nonexistent/usbmuxd");
        assert!(list_devices_at(missing).await.unwrap().is_empty());
        let e = connect_at(missing, &Target::Any).await.unwrap_err();
        assert!(e.to_string().contains("usbmuxd is not running"), "{e}");
    }
}
