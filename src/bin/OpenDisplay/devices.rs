//! Finding devices: the scan of the cable and the network, and the device rows made of it.

use super::*;

/// A device on the USB cable.
#[derive(Clone, PartialEq)]
pub(crate) struct UsbFound {
    pub(crate) serial: String,
    /// Its name ("Anna's iPad"), when the device told it.
    pub(crate) name: Option<String>,
    pub(crate) kind: &'static str,
}

/// A receiver advertised on the network.
#[derive(Clone, PartialEq)]
pub(crate) struct WifiFound {
    /// Its Bonjour id, or its name when it advertises none.
    pub(crate) to: String,
    pub(crate) name: String,
    /// `ip:port`.
    pub(crate) address: String,
}

#[derive(Clone, PartialEq, Default)]
pub(crate) struct ScanResult {
    pub(crate) usb: Vec<UsbFound>,
    pub(crate) wifi: Vec<WifiFound>,
    /// Why the cable cannot be used (Apple's USB service is missing).
    pub(crate) usb_error: Option<String>,
}

/// One physical device in the window. As in the Mac app, a cabled device
/// and its Wi-Fi entry are one row, and the cable is preferred.
#[derive(Clone, PartialEq)]
pub(crate) struct DeviceRow {
    /// `usb:<serial>` for a cabled device, else its Wi-Fi id/name.
    pub(crate) key: String,
    pub(crate) name: String,
    /// `usb:<serial>` while it is on the cable.
    pub(crate) usb: Option<String>,
    /// Its Wi-Fi entry while it is advertised.
    pub(crate) wifi: Option<WifiFound>,
}

/// The row a picked device (`SavedDevice::to`) belongs to. `ids` maps a
/// cabled device's serial to the receiver id it announced.
pub(crate) fn row_of(rows: &[DeviceRow], ids: &BTreeMap<String, String>, to: &str) -> Option<usize> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let id_of = |usb: &str| usb.strip_prefix("usb:").and_then(|serial| ids.get(serial));
    // Picked by its cable: also the row of its Wi-Fi entry (cable unplugged).
    let twin = id_of(to);
    rows.iter().position(|r| {
        same(&r.key, to)
            || r.usb.as_deref().is_some_and(|u| same(u, to) || id_of(u).is_some_and(|id| same(id, to)))
            || r.wifi.as_ref().is_some_and(|w| same(&w.to, to) || twin.is_some_and(|t| same(&w.to, t)))
    })
}

/// One row per physical device, cabled ones first: a cabled device and its
/// Wi-Fi entry are one row, and devices in `picked` that were not found
/// stay listed.
pub(crate) fn device_rows(scan: &ScanResult, ids: &BTreeMap<String, String>, picked: &[SavedDevice]) -> Vec<DeviceRow> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let twin_of = |u: &UsbFound| -> Option<&WifiFound> {
        // Strong match: the id this device announced over the cable.
        if let Some(id) = ids.get(&u.serial) {
            return scan.wifi.iter().find(|w| same(&w.to, id));
        }
        // Never streamed over this cable: by name, when exactly one cabled
        // device and one Wi-Fi entry carry it.
        let name = u.name.as_deref()?;
        if scan.usb.iter().filter(|o| o.name.as_deref() == Some(name)).count() != 1 {
            return None;
        }
        let mut named = scan.wifi.iter().filter(|w| w.name == name && !ids.values().any(|id| same(id, &w.to)));
        let first = named.next()?;
        named.next().is_none().then_some(first)
    };
    let mut rows: Vec<DeviceRow> = Vec::new();
    let mut merged: Vec<&str> = Vec::new();
    for u in &scan.usb {
        let twin = twin_of(u);
        if let Some(w) = twin {
            merged.push(&w.to);
        }
        let usb = format!("usb:{}", u.serial);
        rows.push(DeviceRow {
            name: u.name.clone().or_else(|| twin.map(|w| w.name.clone())).unwrap_or_else(|| u.kind.to_string()),
            key: usb.clone(),
            usb: Some(usb),
            wifi: twin.cloned(),
        });
    }
    for w in &scan.wifi {
        if !merged.iter().any(|m| same(m, &w.to)) {
            rows.push(DeviceRow { key: w.to.clone(), name: w.name.clone(), usb: None, wifi: Some(w.clone()) });
        }
    }
    for s in picked {
        if row_of(&rows, ids, &s.to).is_none() {
            rows.push(DeviceRow { key: s.to.clone(), name: s.label.clone(), usb: None, wifi: None });
        }
    }
    // Tell devices with the same name apart.
    let names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
    for r in &mut rows {
        if names.iter().filter(|n| **n == r.name).count() < 2 {
            continue;
        }
        let tail = match (&r.usb, &r.wifi) {
            (Some(u), _) => short_serial(u),
            (None, Some(w)) => w.address.rsplit_once(':').map_or(w.address.clone(), |(ip, _)| ip.to_string()),
            (None, None) => continue,
        };
        r.name = format!("{} ({tail})", r.name);
    }
    rows
}

