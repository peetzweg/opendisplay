//! Find receivers: Bonjour on the LAN (§2.1), usbmuxd on the cable (§2.2), and
//! ADB for Android devices on the cable.
//! The mDNS browse is adapted from the Linux sender's `discover.rs`.

use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use opendisplay_proto::{DEFAULT_PORT, SERVICE_TYPE};

use crate::{adb, redial, usbmux};

#[derive(Debug, Clone)]
pub struct WifiReceiver {
    pub name: String,
    pub addr: SocketAddr,
    pub id: Option<String>,
    pub pv: u32,
}

/// Browse for `timeout`, returning every receiver that resolved.
pub fn browse(timeout: Duration) -> Result<Vec<WifiReceiver>> {
    let daemon = ServiceDaemon::new().context("starting mDNS browser")?;
    let ty = format!("{SERVICE_TYPE}.local.");
    let rx = daemon.browse(&ty).context("browsing")?;
    let deadline = Instant::now() + timeout;
    let mut out: Vec<WifiReceiver> = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let Ok(event) = rx.recv_timeout(left) else {
            break;
        };
        let ServiceEvent::ServiceResolved(info) = event else {
            continue;
        };
        let name = info
            .get_fullname()
            .trim_end_matches(&format!(".{ty}"))
            .to_string();
        // Prefer IPv4: link-local IPv6 needs a scope id.
        let Some(ip) = info
            .get_addresses()
            .iter()
            .map(|a| a.to_ip_addr())
            .min_by_key(|a| if a.is_ipv4() { 0 } else { 1 })
        else {
            continue;
        };
        if out.iter().any(|r| r.name == name) {
            continue;
        }
        out.push(WifiReceiver {
            name,
            addr: SocketAddr::new(ip, info.get_port()),
            id: info.get_property_val_str("id").map(str::to_owned),
            pv: info
                .get_property_val_str("pv")
                .and_then(|p| p.parse().ok())
                .unwrap_or(1),
        });
    }
    let _ = daemon.stop_browse(&ty);
    let _ = daemon.shutdown();
    Ok(out)
}

/// Where to dial and who must answer, redialed on every reconnect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub net: Net,
    pub cable: Cable,
    /// The receiver identity (§2.1: Bonjour `id`, equal to `hello.id`)
    /// every connection must present, over any transport; `None` takes
    /// whoever answers. A receiver chosen by name or picked in the tray has
    /// one; an address the user typed gets one from its first `hello`.
    pub id: Option<String>,
}

/// The network leg.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Net {
    Off,
    /// An address the user gave.
    Addr(SocketAddr),
    /// Found on Bonjour by `Target::id`, looked up again when dials fail or
    /// another receiver answers there; `None` until it is seen.
    Found(Option<SocketAddr>),
}

/// Which cabled device may be dialed. Plugging a device in is a choice, so
/// `Any` takes whichever answers unless `Target::id` names one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cable {
    Off,
    /// An iPhone/iPad through usbmuxd, else an Android device through ADB.
    Any,
    /// An iPhone/iPad by its UDID (usbmuxd gives it a new device id on
    /// every replug), or the first one.
    Apple(Option<String>),
    /// An Android device by its ADB serial, or the first one.
    Android(Option<String>),
}

impl Target {
    pub fn describe(&self) -> String {
        let cable = match &self.cable {
            Cable::Off => None,
            Cable::Any => Some("USB".to_string()),
            Cable::Apple(Some(s)) => Some(format!("USB device {s}")),
            Cable::Apple(None) => Some("the first iPhone/iPad on USB".into()),
            Cable::Android(Some(s)) => Some(format!("Android device {s} over USB")),
            Cable::Android(None) => Some("the first Android device on USB".into()),
        };
        let net = match &self.net {
            Net::Off => None,
            Net::Addr(a) | Net::Found(Some(a)) => Some(format!("{a} (Wi-Fi/LAN)")),
            Net::Found(None) => Some("Wi-Fi/LAN once it is seen".into()),
        };
        let whom = match &self.id {
            Some(id) => format!("receiver {id}"),
            None => "the receiver".into(),
        };
        match (cable, net) {
            (Some(c), Some(n)) => format!("{whom}: {c}, else {n}"),
            (Some(c), None) => format!("{whom}: {c}"),
            (None, Some(n)) => format!("{whom}: {n}"),
            (None, None) => whom,
        }
    }

