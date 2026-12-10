//! The niri side of a virtual display: created, sized and removed through
//! the niri IPC. Capture ordering is enforced by
//! [`crate::wayland::display::CapturedDisplay`], which wraps this.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tracing::{info, warn};

use super::ipc::{NiriIpc, Output};
use crate::backend::{DisplayInfo, DisplaySpec, DriftProbe, LayoutRect, place};
use crate::wayland::display::OutputControl;

/// How often the output's mode and scale are compared with ours.
const DRIFT_CHECK: Duration = Duration::from_secs(2);
/// niri applies output changes in its event loop; this is the budget for the
/// read-back to show them.
const APPLY_WITHIN: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(25);

pub struct NiriOutput {
    ipc: NiriIpc,
    info: DisplayInfo,
    /// The spec last applied: what a drift is undone to.
    spec: Option<DisplaySpec>,
    /// This display created the output (so closing removes it, not a real
    /// output that happened to have the name).
    created: bool,
    last_check: Instant,
}

impl NiriOutput {
    /// Create the output (replacing a leftover of the same name: the caller
    /// holds its lock, so no sender is using it), then size it. An output
    /// this call created is removed again if sizing fails.
    pub fn open(ipc: NiriIpc, spec: &DisplaySpec) -> Result<Self> {
        let mut out = Self {
            ipc,
            info: DisplayInfo {
                name: spec.name.clone(),
                width: 0,
                height: 0,
                refresh_hz: 0.0,
                scale: 1.0,
                x: 0,
                y: 0,
            },
            spec: None,
            created: false,
            last_check: Instant::now(),
        };
        if let Err(e) = out.setup(spec) {
            if out.created {
                match out.remove() {
                    Ok(()) => info!("removed {} after a failed setup", spec.name),
                    Err(re) => warn!(
                        "could not remove {} after a failed setup: {re:#}",
                        spec.name
                    ),
                }
            }
            return Err(e);
        }
        Ok(out)
    }

    fn setup(&mut self, spec: &DisplaySpec) -> Result<()> {
        if self.ipc.output(&spec.name)?.is_some() {
            // A leftover from a crashed sender (we hold the lock), or a real
            // output that happens to have an od- name; only the first can be
            // removed.
            match self.ipc.remove_virtual_output(&spec.name)? {
                true => info!("removed leftover virtual output {}", spec.name),
                false => bail!(
                    "output {} already exists and is not a virtual output",
                    spec.name
                ),
            }
        }
        self.create(spec)?;
        self.reconfigure(spec)
    }

    fn create(&mut self, spec: &DisplaySpec) -> Result<()> {
        let width = u16::try_from(spec.width)
            .with_context(|| format!("{}x{} is too large for niri", spec.width, spec.height))?;
        let height = u16::try_from(spec.height)
            .with_context(|| format!("{}x{} is too large for niri", spec.width, spec.height))?;
        let created = match self
            .ipc
            .create_virtual_output(width, height, spec.hz, &spec.name)
        {
            Ok(created) => created,
            Err(e) => {
                // The reply may have been lost after niri created it; we
                // hold the lock, so an od- output of that name is ours to
                // remove.
                if self.ipc.output(&spec.name).ok().flatten().is_some() {
                    self.created = true;
                }
                return Err(e).with_context(|| format!("creating virtual output {}", spec.name));
            }
        };
        self.created = true;
        if created != spec.name {
            self.created = false;
            if let Ok(true) = self.ipc.remove_virtual_output(&created) {
                warn!(
                    "removed {created}: niri created it instead of {}",
                    spec.name
                );
            }
            bail!(
                "niri created virtual output {created:?} instead of {:?}",
                spec.name
            );
        }
        Ok(())
    }

    fn request_mode(&self, spec: &DisplaySpec) -> Result<()> {
        let width = u16::try_from(spec.width)
            .with_context(|| format!("{}x{} is too large for niri", spec.width, spec.height))?;
        let height = u16::try_from(spec.height)
            .with_context(|| format!("{}x{} is too large for niri", spec.width, spec.height))?;
        self.ipc.set_mode(&spec.name, width, height, spec.hz)
    }

    /// Wait for niri to report the mode and (snapped) scale; the position is
    /// applied after that and reported as niri normalized it.
    fn wait_for_mode(&self, spec: &DisplaySpec) -> Result<Output> {
        let deadline = Instant::now() + APPLY_WITHIN;
        loop {
            if let Some(output) = self.ipc.output(&spec.name)? {
                let mode_ok = output.mode().is_some_and(|m| {
                    u32::from(m.width) == spec.width
                        && u32::from(m.height) == spec.height
                        && refresh_matches(m.refresh_rate, spec.hz)
                });
                let scale_ok = output
                    .logical
                    .as_ref()
                    .is_some_and(|l| scale_matches(l.scale, spec.scale));
                if mode_ok && scale_ok {
                    return Ok(output);
                }
            }
            if Instant::now() >= deadline {
                bail!(
                    "niri did not apply {}x{} @{} scale {} to {} within {APPLY_WITHIN:?}",
                    spec.width,
                    spec.height,
                    spec.hz,
                    spec.scale,
                    spec.name
                );
            }
            std::thread::sleep(POLL);
        }
    }