/// Where to dial a picked device (`SavedDevice::to`): its cable while it is
/// plugged in, else its Wi-Fi address, as far as `connection` (the tray
/// menu's choice) allows. `addresses` are the last known ones of receivers
/// that are not advertised right now. `None`: not reachable the allowed way.
pub(crate) fn dial_target(
    rows: &[DeviceRow],
    ids: &BTreeMap<String, String>,
    addresses: &[(String, String)],
    connection: Connection,
    to: &str,
) -> Option<String> {
    let row = row_of(rows, ids, to).map(|i| &rows[i]);
    let cabled = to.starts_with("usb:");
    if connection != Connection::Wifi {
        if let Some(usb) = row.and_then(|r| r.usb.clone()) {
            return Some(usb);
        }
    }
    if connection != Connection::Usb {
        if let Some(w) = row.and_then(|r| r.wifi.as_ref()) {
            return Some(w.address.clone());
        }
        let twin = to.strip_prefix("usb:").and_then(|serial| ids.get(serial));
        let known = addresses
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(to) || twin.is_some_and(|t| k.eq_ignore_ascii_case(t)));
        if let Some((_, address)) = known {
            return Some(address.clone());
        }
    }
    // Nothing found of it yet. By its own name the sender waits for the
    // cable (`usb:<serial>`), or looks the receiver up on the network and
    // takes its cable when it has one: only where that is allowed.
    match connection {
        Connection::Auto => Some(to.to_string()),
        Connection::Usb => cabled.then(|| to.to_string()),
        Connection::Wifi => None,
    }
}

/// What a scan does besides listing the cable.
#[derive(Clone)]
pub(crate) struct ScanRequest {
    /// Browse the network too. Not needed while the window is hidden and
    /// every picked device streams over its cable.
    pub(crate) network: bool,
    /// Ask cabled devices which receiver they are, so that their Wi-Fi
    /// entries fold into their rows from the start.
    pub(crate) ask: bool,
    /// Serials not to ask: their id is known, or a session of this app may
    /// be streaming to them (asking cuts off whoever streams to a device).
    pub(crate) settled: Vec<String>,
}

/// A finished scan.
pub(crate) struct ScanOutcome {
    pub(crate) result: ScanResult,
    /// Receiver ids learned from cabled devices: (serial, id).
    pub(crate) learned: Vec<(String, String)>,
    /// Whether the network was browsed (else `result.wifi` is empty).
    pub(crate) network: bool,
}

pub(crate) static SCAN_RESULT: Mutex<Option<ScanOutcome>> = Mutex::new(None);
/// Cabled devices that answered when asked for their id (by serial): once
/// is enough.
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SCANNING: AtomicBool = AtomicBool::new(false);
/// Names of cabled devices by serial: asked once per device.
static NAMES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// "…" plus the last six characters: enough to tell two devices apart.
pub(crate) fn short_serial(serial: &str) -> String {
    let tail: String = serial.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
    format!("…{tail}")
}

fn usb_name(d: &usbmux::UsbDevice) -> Option<String> {
    let known = |names: &Vec<(String, String)>| names.iter().find(|(s, _)| *s == d.serial).map(|(_, n)| n.clone());
    if let Some(name) = known(&NAMES.lock().unwrap_or_else(|e| e.into_inner())) {
        return Some(name);
    }
    match usbmux::device_name(d.device_id) {
        Ok(name) => {
            NAMES.lock().unwrap_or_else(|e| e.into_inner()).push((d.serial.clone(), name.clone()));
            Some(name)
        }
        Err(e) => {
            tracing::debug!("name of USB device {}: {e:#}", d.serial);
            None
        }
    }
}

/// Ask a cabled device which receiver it is. Fails while the app is closed
/// on it, and is then tried again by a later scan.
fn ask_id(d: &usbmux::UsbDevice) -> Option<String> {
    let stream = usbmux::connect(d.device_id, opendisplay_proto::DEFAULT_PORT).ok()?;
    match opendisplay_win::session::probe_id(stream, Duration::from_secs(2)) {
        Ok(id) => {
            // It answered, with or without an id: do not ask again.
            ASKED.lock().unwrap_or_else(|e| e.into_inner()).push(d.serial.clone());
            id
        }
        Err(e) => {
            tracing::debug!("id of USB device {}: {e:#}", d.serial);
            None
        }
    }
}