    /// Dial no cabled device but `device` (`usb:<udid>`, `adb:<serial>`, as
    /// `cable_serials` names them). A sender with a run per receiver gives
    /// each its own: a receiver takes the newest connection, so a run that
    /// dialed "whatever is on the cable" would take another run's device
    /// from it. Only narrows a target that takes any cabled device.
    pub fn only(mut self, device: Option<&str>) -> Self {
        if self.cable != Cable::Any {
            return self;
        }
        match device.and_then(|d| d.split_once(':')) {
            Some(("usb", udid)) => self.cable = Cable::Apple(Some(udid.to_string())),
            Some(("adb", serial)) => self.cable = Cable::Android(Some(serial.to_string())),
            _ => {}
        }
        self
    }

    /// Whether `hello_id` is the receiver this target is for.
    pub fn accepts(&self, hello_id: Option<&str>) -> bool {
        match (&self.id, hello_id) {
            (None, _) => true,
            (Some(want), Some(got)) => want.eq_ignore_ascii_case(got),
            (Some(_), None) => false,
        }
    }

    /// After a session's first `hello`: an address the user typed keeps
    /// that receiver from now on, so another device given the address
    /// later (DHCP) is not streamed to.
    pub fn learn(&mut self, hello_id: Option<&str>) {
        if self.id.is_none()
            && matches!(self.net, Net::Addr(_))
            && let Some(id) = hello_id
        {
            self.id = Some(id.to_string());
        }
    }

    /// Look the pinned receiver up on Bonjour again: whether it is at
    /// another address now (DHCP, another network). A receiver that is not
    /// seen leaves the network leg waiting.
    pub fn found_again(&mut self, timeout: Duration, mismatch: bool) -> bool {
        let Some(id) = self.id.clone() else {
            return false;
        };
        let current = match self.net {
            Net::Off => return false,
            Net::Addr(a) | Net::Found(Some(a)) => Some(a),
            Net::Found(None) => None,
        };
        let Ok(found) = browse(timeout) else {
            return false;
        };
        let found: Vec<_> = found.iter().map(|r| (r.id.as_deref(), r.addr)).collect();
        match redial::moved(&id, current, &found) {
            Some(addr) => {
                self.net = Net::Found(Some(addr));
                true
            }
            None => {
                // Another receiver answers at an address Bonjour gave:
                // never dial it again; wait until this one is seen. A typed
                // address stays (nothing is sent before its hello is checked).
                if mismatch && matches!(self.net, Net::Found(_)) {
                    self.net = Net::Found(None);
                }
                false
            }
        }
    }

    fn dial_apple(udid: Option<&str>) -> Result<(TcpStream, String)> {
        let devices = usbmux::list_devices()?;
        let dev = match udid {
            Some(u) => devices.iter().find(|d| d.serial.eq_ignore_ascii_case(u)),
            None => devices.first(),
        };
        match (dev, udid) {
            (Some(d), _) => Ok((
                usbmux::connect(d.device_id, DEFAULT_PORT)?,
                format!("usb:{}", d.serial),
            )),
            (None, Some(u)) => bail!("USB device {u} is not attached"),
            (None, None) => bail!("no iPhone/iPad attached over USB"),
        }
    }

    /// The socket and the device's stable key (see `cable_serials`).
    pub(crate) fn dial_cable(&self) -> Result<(TcpStream, String)> {
        let android = |s: Option<&str>| adb::connect(s).map(|(t, s)| (t, format!("adb:{s}")));
        match &self.cable {
            Cable::Off => bail!("the cable is not used"),
            Cable::Apple(u) => Self::dial_apple(u.as_deref()),
            Cable::Android(s) => android(s.as_deref()),
            // Whatever answers on a cable: an iPhone/iPad through usbmuxd
            // first, then an Android device through ADB.
            Cable::Any => Self::dial_apple(None).or_else(|apple| {
                android(None).map_err(|android| anyhow::anyhow!("{apple:#}; {android:#}"))
            }),
        }
    }

    fn dial_tcp(addr: &SocketAddr) -> Result<TcpStream> {
        TcpStream::connect_timeout(addr, Duration::from_secs(5))
            .with_context(|| format!("connecting to {addr}"))
    }

    /// Dial the receiver; returns the socket and, over USB, the device's
    /// stable key (see `cable_serials`). `allow_usb: false` skips the cable
    /// (it reached another device).
    pub fn dial(&self, allow_usb: bool) -> Result<(TcpStream, Option<String>)> {
        let cable = if allow_usb && self.cable != Cable::Off {
            match self.dial_cable() {
                Ok(s) => Some(s),
                Err(e) if self.net == Net::Off => return Err(e),
                Err(e) => {
                    tracing::debug!("USB: {e:#}");
                    None
                }
            }
        } else {
            None
        };
        let (stream, device) = match (cable, &self.net) {
            (Some((s, d)), _) => (s, Some(d)),
            (None, Net::Addr(a) | Net::Found(Some(a))) => (Self::dial_tcp(a)?, None),
            (None, Net::Found(None)) => bail!("the receiver is not seen on the network yet"),
            (None, Net::Off) => bail!("no receiver on USB"),
        };
        stream.set_nodelay(true)?;
        Ok((stream, device))
    }
}