    fn pin_others(&self, except: &str) -> Result<()> {
        for (name, output) in self.ipc.outputs()? {
            if name == except {
                continue;
            }
            if let Some(logical) = output.logical {
                self.ipc.set_position(&name, logical.x, logical.y)?;
            }
        }
        Ok(())
    }

    fn wait_for_position(&self, name: &str, x: i32, y: i32) -> Result<()> {
        let deadline = Instant::now() + APPLY_WITHIN;
        loop {
            if let Some(output) = self.ipc.output(name)? {
                if output
                    .logical
                    .as_ref()
                    .is_some_and(|l| (l.x, l.y) == (x, y))
                {
                    return Ok(());
                }
            }
            if Instant::now() >= deadline {
                bail!("niri did not place {name} at {x},{y} within {APPLY_WITHIN:?}");
            }
            std::thread::sleep(POLL);
        }
    }
}

impl OutputControl for NiriOutput {
    fn info(&self) -> &DisplayInfo {
        &self.info
    }

    fn reconfigure(&mut self, spec: &DisplaySpec) -> Result<()> {
        if self.ipc.output(&spec.name)?.is_none() {
            // Removed under us (the user, a compositor restart): recreate it
            // from the same spec instead of leaving a dead display.
            self.create(spec)?;
        }
        let current = self
            .ipc
            .output(&spec.name)?
            .with_context(|| format!("niri has no output {}", spec.name))?;
        let mode_ok = current.mode().is_some_and(|m| {
            u32::from(m.width) == spec.width
                && u32::from(m.height) == spec.height
                && refresh_matches(m.refresh_rate, spec.hz)
        });
        if !mode_ok {
            self.request_mode(spec)?;
        }
        // A mode change can reset the scale; read what niri applied now.
        let current = self
            .ipc
            .output(&spec.name)?
            .with_context(|| format!("niri has no output {}", spec.name))?;
        let scale_ok = current
            .logical
            .as_ref()
            .is_some_and(|l| scale_matches(l.scale, spec.scale));
        if !scale_ok {
            self.ipc.set_scale(&spec.name, spec.scale)?;
        }

        // Wait for the new mode and scale before placing: the layout, and the
        // position, are in logical pixels computed from them.
        let output = self.wait_for_mode(spec)?;
        let logical = output
            .logical
            .as_ref()
            .with_context(|| format!("niri has no logical output for {}", spec.name))?;
        let others: Vec<LayoutRect> = self
            .ipc
            .outputs()?
            .into_iter()
            .filter(|(name, _)| name != &spec.name)
            .filter_map(|(_, o)| o.logical_rect())
            .collect();
        let (x, y) = place(
            spec.position,
            logical.width as i32,
            logical.height as i32,
            &others,
        );
        if (logical.x, logical.y) != (x, y) {
            // niri reflows outputs without an explicit position when another
            // output is placed. Pin the existing ones where they are first,
            // so only the virtual output moves.
            self.pin_others(&spec.name)?;
            self.ipc.set_position(&spec.name, x, y)?;
            if let Err(e) = self.wait_for_position(&spec.name, x, y) {
                warn!("{e:#}");
            }
        }

        let output = self
            .ipc
            .output(&spec.name)?
            .with_context(|| format!("niri has no output {}", spec.name))?;
        self.info = info_of(&output, spec)?;
        self.spec = Some(spec.clone());
        self.last_check = Instant::now();
        info!("virtual display {}", self.info);
        Ok(())
    }

    fn drift_probe(&mut self) -> Option<DriftProbe> {
        if self.spec.is_none() || self.last_check.elapsed() < DRIFT_CHECK {
            return None;
        }
        self.last_check = Instant::now();
        let (ipc, info) = (self.ipc.clone(), self.info.clone());
        Some(Box::new(move || {
            // A missing output is the capture-loss path's business.
            let output = ipc.output(&info.name).ok().flatten()?;
            drift(&info, &output)
        }))
    }

    fn remove(&mut self) -> Result<()> {
        if !self.created {
            return Ok(());
        }
        match self.ipc.remove_virtual_output(&self.info.name) {
            Ok(true) => {
                info!("removed virtual display {}", self.info.name);
                self.created = false;
            }
            Ok(false) => {
                // Vanished between the check and the request: nothing left.
                self.created = false;
            }
            Err(e) => {
                if self.ipc.output(&self.info.name)?.is_none() {
                    self.created = false;
                    return Ok(());
                }
                return Err(e);
            }
        }
        Ok(())
    }
}