/// Look for devices on the cable and, with `request.network`, on the network.
fn scan(request: &ScanRequest) -> ScanOutcome {
    let mut result = ScanResult::default();
    let mut learned = Vec::new();
    match usbmux::list_devices() {
        Ok(list) => {
            for d in &list {
                let asked = ASKED.lock().unwrap_or_else(|e| e.into_inner()).contains(&d.serial);
                if request.ask && !asked && !request.settled.contains(&d.serial) {
                    if let Some(id) = ask_id(d) {
                        learned.push((d.serial.clone(), id));
                    }
                }
                result.usb.push(UsbFound {
                    serial: d.serial.clone(),
                    name: usb_name(d),
                    // Apple's USB product ids for devices in normal mode.
                    kind: match d.product_id {
                        Some(0x12AB) => "iPad",
                        Some(0x12A8) => "iPhone",
                        _ => "iPhone / iPad",
                    },
                });
            }
        }
        Err(e) => result.usb_error = Some(format!("{e:#}")),
    }
    if request.network {
        match discover::browse(Duration::from_secs(2)) {
            Ok(found) => {
                for r in found {
                    result.wifi.push(WifiFound {
                        address: r.addr.to_string(),
                        to: r.id.clone().unwrap_or_else(|| r.name.clone()),
                        name: r.name,
                    });
                }
            }
            Err(e) => tracing::warn!("device scan: {e:#}"),
        }
    }
    ScanOutcome { result, learned, network: request.network }
}