/// The cable's devices by a key that survives a replug: `usb:<udid>`,
/// `adb:<serial>`.
pub fn cable_serials() -> Vec<String> {
    let apple = usbmux::list_devices().unwrap_or_default();
    let android = adb::list_devices().unwrap_or_default();
    let apple = apple.iter().map(|d| format!("usb:{}", d.serial));
    apple
        .chain(android.iter().map(|d| format!("adb:{}", d.serial)))
        .collect()
}

/// What is on the cable now, for `redial::UsbGate`: usbmuxd device ids
/// (a replugged device gets a new one) and ADB serials.
pub fn cable_devices() -> Vec<String> {
    let apple = usbmux::list_devices().unwrap_or_default();
    let android = adb::list_devices().unwrap_or_default();
    let apple = apple.iter().map(|d| format!("usb:{}", d.device_id));
    apple
        .chain(android.iter().map(|d| format!("adb:{}", d.serial)))
        .collect()
}

/// Turn `--to` (and, from the tray, the receiver the user picked) into a
/// dial target. `to`: `usb` (whatever answers on the cable), `usb:<udid>`,
/// `adb`, `adb:<serial>`, `wifi` (the only receiver on the network),
/// `ip[:port]`, a Bonjour name or id, or `None`: the cable, and the network
/// only for a receiver the user picked (`pick`, its id).
pub fn resolve(to: Option<&str>, pick: Option<&str>, timeout: Duration) -> Result<Target> {
    let cable_only = |cable| Target {
        net: Net::Off,
        cable,
        id: pick.map(str::to_owned),
    };
    match to {
        Some("usb") => return Ok(cable_only(Cable::Any)),
        Some("adb") => return Ok(cable_only(Cable::Android(None))),
        Some(t) if t.starts_with("adb:") => {
            return Ok(cable_only(Cable::Android(Some(t[4..].to_string()))));
        }
        Some(t) if t.starts_with("usb:") => {
            let want = &t[4..];
            let dev = usbmux::list_devices()?
                .into_iter()
                .find(|d| d.device_id.to_string() == want || d.serial.eq_ignore_ascii_case(want))
                .with_context(|| format!("no USB device {want:?}"))?;
            return Ok(cable_only(Cable::Apple(Some(dev.serial))));
        }
        Some(t) => {
            if let Ok(a) = t.parse::<SocketAddr>() {
                return Ok(explicit(a));
            }
            if let Ok(ip) = t.parse::<std::net::IpAddr>() {
                return Ok(explicit(SocketAddr::new(ip, DEFAULT_PORT)));
            }
        }
        None => {}
    }
    if let (None | Some("wifi"), Some(id)) = (to, pick) {
        // A receiver the user picked: wherever it shows up.
        return Ok(Target {
            net: Net::Found(None),
            cable: if to.is_none() { Cable::Any } else { Cable::Off },
            id: Some(id.to_string()),
        });
    }
    if to.is_none() {
        // Nothing picked yet: only a device the user plugged in.
        return Ok(cable_only(Cable::Any));
    }
    choose(to.unwrap_or_default(), &browse(timeout)?, timeout)
}

/// An address the user typed, with no Bonjour identity to check yet.
fn explicit(addr: SocketAddr) -> Target {
    Target {
        net: Net::Addr(addr),
        cable: Cable::Off,
        id: None,
    }
}

