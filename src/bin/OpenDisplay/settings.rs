//! The tray app's settings (`%APPDATA%\\OpenDisplay\\settings.json`) and the sessions they ask for.

use super::*;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DisplayMode {
    #[default]
    Extend,
    Mirror,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Connection {
    #[default]
    Auto,
    Usb,
    Wifi,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum BatterySaver {
    #[default]
    Off,
    On,
    /// On while the PC runs on battery or Windows' energy saver is on.
    Auto,
}

/// Running on battery, or Windows' battery/energy saver is on.
pub(crate) fn on_battery() -> bool {
    let mut ps = windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
    let ok = unsafe { windows::Win32::System::Power::GetSystemPowerStatus(&mut ps).is_ok() };
    ok && (ps.ACLineStatus == 0 || ps.SystemStatusFlag == 1)
}

/// The screens offered in the Mirror submenu the last time it was built
/// (monitor device paths), so a menu command can be mapped back to one.
pub(crate) static MIRROR_CHOICES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// The real (non-virtual) screens: (device path, label for the menu).
pub(crate) fn mirror_screens() -> Vec<(String, String)> {
    display::monitors()
        .into_iter()
        .filter(|m| !display::looks_virtual(m) && !m.device_path.is_empty())
        .map(|m| {
            let name = if m.friendly.is_empty() { m.device_name.trim_start_matches(r"\\.\").to_string() } else { m.friendly.clone() };
            let (w, h) = m.size();
            let main = if m.primary { ", main" } else { "" };
            (m.device_path.clone(), format!("{name} ({w}x{h}{main})"))
        })
        .collect()
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) display: DisplayMode,
    /// With `Mirror`: the device path of the screen to mirror, or the main screen.
    pub(crate) mirror_screen: Option<String>,
    /// Its name for the status text.
    pub(crate) mirror_label: String,
    pub(crate) connection: Connection,
    /// The devices picked in the window, each streamed to at the same time.
    /// Empty: whichever single device is found.
    pub(crate) devices: Vec<SavedDevice>,
    /// The receiver id each cabled device (by serial) announced: tells
    /// which Wi-Fi entry is the same device.
    pub(crate) install_ids: BTreeMap<String, String>,
    /// Which of the virtual display driver's monitors each device uses (by
    /// `SavedDevice::to` and the device's other names). Kept for good, so
    /// that a device keeps its place in Windows' display arrangement.
    pub(crate) screens: BTreeMap<String, usize>,
    /// The display size picked for a device (by the same names as `screens`),
    /// as in the Mac app. Without one: Default.
    pub(crate) sizes: BTreeMap<String, DisplaySize>,
    /// Run the devices' screens at all of their pixels: sharp, but Windows
    /// then lays them out far larger than they are. Off: at the size they
    /// look like (`ScalePolicy::Points`).
    pub(crate) full_resolution: bool,
    pub(crate) battery_saver: BatterySaver,
    pub(crate) log_file: bool,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedDevice {
    /// A `--to` value: `usb:<serial>`, or a receiver's Bonjour id/name.
    pub(crate) to: String,
    /// Its name for the status text and the device list.
    pub(crate) label: String,
}

/// One sender session the controller should be running.
#[derive(Clone)]
pub(crate) struct SessionSpec {
    /// The device's `SavedDevice::to`, or `AUTO_KEY`.
    pub(crate) key: String,
    /// Changes when the session has to be restarted.
    pub(crate) signature: String,
    pub(crate) config: RunConfig,
}

/// The session that takes whichever device is found.
pub(crate) const AUTO_KEY: &str = "auto";

pub(crate) fn data_dir(var: &str) -> PathBuf {
    let base = std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("OpenDisplay")
}

pub(crate) fn settings_path() -> PathBuf {
    data_dir("APPDATA").join("settings.json")
}

pub(crate) fn log_path() -> PathBuf {
    data_dir("LOCALAPPDATA").join("opendisplay.log")
}

impl Settings {
    pub(crate) fn load() -> Self {
        std::fs::read(settings_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save(&self) {
        let p = settings_path();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        if let Ok(j) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(p, j);
        }
    }

    pub(crate) fn saver_active(&self) -> bool {
        match self.battery_saver {
            BatterySaver::Off => false,
            BatterySaver::On => true,
            BatterySaver::Auto => on_battery(),
        }
    }

    /// The sessions to run: one per picked device, or the automatic one.
    /// `target` says where to dial a picked device right now; a device that
    /// cannot be reached the allowed way gets no session.
    pub(crate) fn sessions(&self, target: impl Fn(&str) -> Option<String>) -> Vec<SessionSpec> {
        let base = RunConfig {
            battery_saver: self.saver_active(),
            display: match self.display {
                DisplayMode::Extend => "auto".into(),
                DisplayMode::Mirror => match &self.mirror_screen {
                    Some(path) => format!("path:{path}"),
                    None => "primary".into(),
                },
            },
            ..RunConfig::default()
        };
        let spec = |key: &str, to: Option<String>| {
            let screen = self.screens.get(key).copied();
            let size = self.sizes.get(key).copied().unwrap_or_default();
            let rule = if self.full_resolution { ScalePolicy::Mac } else { ScalePolicy::Points(DisplaySize::Default) };
            let mut desktop = base.desktop;
            desktop.scale = rule.with_size(size).unwrap_or(rule);
            SessionSpec {
                key: key.to_string(),
                signature: format!("{to:?} {} {} {screen:?} {:?}", base.display, base.battery_saver, desktop.scale),
                config: RunConfig { to, screen, desktop, ..base.clone() },
            }
        };
        if self.devices.is_empty() {
            let to = match self.connection {
                Connection::Auto => None,
                Connection::Usb => Some("usb".into()),
                Connection::Wifi => Some("wifi".into()),
            };
            return vec![spec(AUTO_KEY, to)];
        }
        self.devices.iter().filter_map(|d| Some(spec(&d.to, Some(target(&d.to)?)))).collect()
    }

    /// Virtual screens needed: one per device that extends the desktop.
    pub(crate) fn screens_needed(&self) -> u32 {
        match self.display {
            DisplayMode::Extend => self.devices.len().max(1) as u32,
            DisplayMode::Mirror => 0,
        }
    }

    pub(crate) fn label_of(&self, key: &str) -> &str {
        self.devices.iter().find(|d| d.to == key).map_or("an iPad/iPhone", |d| d.label.as_str())
    }
}