/// Scan in the background and tell `window` when the result is ready.
/// Call it outside `with_ui`.
pub(crate) fn start_scan(window: HWND) {
    if window.is_invalid() || SCANNING.swap(true, Ordering::Relaxed) {
        return;
    }
    // Without the UI state (it is busy): list and browse, ask nobody.
    let request =
        with_ui(|ui| ui.scan_request()).unwrap_or(ScanRequest { network: true, ask: false, settled: Vec::new() });
    let target = window.0 as isize;
    std::thread::spawn(move || {
        let outcome = scan(&request);
        *SCAN_RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
        SCANNING.store(false, Ordering::Relaxed);
        unsafe {
            let _ = PostMessageW(Some(HWND(target as _)), WM_DEVICES, WPARAM(0), LPARAM(0));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb(serial: &str, name: Option<&str>) -> UsbFound {
        UsbFound { serial: serial.into(), name: name.map(str::to_owned), kind: "iPad" }
    }

    fn wifi(id: &str, name: &str, address: &str) -> WifiFound {
        WifiFound { to: id.into(), name: name.into(), address: address.into() }
    }

    fn ids(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(s, i)| (s.to_string(), i.to_string())).collect()
    }

    fn picked(to: &str) -> SavedDevice {
        SavedDevice { to: to.into(), label: format!("saved {to}") }
    }

    /// Two iPads on the cable and on Wi-Fi, both called "iPad" on the network.
    fn two_ipads() -> ScanResult {
        ScanResult {
            usb: vec![usb("AAA111", Some("Anna's iPad")), usb("BBB222", Some("Anna's iPad mini"))],
            wifi: vec![wifi("ID-A", "iPad", "192.168.1.87:9000"), wifi("ID-B", "iPad (2)", "192.168.1.88:9000")],
            usb_error: None,
        }
    }

    #[test]
    fn a_cabled_device_and_its_wifi_entry_are_one_row() {
        let rows = device_rows(&two_ipads(), &ids(&[("AAA111", "ID-A"), ("BBB222", "id-b")]), &[]);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].key.as_str(), rows[0].name.as_str()), ("usb:AAA111", "Anna's iPad"));
        assert_eq!(rows[0].wifi.as_ref().map(|w| w.to.as_str()), Some("ID-A"));
        // Ids compare without case.
        assert_eq!(rows[1].wifi.as_ref().map(|w| w.to.as_str()), Some("ID-B"));
    }

    #[test]
    fn unknown_devices_are_not_merged_by_a_name_that_differs() {
        // Nothing learned yet, and the network names are not the cable's.
        let rows = device_rows(&two_ipads(), &ids(&[]), &[]);
        assert_eq!(rows.len(), 4);
        assert!(rows[..2].iter().all(|r| r.usb.is_some() && r.wifi.is_none()));
        assert!(rows[2..].iter().all(|r| r.usb.is_none() && r.wifi.is_some()));
    }

    #[test]
    fn an_unknown_device_is_merged_by_an_unambiguous_name() {
        let mut scan = two_ipads();
        scan.wifi[0].name = "Anna's iPad".into();
        let rows = device_rows(&scan, &ids(&[]), &[]);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].wifi.as_ref().map(|w| w.to.as_str()), Some("ID-A"));

        // Two cabled devices of that name: which one is it? Neither.
        scan.usb[1].name = Some("Anna's iPad".into());
        assert_eq!(device_rows(&scan, &ids(&[]), &[]).len(), 4);

        // A Wi-Fi entry known to be another cable's device is not taken.
        let mut scan = two_ipads();
        scan.wifi[1].name = "Anna's iPad".into();
        let rows = device_rows(&scan, &ids(&[("BBB222", "ID-B")]), &[]);
        assert!(rows[0].wifi.is_none());
    }

    #[test]
    fn picked_devices_stay_listed_and_same_names_are_told_apart() {
        let scan = ScanResult {
            usb: vec![usb("AAA111", None), usb("BBB222", None)],
            wifi: vec![wifi("ID-C", "iPad", "192.168.1.90:9000")],
            usb_error: None,
        };
        let rows = device_rows(&scan, &ids(&[]), &[picked("usb:GONE99"), picked("usb:AAA111")]);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["iPad (…AAA111)", "iPad (…BBB222)", "iPad (192.168.1.90)", "saved usb:GONE99"]);
        assert!(rows[3].usb.is_none() && rows[3].wifi.is_none());
    }

    #[test]
    fn a_pick_is_found_under_each_of_the_devices_names() {
        let known = ids(&[("AAA111", "ID-A")]);
        let rows = device_rows(&two_ipads(), &known, &[]);
        assert_eq!(row_of(&rows, &known, "usb:AAA111"), Some(0));
        assert_eq!(row_of(&rows, &known, "id-a"), Some(0));
        assert_eq!(row_of(&rows, &known, "ID-B"), Some(2));
        assert_eq!(row_of(&rows, &known, "usb:NOPE"), None);

        // The cable is pulled: the pick by cable is the Wi-Fi row now.
        let mut scan = two_ipads();
        scan.usb.remove(0);
        let rows = device_rows(&scan, &known, &[]);
        let i = row_of(&rows, &known, "usb:AAA111").unwrap();
        assert_eq!(rows[i].key, "ID-A");
        // And a pick by Wi-Fi id is the cabled row even when the device is
        // not advertised.
        let mut scan = two_ipads();
        scan.wifi.remove(0);
        let rows = device_rows(&scan, &known, &[]);
        assert_eq!(row_of(&rows, &known, "ID-A"), Some(0));
    }

    #[test]
    fn the_cable_is_dialed_first_then_wifi_as_far_as_allowed() {
        let known = ids(&[("AAA111", "ID-A")]);
        let rows = device_rows(&two_ipads(), &known, &[]);
        let dial = |connection, to: &str| dial_target(&rows, &known, &[], connection, to);
        // On both: the cable, whichever name it was picked by.
        assert_eq!(dial(Connection::Auto, "ID-A").as_deref(), Some("usb:AAA111"));
        assert_eq!(dial(Connection::Usb, "usb:AAA111").as_deref(), Some("usb:AAA111"));
        assert_eq!(dial(Connection::Wifi, "usb:AAA111").as_deref(), Some("192.168.1.87:9000"));
        // Wi-Fi only (row 3 is ID-B, never seen on a cable).
        assert_eq!(dial(Connection::Auto, "ID-B").as_deref(), Some("192.168.1.88:9000"));
        assert_eq!(dial(Connection::Usb, "ID-B"), None);

        // Cable pulled: over to Wi-Fi, unless only the cable is allowed.
        let mut scan = two_ipads();
        scan.usb.remove(0);
        let rows = device_rows(&scan, &known, &[]);
        let dial = |connection, to: &str| dial_target(&rows, &known, &[], connection, to);
        assert_eq!(dial(Connection::Auto, "usb:AAA111").as_deref(), Some("192.168.1.87:9000"));
        assert_eq!(dial(Connection::Usb, "usb:AAA111").as_deref(), Some("usb:AAA111"));
    }

    #[test]
    fn a_device_that_is_away_is_dialed_where_it_was_last_seen() {
        let known = ids(&[("AAA111", "ID-A")]);
        let saved = [picked("usb:AAA111"), picked("ID-Z")];
        let rows = device_rows(&ScanResult::default(), &known, &saved);
        let seen = [("id-a".to_string(), "192.168.1.87:9000".to_string())];
        let dial = |connection, to: &str| dial_target(&rows, &known, &seen, connection, to);
        assert_eq!(dial(Connection::Auto, "usb:AAA111").as_deref(), Some("192.168.1.87:9000"));
        assert_eq!(dial(Connection::Usb, "usb:AAA111").as_deref(), Some("usb:AAA111"));
        // Never seen: by its own name where a lookup is allowed.
        assert_eq!(dial(Connection::Auto, "ID-Z").as_deref(), Some("ID-Z"));
        assert_eq!(dial(Connection::Wifi, "ID-Z"), None);
        assert_eq!(dial(Connection::Usb, "ID-Z"), None);
    }
}
