//! Which decoder path plays the stream, in what order the paths are tried, and what the receiver
//! may announce for each. Portable: the Win32 side (`mf`, `video`) builds what this picks.

/// Where H.264 is decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// The Media Foundation decoder on the GPU of the i-th candidate adapter (the adapter driving
    /// the receiver's monitor first), presented from that same device with no copy.
    Hardware(usize),
    /// The same decoder on the CPU, each picture uploaded to the first adapter for presenting.
    Software,
}

/// The largest stream the software path asks for. Not measured: a conservative guess that the
/// inbox decoder sustains 1080p60 on the CPUs this receiver targets (a field report saw an
/// 8th-gen U-series laptop fall far behind at 1440p60). Hardware keeps the configured limit.
pub const SOFTWARE_MAX: (u32, u32) = (1920, 1080);

/// The `maxEncodeWide`/`maxEncodeHigh` to announce (landscape; `net::hello` turns it for a
/// portrait panel): the configured limit, capped at [`SOFTWARE_MAX`] while decoding in software.
pub fn ceiling(software: bool, configured: (u32, u32)) -> (u32, u32) {
    if software {
        (
            configured.0.min(SOFTWARE_MAX.0),
            configured.1.min(SOFTWARE_MAX.1),
        )
    } else {
        configured
    }
}

/// The diagnostic `decoder` setting: None (automatic), `"software"`, or text from an adapter's
/// name (case ignored) to decode on that adapter only. Err if no adapter matches.
pub fn forced(setting: Option<&str>, adapters: &[String]) -> Result<Option<Path>, String> {
    let Some(s) = setting.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if s.eq_ignore_ascii_case("software") {
        return Ok(Some(Path::Software));
    }
    let want = s.to_lowercase();
    adapters
        .iter()
        .position(|a| a.to_lowercase().contains(&want))
        .map(|i| Some(Path::Hardware(i)))
        .ok_or_else(|| {
            format!("no graphics adapter matches decoder {s:?} (adapters: {adapters:?})")
        })
}

/// The paths to try, in order, each left at most once: every hardware candidate, then software.
/// A forced path is the only one.
pub struct Paths {
    order: Vec<Path>,
    at: usize,
    /// Why the last path failed, for the message once none is left. Each failure is logged where
    /// it happens.
    last: Option<String>,
}

impl Paths {
    pub fn new(adapters: usize, only: Option<Path>) -> Self {
        let order = match only {
            Some(p) => vec![p],
            None => (0..adapters)
                .map(Path::Hardware)
                .chain([Path::Software])
                .collect(),
        };
        Self {
            order,
            at: 0,
            last: None,
        }
    }

    /// The path in use, or None once every path failed.
    pub fn current(&self) -> Option<Path> {
        self.order.get(self.at).copied()
    }

    /// The current path failed for `why`: move on to the next. Nothing once all failed.
    pub fn fail(&mut self, why: String) {
        if self.current().is_some() {
            self.last = Some(why);
            self.at += 1;
        }
    }

    /// The last failure, for the message once no path is left.
    pub fn last_failure(&self) -> Option<&str> {
        self.last.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tries_each_adapter_then_software_once() {
        let mut p = Paths::new(2, None);
        assert_eq!(p.current(), Some(Path::Hardware(0)));
        p.fail("no D3D manager".into());
        assert_eq!(p.current(), Some(Path::Hardware(1)));
        p.fail("keyframes keep failing".into());
        assert_eq!(p.current(), Some(Path::Software));
        p.fail("no NV12 output".into());
        assert_eq!(p.current(), None);
        p.fail("ignored".into());
        assert_eq!(p.last_failure(), Some("no NV12 output"));
    }

    #[test]
    fn no_adapter_means_software_and_forced_means_only() {
        assert_eq!(Paths::new(0, None).current(), Some(Path::Software));
        let mut p = Paths::new(3, Some(Path::Hardware(2)));
        assert_eq!(p.current(), Some(Path::Hardware(2)));
        p.fail("x".into());
        assert_eq!(p.current(), None, "no fallback from a forced path");
    }

    #[test]
    fn forced_setting() {
        let names = [
            "NVIDIA GeForce MX250".to_string(),
            "Intel(R) UHD Graphics 620".into(),
        ];
        assert_eq!(forced(None, &names), Ok(None));
        assert_eq!(forced(Some(" "), &names), Ok(None));
        assert_eq!(forced(Some("Software"), &names), Ok(Some(Path::Software)));
        assert_eq!(forced(Some("intel"), &names), Ok(Some(Path::Hardware(1))));
        assert!(forced(Some("radeon"), &names).is_err());
    }

    #[test]
    fn software_announces_a_lower_ceiling() {
        assert_eq!(ceiling(false, (4096, 2304)), (4096, 2304));
        assert_eq!(ceiling(true, (4096, 2304)), SOFTWARE_MAX);
        assert_eq!(ceiling(true, (1280, 720)), (1280, 720), "never raises it");
    }
}
