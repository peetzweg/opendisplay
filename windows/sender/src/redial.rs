//! Redial policy: when to look for the receiver again, and when the cable
//! may be tried again. No Windows API, so it unit-tests anywhere.

use std::net::SocketAddr;

/// Failed dials in a row after which the receiver is looked up again by its
/// Bonjour id. DHCP or a network change can give it another address, and
/// the one found at start would otherwise be redialed until a restart.
pub const REBROWSE_AFTER: u32 = 3;

/// Whether the dial that just failed, the `failures`th in a row, is when to
/// browse again: every [`REBROWSE_AFTER`]th.
pub fn rebrowse_due(failures: u32) -> bool {
    failures > 0 && failures.is_multiple_of(REBROWSE_AFTER)
}

/// The address receiver `id` answers at among `found` (Bonjour id, address)
/// when it is not `current`. Ids compare like `hello.id`, ignoring case.
pub fn moved(
    id: &str,
    current: Option<SocketAddr>,
    found: &[(Option<&str>, SocketAddr)],
) -> Option<SocketAddr> {
    found
        .iter()
        .find(|(fid, _)| fid.is_some_and(|f| f.eq_ignore_ascii_case(id)))
        .map(|&(_, addr)| addr)
        .filter(|&addr| Some(addr) != current)
}

/// Whether to try the cable when dialing a receiver found on Bonjour. Once
/// the cable reached another device than that receiver it is skipped, until
/// the devices on it change: that device unplugged, or another plugged in.
#[derive(Debug, Default)]
pub struct UsbGate {
    /// The cable's devices when it reached the wrong one; `None`: open.
    blocked_at: Option<Vec<String>>,
}

impl UsbGate {
    pub fn block(&mut self, mut devices: Vec<String>) {
        devices.sort();
        self.blocked_at = Some(devices);
    }

    pub fn is_blocked(&self) -> bool {
        self.blocked_at.is_some()
    }

    /// Whether this dial may use the cable. `devices` lists what is on the
    /// cable now; it is only asked while blocked.
    pub fn allows(&mut self, devices: impl FnOnce() -> Vec<String>) -> bool {
        let Some(then) = &self.blocked_at else {
            return true;
        };
        let mut now = devices();
        now.sort();
        if now == *then {
            return false;
        }
        self.blocked_at = None;
        true
    }
}

/// After the receiver said `closing` (§6.1, §8.2) it is not dialed, not even
/// to look, until it is confirmed gone and back, as the Mac sender
/// reconnects: its Bonjour service missing from two browses in a row and
/// then announced again, or a device on the cable unplugged and one plugged
/// in. (Connecting again by hand starts a new run.)
#[derive(Debug)]
pub struct AfterClosing {
    /// Its `hello.id`, to look for on Bonjour.
    pub id: Option<String>,
    /// The cable device it was reached on (see `discover::cable_serials`).
    device: Option<String>,
    unplugged: bool,
    misses: u32,
}

/// Browses in a row without the receiver that confirm it is gone: one can
/// miss an announcement.
const GONE_AFTER_MISSES: u32 = 2;

impl AfterClosing {
    pub fn new(id: Option<String>, device: Option<String>) -> Self {
        Self {
            id,
            device,
            unplugged: false,
            misses: 0,
        }
    }

    /// Whether to dial again. `cable`: the cable's devices now (stable
    /// keys); `seen`: whether a browse just found the receiver (`None`: not
    /// looked). Only the receiver's own device counts: unplugged, then
    /// plugged in again.
    pub fn back(&mut self, cable: &[String], seen: Option<bool>) -> bool {
        if let Some(d) = &self.device {
            let here = cable.iter().any(|c| c.eq_ignore_ascii_case(d));
            if here && self.unplugged {
                return true;
            }
            self.unplugged |= !here;
        }
        match seen {
            Some(false) => self.misses += 1,
            Some(true) if self.misses >= GONE_AFTER_MISSES => return true,
            Some(true) => self.misses = 0,
            None => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    fn usb(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_closed_receiver_is_dialed_once_it_is_confirmed_gone_and_back() {
        let mut after = AfterClosing::new(Some("A".into()), None);
        // Still advertised (the app quit is not withdrawn yet), or not looked.
        assert!(!after.back(&usb(&["usb:U3"]), Some(true)));
        assert!(!after.back(&usb(&["usb:U3"]), None));
        // One browse missed it: not proof it left.
        assert!(!after.back(&usb(&["usb:U3"]), Some(false)));
        assert!(!after.back(&usb(&["usb:U3"]), Some(true)));
        // Withdrawn twice in a row, then announced again: the app was opened.
        assert!(!after.back(&usb(&[]), Some(false)));
        assert!(!after.back(&usb(&["usb:U3"]), Some(false)));
        assert!(after.back(&usb(&["usb:U3"]), Some(true)));
    }

    #[test]
    fn only_the_closed_receivers_own_device_replugged_counts() {
        let mut after = AfterClosing::new(None, Some("usb:A1".into()));
        assert!(!after.back(&usb(&["usb:A1", "adb:B"]), None));
        // Another device unplugged and plugged in again says nothing.
        assert!(!after.back(&usb(&["usb:A1"]), None));
        assert!(!after.back(&usb(&["usb:A1", "adb:B"]), None));
        // Its own device, replugged at once or later.
        assert!(!after.back(&usb(&["adb:B"]), None));
        assert!(after.back(&usb(&["usb:a1", "adb:B"]), None));
        // Closed over Wi-Fi: the cable says nothing about it.
        let mut after = AfterClosing::new(None, None);
        assert!(!after.back(&usb(&[]), None));
        assert!(!after.back(&usb(&["usb:A1"]), None));
    }

    #[test]
    fn browses_again_every_third_failed_dial() {
        let due: Vec<u32> = (0..10).filter(|&f| rebrowse_due(f)).collect();
        assert_eq!(due, [3, 6, 9]);
    }

    #[test]
    fn finds_the_same_receiver_at_its_new_address() {
        let old = addr("192.168.1.20:9000");
        let new = addr("10.0.0.7:9000");
        let other = addr("192.168.1.30:9000");
        let found = [(Some("bbbb"), other), (None, old), (Some("AAAA"), new)];
        assert_eq!(moved("aaaa", Some(old), &found), Some(new));
        // Not found yet, or found where it was: keep dialing the old address.
        assert_eq!(moved("cccc", Some(old), &found), None);
        assert_eq!(moved("bbbb", Some(other), &found), None);
        // Found on the network after it started on the cable only.
        assert_eq!(moved("bbbb", None, &found), Some(other));
    }

    #[test]
    fn the_cable_stays_skipped_until_its_devices_change() {
        let mut gate = UsbGate::default();
        assert!(gate.allows(|| unreachable!("only asked while blocked")));
        gate.block(vec!["usb:7".into(), "adb:R5C".into()]);
        assert!(gate.is_blocked());
        // The same devices, in any order: still the wrong one.
        assert!(!gate.allows(|| vec!["adb:R5C".into(), "usb:7".into()]));
        // Replugged (usbmuxd gives it a new id) or unplugged: try again.
        assert!(gate.allows(|| vec!["usb:8".into(), "adb:R5C".into()]));
        assert!(!gate.is_blocked());
        gate.block(vec!["usb:8".into()]);
        assert!(gate.allows(Vec::new));
    }
}
