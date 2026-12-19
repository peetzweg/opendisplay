//! The devices the window lists, and which of them is streamed to how.
//!
//! As in the Mac app, a device is one row whether it is on the cable, on
//! the network or both, and the cable is preferred. A cabled device is
//! streamed to as soon as it is plugged in (plugging it in is the choice);
//! a device on the network only once the user connected it (`Chosen`).
//! Each device gets a run of its own. No Windows API here: the rules are
//! plain functions of what a scan found.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A receiver the user connected: streamed to wherever it shows up, until
/// they disconnect it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chosen {
    pub id: String,
    pub name: String,
}

/// A device on the cable: `usb:<udid>` or `adb:<serial>`
/// (`discover::cable_serials`).
#[derive(Clone, Debug, PartialEq)]
pub struct Cabled {
    pub key: String,
    /// Its own name ("Anna's iPad"), when the device told it.
    pub name: Option<String>,
    /// What to call it otherwise ("iPad").
    pub kind: String,
}

/// What a scan found.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Scan {
    pub cable: Vec<Cabled>,
    /// Receivers advertised on the network: (id, name).
    pub net: Vec<(String, String)>,
    /// Why iPhones and iPads on the cable cannot be listed.
    pub usb_error: Option<String>,
}

/// The tray menu's Connection choice.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Connection {
    #[default]
    Auto,
    Usb,
    Wifi,
}

/// One physical device.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    /// Its cable key, while it is plugged in.
    pub cable: Option<String>,
    /// Its receiver id (Bonjour `id`, equal to `hello.id`), when known.
    pub id: Option<String>,
    /// Advertised on the network now.
    pub on_net: bool,
}

impl Row {
    /// Whether `name` (a cable key or a receiver id) is this device.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn is(&self, name: &str) -> bool {
        self.cable.as_deref() == Some(name) || self.id.as_deref().is_some_and(|id| same(id, name))
    }

    /// The names this device goes by: its receiver id, its cable key.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.id.as_deref().into_iter().chain(self.cable.as_deref())
    }
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// "…" plus the last six characters: enough to tell two devices apart.
fn short(key: &str) -> String {
    let n = key.chars().count().saturating_sub(6);
    format!("…{}", key.chars().skip(n).collect::<String>())
}

/// One row per physical device, cabled ones first, then the network's,
/// then chosen receivers that are not seen. `learned` maps a cable key to
/// the receiver id that device announced when it was streamed to.
pub fn rows(scan: &Scan, learned: &BTreeMap<String, String>, chosen: &[Chosen]) -> Vec<Row> {
    let on_net = |id: &str| scan.net.iter().any(|(n, _)| same(n, id));
    let id_of = |c: &Cabled| -> Option<String> {
        if let Some(id) = learned.get(&c.key) {
            return Some(id.clone());
        }
        // Never streamed to over this cable: the receiver of the same name,
        // when exactly one cabled device and one receiver carry it and that
        // receiver is not known to be another cable's device. A wrong guess
        // streams nowhere: a run checks the id of whoever answers.
        let name = c.name.as_deref()?;
        let twins = scan
            .cable
            .iter()
            .filter(|o| o.name.as_deref() == Some(name));
        if twins.count() != 1 {
            return None;
        }
        let mut named = scan
            .net
            .iter()
            .filter(|(id, n)| n == name && !learned.values().any(|l| same(l, id)));
        let first = named.next()?;
        named.next().is_none().then(|| first.0.clone())
    };
    let mut rows: Vec<Row> = Vec::new();
    for c in &scan.cable {
        let id = id_of(c);
        let net_name = id.as_deref().and_then(|id| {
            let known = scan.net.iter().map(|(i, n)| (i, n));
            let chosen = chosen.iter().map(|c| (&c.id, &c.name));
            known
                .chain(chosen)
                .find(|(i, _)| same(i, id))
                .map(|(_, n)| n.clone())
        });
        rows.push(Row {
            name: c
                .name
                .clone()
                .or(net_name)
                .unwrap_or_else(|| c.kind.clone()),
            cable: Some(c.key.clone()),
            on_net: id.as_deref().is_some_and(on_net),
            id,
        });
    }
    let listed = |rows: &[Row], id: &str| {
        rows.iter()
            .any(|r| r.id.as_deref().is_some_and(|i| same(i, id)))
    };
    for (id, name) in &scan.net {
        if !listed(&rows, id) {
            rows.push(Row {
                name: name.clone(),
                cable: None,
                id: Some(id.clone()),
                on_net: true,
            });
        }
    }
    for c in chosen {
        if !listed(&rows, &c.id) {
            rows.push(Row {
                name: c.name.clone(),
                cable: None,
                id: Some(c.id.clone()),
                on_net: false,
            });
        }
    }
    // Tell devices with the same name apart.
    let names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
    for r in &mut rows {
        if names.iter().filter(|n| **n == r.name).count() > 1
            && let Some(tail) = r.cable.as_deref().or(r.id.as_deref())
        {
            r.name = format!("{} ({})", r.name, short(tail));
        }
    }
    rows
}