/// How `output` differs from what was applied, if it does. Only mode and
/// scale: the stream depends on them. A position the user changed is theirs.
fn drift(applied: &DisplayInfo, output: &Output) -> Option<String> {
    let Some(mode) = output.mode() else {
        return Some(format!("{} is disabled", applied.name));
    };
    let logical = output.logical.as_ref();
    let mode_changed = u32::from(mode.width) != applied.width
        || u32::from(mode.height) != applied.height
        || (mode.refresh_rate as f64 / 1000.0 - applied.refresh_hz).abs() > 0.5;
    let scale_changed = logical.is_some_and(|l| (l.scale - applied.scale).abs() > 1e-3);
    (mode_changed || scale_changed || logical.is_none()).then(|| {
        let (w, h, hz, scale) = mode_of(output);
        format!(
            "{} is {w}x{h} @{hz:.0} scale {scale}, set {}x{} @{:.0} scale {}",
            applied.name, applied.width, applied.height, applied.refresh_hz, applied.scale
        )
    })
}

fn mode_of(output: &Output) -> (u16, u16, f64, f64) {
    let mode = output.mode();
    (
        mode.map_or(0, |m| m.width),
        mode.map_or(0, |m| m.height),
        mode.map_or(0.0, |m| m.refresh_rate as f64 / 1000.0),
        output.logical.as_ref().map_or(0.0, |l| l.scale),
    )
}

/// niri snaps scales to 1/120 steps; 1.7196 is applied as 1.7167. Accept
/// half a step, which covers the rounding, but not the adjacent step.
fn scale_matches(applied: f64, requested: f64) -> bool {
    (applied - requested).abs() <= 1.0 / 240.0 + 1e-9
}

fn refresh_matches(millihz: u32, hz: u32) -> bool {
    (millihz as f64 / 1000.0 - f64::from(hz)).abs() < 0.5
}

fn info_of(output: &Output, spec: &DisplaySpec) -> Result<DisplayInfo> {
    let mode = output
        .mode()
        .with_context(|| format!("{} has no current mode", spec.name))?;
    let logical = output
        .logical
        .as_ref()
        .with_context(|| format!("{} is not mapped", spec.name))?;
    Ok(DisplayInfo {
        name: output.name.clone(),
        width: u32::from(mode.width),
        height: u32::from(mode.height),
        refresh_hz: mode.refresh_rate as f64 / 1000.0,
        scale: logical.scale,
        x: logical.x,
        y: logical.y,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ipad() -> Output {
        Output {
            name: "od-3f9a1c".into(),
            modes: vec![super::super::ipc::Mode {
                width: 2732,
                height: 2048,
                refresh_rate: 120_000,
            }],
            current_mode: Some(0),
            logical: Some(super::super::ipc::LogicalOutput {
                x: 1512,
                y: 0,
                width: 1366,
                height: 1024,
                scale: 2.0,
            }),
        }
    }

    fn applied() -> DisplayInfo {
        DisplayInfo {
            name: "od-3f9a1c".into(),
            width: 2732,
            height: 2048,
            refresh_hz: 120.0,
            scale: 2.0,
            x: 1512,
            y: 0,
        }
    }

    #[test]
    fn mode_and_scale_drift_but_position_is_the_users() {
        assert_eq!(drift(&applied(), &ipad()), None);
        // The user moved it: theirs.
        let mut moved = ipad();
        moved.logical.as_mut().unwrap().x = 0;
        assert_eq!(drift(&applied(), &moved), None);
        // `niri msg output` changed the mode.
        let mut resized = ipad();
        resized.modes[0].width = 1920;
        resized.modes[0].height = 1080;
        let why = drift(&applied(), &resized).unwrap();
        assert!(
            why.contains("1920x1080") && why.contains("2732x2048"),
            "{why}"
        );
        // A scale change.
        let mut scaled = ipad();
        scaled.logical.as_mut().unwrap().scale = 1.5;
        assert!(drift(&applied(), &scaled).is_some());
        // An output disabled by the user.
        let mut off = ipad();
        off.current_mode = None;
        assert!(drift(&applied(), &off).is_some());
    }

    #[test]
    fn snapped_frac_scales_match() {
        assert!(scale_matches(1.716_666_7, 1.719_587_6));
        assert!(scale_matches(2.0, 2.0));
        assert!(!scale_matches(1.5, 1.72));
        assert!(!scale_matches(1.0, 1.008_333_3));
    }

    #[test]
    fn refresh_rates_compare_in_whole_hertz() {
        assert!(refresh_matches(120_000, 120));
        assert!(refresh_matches(59_940, 60));
        assert!(!refresh_matches(59_940, 120));
    }
}
