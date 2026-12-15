//! Where the user put the virtual screens on the desktop, remembered.
//!
//! Windows places a monitor that joins the desktop to the right of the
//! others, and a virtual screen joins anew with every session: without
//! this, a device the user moved below or to the left is back on the right
//! the next time it connects. The Mac sender keeps the same memory
//! (`Mac/DisplayArrangement.swift`).
//!
//! A place belongs to a topology: the monitors on the desktop at the time,
//! since the same screen sits elsewhere next to two monitors than next to
//! one. It is given back together with the screen's mode, in the same
//! change of the display configuration (`display::set_modes`), and only to
//! a screen of the size it had. No Windows API here.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// A screen's top left corner and its size, in desktop pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// The virtual screens' places, by monitor device path.
pub type Places = BTreeMap<String, Place>;

/// The places of every topology seen, as kept in `screens.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Layouts(BTreeMap<String, Places>);

/// What names a topology: the device paths of the desktop's monitors,
/// whatever order and case Windows gives them in.
pub fn topology<'a>(paths: impl IntoIterator<Item = &'a str>) -> String {
    let mut all: Vec<String> = paths.into_iter().map(str::to_ascii_lowercase).collect();
    all.sort();
    all.dedup();
    all.join("|")
}

impl Layouts {
    /// Where the screen at `path` was put in `topology`, if it had this size.
    ///
    /// Screens join one after the other, so a screen is first on the
    /// desktop without the ones still to come. It then takes its place
    /// among the smallest remembered set of monitors that has all of the
    /// present ones: it is never somewhere else in between, where Windows
    /// would put its windows back onto the wrong screen.
    pub fn place(&self, topology: &str, path: &str, size: (u32, u32)) -> Option<(i32, i32)> {
        let path = path.to_ascii_lowercase();
        let at = |places: &Places| {
            let p = places.get(&path)?;
            ((p.width, p.height) == size).then_some((p.x, p.y))
        };
        if let Some(places) = self.0.get(topology) {
            return at(places);
        }
        let present: Vec<&str> = topology.split('|').collect();
        let count = |t: &str| t.split('|').count();
        self.0
            .iter()
            .filter(|(t, _)| present.iter().all(|p| t.split('|').any(|m| m == *p)))
            .min_by_key(|(t, _)| count(t))
            .and_then(|(_, places)| at(places))
    }

    /// Keep `places` for `topology`. True if that changed anything.
    pub fn keep(&mut self, topology: &str, places: &Places) -> bool {
        let places: Places = places
            .iter()
            .map(|(path, p)| (path.to_ascii_lowercase(), *p))
            .collect();
        if self.0.get(topology) == Some(&places) {
            return false;
        }
        self.0.insert(topology.to_string(), places);
        true
    }
}

/// Tells a move by the user from the changes this app and Windows make:
/// the user's is the one that happens while nothing else does.
#[derive(Default)]
pub struct Tracker {
    seen: Option<(String, Places)>,
}

impl Tracker {
    /// The desktop now: its topology and the virtual screens' places.
    /// `settling`: this app changed the display configuration a moment ago
    /// (a screen joined or left, a mode was set), and Windows may still be
    /// rearranging. Returns the places to keep: the screens moved, in the
    /// same topology, while nothing was settling.
    pub fn observe(&mut self, topology: &str, places: &Places, settling: bool) -> Option<Places> {
        let before = self.seen.replace((topology.to_string(), places.clone()));
        let (was, old) = before?;
        (!settling && was == topology && old != *places && !places.is_empty())
            .then(|| places.clone())
    }
}

/// `%APPDATA%\OpenDisplay\screens.json`.
fn file() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("OpenDisplay").join("screens.json")
}