/// How one run reaches its device: `RunConfig::to`, `receiver` and `cable`.
#[derive(Clone, Debug, PartialEq)]
pub struct Dial {
    /// What the run is known by while it lasts: the row's receiver id for a
    /// chosen receiver, else its cable key.
    pub key: String,
    pub to: Option<&'static str>,
    pub receiver: Option<String>,
    pub cable: Option<String>,
}

/// The runs for `rows`: one per device that is to be streamed to and can
/// be reached the way `connection` allows.
///
/// * A chosen receiver: its cable when it has one (known from `learned`, or
///   plugged in now), else the network. Never "whatever is on the cable":
///   that would take another run's device from it.
/// * Any other cabled device: its cable only, like a sender without a
///   chosen receiver. Not the ones in `off` (disconnected by the user).
pub fn dials(
    rows: &[Row],
    learned: &BTreeMap<String, String>,
    chosen: &[Chosen],
    off: &[String],
    connection: Connection,
) -> Vec<Dial> {
    let mut out = Vec::new();
    for r in rows {
        if r.names().any(|n| off.iter().any(|o| same(o, n))) {
            continue;
        }
        let picked =
            r.id.as_deref()
                .filter(|id| chosen.iter().any(|c| same(&c.id, id)));
        let Some(id) = picked else {
            if let (Some(cable), true) = (&r.cable, connection != Connection::Wifi) {
                out.push(Dial {
                    key: cable.clone(),
                    to: Some("usb"),
                    receiver: None,
                    cable: Some(cable.clone()),
                });
            }
            continue;
        };
        // Its cable also while it is unplugged: the run then waits for it
        // there and on the network, without being started again.
        let known = learned
            .iter()
            .find(|(_, l)| same(l, id))
            .map(|(c, _)| c.clone());
        let cable = r.cable.clone().or(known);
        let to = match (connection, &cable) {
            (Connection::Auto, Some(_)) => None,
            (Connection::Auto | Connection::Wifi, _) => Some("wifi"),
            (Connection::Usb, Some(_)) => Some("usb"),
            (Connection::Usb, None) => continue,
        };
        out.push(Dial {
            key: id.to_string(),
            to,
            receiver: Some(id.to_string()),
            cable: cable.filter(|_| connection != Connection::Wifi),
        });
    }
    out
}

/// The virtual monitor each device takes when it is free, so that a device
/// keeps its place on the desktop whichever connects first: the lowest
/// number no device has, kept under every name the device goes by. True if
/// `slots` changed.
pub fn assign_slots(rows: &[Row], slots: &mut BTreeMap<String, usize>) -> bool {
    let mut changed = false;
    for r in rows {
        let slot = r
            .names()
            .find_map(|n| slots.get(n).copied())
            .unwrap_or_else(|| (0..).find(|n| !slots.values().any(|s| s == n)).unwrap_or(0));
        for n in r.names() {
            changed |= slots.insert(n.to_string(), slot) != Some(slot);
        }
    }
    changed
}

/// What the app does about display sizes the driver lacks (a device's
/// screen runs at the nearest size Windows found instead).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MissingSizes {
    /// Nothing: none is missing, or the driver has no room for them.
    Nothing,
    /// A note with a button. Adding sizes takes an administrator prompt and
    /// restarts every virtual screen, so only the user starts it.
    Note,
    /// Ask for the administrator prompt now: the user just chose a display
    /// size (or real size) that needs sizes they were not asked for before.
    Ask,
}