/// `to` (`wifi`, a name or an id) among the receivers `found` on Bonjour.
/// A miss is an error: it never falls through to whatever is on the cable.
fn choose(to: &str, found: &[WifiReceiver], timeout: Duration) -> Result<Target> {
    let matching: Vec<&WifiReceiver> = found
        .iter()
        .filter(|r| {
            to == "wifi"
                || r.name.to_lowercase().contains(&to.to_lowercase())
                || r.id
                    .as_deref()
                    .is_some_and(|id| id.eq_ignore_ascii_case(to))
        })
        .collect();
    match matching.as_slice() {
        [r] => Ok(match &r.id {
            // Its cable too, when this receiver is plugged in.
            Some(id) => Target {
                net: Net::Found(Some(r.addr)),
                cable: if to == "wifi" { Cable::Off } else { Cable::Any },
                id: Some(id.clone()),
            },
            // A receiver too old to advertise an id: pinned at its first hello.
            None => explicit(r.addr),
        }),
        [] if to == "wifi" => bail!("no receiver found on Wi-Fi within {timeout:?}"),
        [] => bail!(
            "no receiver matching {to:?} found within {timeout:?}. Is OpenDisplay open in the \
             foreground on the device, on the same network, with Local Network access allowed? \
             Does Windows Firewall let OpenDisplay in on this network (`od-sender install-driver` \
             allows it on private networks)? `od-sender list` shows what is found."
        ),
        several => {
            let names: Vec<_> = several
                .iter()
                .map(|r| format!("{} ({})", r.name, r.addr))
                .collect();
            bail!(
                "several receivers found, pick one with --to: {}",
                names.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rx(name: &str, id: Option<&str>, addr: &str) -> WifiReceiver {
        WifiReceiver {
            name: name.into(),
            addr: addr.parse().unwrap(),
            id: id.map(str::to_owned),
            pv: 3,
        }
    }

    const T: Duration = Duration::from_secs(3);

    #[test]
    fn a_chosen_receiver_keeps_its_id_on_every_transport() {
        let found = [
            rx("Kitchen iPad", Some("AAAA"), "192.168.1.20:9000"),
            rx("Phone", Some("BBBB"), "192.168.1.30:9000"),
        ];
        let t = choose("kitchen", &found, T).unwrap();
        assert_eq!(t.id.as_deref(), Some("AAAA"));
        assert_eq!(t.cable, Cable::Any);
        assert!(t.accepts(Some("aaaa")));
        assert!(!t.accepts(Some("BBBB")));
        assert!(
            !t.accepts(None),
            "a pinned target refuses a hello without id"
        );
        // Wi-Fi only keeps the identity it found.
        let only = choose("wifi", &found[1..], T).unwrap();
        assert_eq!(only.id.as_deref(), Some("BBBB"));
        assert_eq!(only.cable, Cable::Off);
    }

    #[test]
    fn a_named_miss_never_falls_through_to_the_cable() {
        let found = [rx("Phone", Some("BBBB"), "192.168.1.30:9000")];
        assert!(choose("kitchen", &found, T).is_err());
        assert!(choose("kitchen", &[], T).is_err());
        assert!(choose("wifi", &[], T).is_err());
    }

    #[test]
    fn nothing_picked_means_the_cable_only() {
        let t = resolve(None, None, T).unwrap();
        assert_eq!((t.net, t.cable, t.id), (Net::Off, Cable::Any, None));
        let t = resolve(None, Some("AAAA"), T).unwrap();
        assert_eq!(t.net, Net::Found(None));
        assert_eq!(t.cable, Cable::Any);
        assert_eq!(t.id.as_deref(), Some("AAAA"));
        let t = resolve(Some("wifi"), Some("AAAA"), T).unwrap();
        assert_eq!((t.net, t.cable), (Net::Found(None), Cable::Off));
        let t = resolve(Some("usb"), Some("AAAA"), T).unwrap();
        assert_eq!((t.net, t.cable), (Net::Off, Cable::Any));
    }

    #[test]
    fn a_run_with_its_own_cabled_device_dials_no_other() {
        let picked = || resolve(None, Some("AAAA"), T).unwrap();
        let t = picked().only(Some("usb:00008020-000D"));
        assert_eq!(t.cable, Cable::Apple(Some("00008020-000D".into())));
        // Its identity and its network leg stay.
        assert_eq!((t.net, t.id.as_deref()), (Net::Found(None), Some("AAAA")));
        let t = picked().only(Some("adb:R58M"));
        assert_eq!(t.cable, Cable::Android(Some("R58M".into())));
        assert_eq!(picked().only(None).cable, Cable::Any);
        // Wi-Fi only stays off the cable, and a device named with --to stays.
        let wifi = resolve(Some("wifi"), Some("AAAA"), T).unwrap();
        assert_eq!(wifi.only(Some("usb:X")).cable, Cable::Off);
        let adb = resolve(Some("adb:R58M"), None, T).unwrap();
        assert_eq!(
            adb.only(Some("usb:X")).cable,
            Cable::Android(Some("R58M".into()))
        );
    }

    #[test]
    fn a_typed_address_is_pinned_at_its_first_hello() {
        let mut t = resolve(Some("192.168.1.20"), None, T).unwrap();
        assert!(t.accepts(Some("AAAA")));
        t.learn(Some("AAAA"));
        assert!(!t.accepts(Some("BBBB")));
        // A cabled device is never pinned this way: plugging another in is a choice.
        let mut cable = resolve(Some("usb"), None, T).unwrap();
        cable.learn(Some("AAAA"));
        assert!(cable.accepts(Some("BBBB")));
    }
}