pub fn load() -> Layouts {
    std::fs::read(file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save(layouts: &Layouts) {
    let path = file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match serde_json::to_vec_pretty(layouts) {
        Ok(json) => {
            if let Err(e) = std::fs::write(&path, json) {
                tracing::warn!("saving {}: {e}", path.display());
            }
        }
        Err(e) => tracing::warn!("saving the screen arrangement: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: &str = r"\\?\DISPLAY#AOC#1";
    const IPAD: &str = r"\\?\DISPLAY#MTT1337#A";
    const MINI: &str = r"\\?\DISPLAY#MTT1337#B";

    fn at(x: i32, y: i32, width: u32, height: u32) -> Place {
        Place {
            x,
            y,
            width,
            height,
        }
    }

    fn places(list: &[(&str, Place)]) -> Places {
        list.iter().map(|(p, at)| (p.to_string(), *at)).collect()
    }

    #[test]
    fn a_place_belongs_to_the_monitors_it_was_given_among() {
        let both = topology([MAIN, IPAD, MINI]);
        // The order and the case Windows lists them in do not matter.
        assert_eq!(both, topology([&MINI.to_lowercase(), MAIN, IPAD, MAIN]));
        let one = topology([MAIN, IPAD]);
        assert_ne!(both, one);

        let mut all = Layouts::default();
        let stacked = places(&[
            (IPAD, at(2560, 0, 810, 1080)),
            (MINI, at(2560, 1080, 1024, 768)),
        ]);
        assert!(all.keep(&both, &stacked));
        assert!(!all.keep(&both, &stacked), "nothing new");
        assert_eq!(all.place(&both, MINI, (1024, 768)), Some((2560, 1080)));
        assert_eq!(
            all.place(&both, &MINI.to_lowercase(), (1024, 768)),
            Some((2560, 1080))
        );
        // Alone next to the main screen it was never placed: it is where
        // it will be once the other one has joined.
        assert_eq!(all.place(&one, IPAD, (810, 1080)), Some((2560, 0)));
        let mini_first = topology([MAIN, MINI]);
        assert_eq!(
            all.place(&mini_first, MINI, (1024, 768)),
            Some((2560, 1080))
        );
        // Once it was placed alone, that counts.
        assert!(all.keep(&one, &places(&[(IPAD, at(-810, 0, 810, 1080))])));
        assert_eq!(all.place(&one, IPAD, (810, 1080)), Some((-810, 0)));
        // A set of monitors that was never seen with all the present ones.
        let other = topology([r"\\?\DISPLAY#DELL#2", IPAD]);
        assert_eq!(all.place(&other, IPAD, (810, 1080)), None);
        // At another size (a display size was chosen) the place is void.
        assert_eq!(all.place(&both, MINI, (2048, 1536)), None);
        // It survives the file.
        let json = serde_json::to_string(&all).unwrap();
        assert_eq!(serde_json::from_str::<Layouts>(&json).unwrap(), all);
    }

    #[test]
    fn only_a_move_by_the_user_is_kept() {
        let both = topology([MAIN, IPAD, MINI]);
        let row = places(&[
            (IPAD, at(3584, 0, 810, 1080)),
            (MINI, at(2560, 0, 1024, 768)),
        ]);
        let stacked = places(&[
            (IPAD, at(2560, 0, 810, 1080)),
            (MINI, at(2560, 1080, 1024, 768)),
        ]);
        let mut t = Tracker::default();
        // The first look, and looks that find nothing moved.
        assert_eq!(t.observe(&both, &row, false), None);
        assert_eq!(t.observe(&both, &row, false), None);
        // The user drags the screens in Settings.
        assert_eq!(t.observe(&both, &stacked, false), Some(stacked.clone()));
        assert_eq!(t.observe(&both, &stacked, false), None);
        // A screen leaves: Windows moves the other, nobody chose that.
        let one = topology([MAIN, IPAD]);
        let alone = places(&[(IPAD, at(2560, 0, 810, 1080))]);
        assert_eq!(t.observe(&one, &alone, true), None);
        // It joins again and Windows lines them up, while this app is
        // still putting them back.
        assert_eq!(t.observe(&both, &row, true), None);
        assert_eq!(t.observe(&both, &stacked, true), None);
        assert_eq!(t.observe(&both, &stacked, false), None);
        // No virtual screen on the desktop: nothing to keep.
        assert_eq!(t.observe(&both, &Places::new(), false), None);
    }
}