/// `missing`: the sizes the screens lack; `room`: the driver can take them;
/// `just_chosen`: the user picked a size moments ago; `asked`: sizes asked
/// for before (a declined prompt is not repeated on its own).
pub fn missing_sizes(
    missing: &[(u32, u32)],
    room: bool,
    just_chosen: bool,
    asked: &[(u32, u32)],
) -> MissingSizes {
    if missing.is_empty() || !room {
        MissingSizes::Nothing
    } else if just_chosen && missing.iter().any(|m| !asked.contains(m)) {
        MissingSizes::Ask
    } else {
        MissingSizes::Note
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cabled(key: &str, name: Option<&str>) -> Cabled {
        Cabled {
            key: key.into(),
            name: name.map(str::to_owned),
            kind: "iPad".into(),
        }
    }

    fn learned(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(c, i)| (c.to_string(), i.to_string()))
            .collect()
    }

    fn chosen(id: &str) -> Chosen {
        Chosen {
            id: id.into(),
            name: format!("chosen {id}"),
        }
    }

    /// Two iPads on the cable and on the network, where both are "iPad".
    fn two_ipads() -> Scan {
        Scan {
            cable: vec![
                cabled("usb:AAA111", Some("Anna's iPad")),
                cabled("usb:BBB222", Some("Anna's iPad mini")),
            ],
            net: vec![
                ("ID-A".into(), "iPad".into()),
                ("ID-B".into(), "iPad (2)".into()),
            ],
            usb_error: None,
        }
    }

    #[test]
    fn a_cabled_device_and_its_network_entry_are_one_row() {
        let known = learned(&[("usb:AAA111", "ID-A"), ("usb:BBB222", "id-b")]);
        let rows = rows(&two_ipads(), &known, &[]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Anna's iPad");
        assert_eq!(rows[0].id.as_deref(), Some("ID-A"));
        assert!(rows[0].on_net && rows[1].on_net, "ids compare without case");
    }

    #[test]
    fn devices_that_were_never_streamed_to_are_joined_only_by_an_unambiguous_name() {
        // The network names differ from the cable's: four rows.
        let all = rows(&two_ipads(), &learned(&[]), &[]);
        assert_eq!(all.len(), 4);
        assert!(all[..2].iter().all(|r| r.cable.is_some() && r.id.is_none()));
        assert!(all[2..].iter().all(|r| r.cable.is_none() && r.on_net));

        let mut scan = two_ipads();
        scan.net[0].1 = "Anna's iPad".into();
        let joined = rows(&scan, &learned(&[]), &[]);
        assert_eq!(joined.len(), 3);
        assert_eq!(joined[0].id.as_deref(), Some("ID-A"));

        // Two cabled devices of that name: which one is it? Neither.
        scan.cable[1].name = Some("Anna's iPad".into());
        assert_eq!(rows(&scan, &learned(&[]), &[]).len(), 4);

        // A receiver known to be another cable's device is not taken.
        let mut scan = two_ipads();
        scan.net[1].1 = "Anna's iPad".into();
        let other = rows(&scan, &learned(&[("usb:BBB222", "ID-B")]), &[]);
        assert_eq!(other[0].id, None);
    }

    #[test]
    fn chosen_receivers_stay_listed_and_same_names_are_told_apart() {
        let scan = Scan {
            cable: vec![cabled("usb:AAA111", None), cabled("usb:BBB222", None)],
            net: vec![("ID-C".into(), "Studio".into())],
            usb_error: None,
        };
        let rows = rows(&scan, &learned(&[]), &[chosen("ID-GONE")]);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "iPad (…AAA111)",
                "iPad (…BBB222)",
                "Studio",
                "chosen ID-GONE"
            ]
        );
        assert!(!rows[3].on_net && rows[3].cable.is_none());
    }

    #[test]
    fn every_cabled_device_gets_a_run_of_its_own() {
        let rows = rows(&two_ipads(), &learned(&[]), &[]);
        let runs = dials(&rows, &learned(&[]), &[], &[], Connection::Auto);
        // The two cabled ones; nobody chose a receiver on the network.
        assert_eq!(runs.len(), 2);
        for (run, key) in runs.iter().zip(["usb:AAA111", "usb:BBB222"]) {
            assert_eq!(run.key, key);
            assert_eq!((run.to, run.receiver.as_deref()), (Some("usb"), None));
            assert_eq!(
                run.cable.as_deref(),
                Some(key),
                "never whatever is on the cable"
            );
        }
        // Wi-Fi only: the cable is not used, and nothing is chosen.
        assert!(dials(&rows, &learned(&[]), &[], &[], Connection::Wifi).is_empty());
        // Disconnected by the user: the other one still streams.
        let off = ["usb:AAA111".to_string()];
        let runs = dials(&rows, &learned(&[]), &[], &off, Connection::Auto);
        assert_eq!(
            runs.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(),
            ["usb:BBB222"]
        );
    }

    #[test]
    fn a_chosen_receiver_takes_its_cable_first_then_the_network() {
        let known = learned(&[("usb:AAA111", "ID-A")]);
        let picks = [chosen("id-a"), chosen("ID-B")];
        let run = |scan: &Scan, connection| {
            let rows = rows(scan, &known, &picks);
            dials(&rows, &known, &picks, &[], connection)
        };
        let runs = run(&two_ipads(), Connection::Auto);
        // Its cable and the network, one run: a receiver takes the newest
        // connection, so a second run would take it from the first.
        assert_eq!(runs[0].key, "ID-A");
        assert_eq!(
            (runs[0].to, runs[0].cable.as_deref()),
            (None, Some("usb:AAA111"))
        );
        // The mini is not chosen: its cable alone.
        assert_eq!(
            (runs[1].key.as_str(), runs[1].to),
            ("usb:BBB222", Some("usb"))
        );
        // ID-B is chosen and has no cable of its own: the network only.
        assert_eq!(
            (runs[2].key.as_str(), runs[2].to, &runs[2].cable),
            ("ID-B", Some("wifi"), &None)
        );
        assert_eq!(runs.len(), 3);

        // The cable is pulled: the same run, so it is not started again.
        let mut pulled = two_ipads();
        pulled.cable.remove(0);
        assert_eq!(run(&pulled, Connection::Auto)[1], runs[0]);

        // USB only: a chosen receiver without a known cable has no run.
        let usb = run(&two_ipads(), Connection::Usb);
        assert_eq!(
            usb.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(),
            ["ID-A", "usb:BBB222"]
        );
        assert_eq!(usb[0].to, Some("usb"));
        // Wi-Fi only: chosen receivers alone, off the cable.
        let wifi = run(&two_ipads(), Connection::Wifi);
        assert!(
            wifi.iter()
                .all(|d| d.to == Some("wifi") && d.cable.is_none())
        );
        assert_eq!(
            wifi.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(),
            ["ID-A", "ID-B"]
        );
    }

    #[test]
    fn a_receiver_streamed_over_wi_fi_moves_onto_its_cable_once_identified() {
        // Chosen on Wi-Fi as "iPad"; on the cable it calls itself "Anna's iPad".
        let scan = Scan {
            cable: vec![cabled("usb:AAA111", Some("Anna's iPad"))],
            net: vec![("ID-A".into(), "iPad".into())],
            usb_error: None,
        };
        let picks = [chosen("ID-A")];
        let none = learned(&[]);
        let before = dials(
            &rows(&scan, &none, &picks),
            &none,
            &picks,
            &[],
            Connection::Auto,
        );
        assert_eq!(
            before.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(),
            ["usb:AAA111", "ID-A"]
        );
        // Its first hello on the cable says who it is: one row, one run,
        // the cable first.
        let known = learned(&[("usb:AAA111", "ID-A")]);
        let rows = rows(&scan, &known, &picks);
        assert_eq!(rows.len(), 1);
        let after = dials(&rows, &known, &picks, &[], Connection::Auto);
        assert_eq!(after.len(), 1);
        assert_eq!(
            (
                after[0].key.as_str(),
                after[0].to,
                after[0].cable.as_deref()
            ),
            ("ID-A", None, Some("usb:AAA111"))
        );
    }

    #[test]
    fn a_device_disconnected_by_either_name_has_no_run() {
        let known = learned(&[("usb:AAA111", "ID-A")]);
        let rows = rows(&two_ipads(), &known, &[]);
        for name in ["usb:AAA111", "id-a"] {
            let runs = dials(&rows, &known, &[], &[name.to_string()], Connection::Auto);
            assert!(runs.iter().all(|d| d.key != "usb:AAA111"), "{name}");
        }
    }

    #[test]
    fn the_administrator_prompt_only_follows_a_choice() {
        let size = [(2400, 1080), (1080, 2400)];
        // A device of a size the driver lacks connects: a note, no prompt.
        assert_eq!(missing_sizes(&size, true, false, &[]), MissingSizes::Note);
        // Right after the user picked a size: asked, once.
        assert_eq!(missing_sizes(&size, true, true, &[]), MissingSizes::Ask);
        assert_eq!(
            missing_sizes(&size, true, true, &size),
            MissingSizes::Note,
            "declined before"
        );
        // Nothing missing, or past the driver's limit: nothing to offer.
        assert_eq!(missing_sizes(&[], true, true, &[]), MissingSizes::Nothing);
        assert_eq!(
            missing_sizes(&size, false, true, &[]),
            MissingSizes::Nothing
        );
    }

    #[test]
    fn a_device_keeps_its_virtual_monitor() {
        let known = learned(&[("usb:AAA111", "ID-A")]);
        let mut slots = BTreeMap::new();
        // The mini alone first: it gets the first monitor.
        let mut mini = two_ipads();
        mini.cable.remove(0);
        mini.net.clear();
        assert!(assign_slots(&rows(&mini, &known, &[]), &mut slots));
        assert_eq!(slots.get("usb:BBB222"), Some(&0));
        // Then both: the iPad gets the next one, under both its names.
        assert!(assign_slots(&rows(&two_ipads(), &known, &[]), &mut slots));
        assert_eq!(
            (slots["usb:BBB222"], slots["usb:AAA111"], slots["ID-A"]),
            (0, 1, 1)
        );
        // Unplugged, the iPad is still found by its receiver id.
        let mut pulled = two_ipads();
        pulled.cable.remove(0);
        assert!(!assign_slots(&rows(&pulled, &known, &[]), &mut slots));
        assert_eq!(slots["ID-A"], 1);
    }
}
