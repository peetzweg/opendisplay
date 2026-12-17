//! Startup probing: pick a backend, or refuse with a
//! message that names the gap. [`decide`] is pure over an [`Environment`] and
//! a registry probe so the walk is unit-tested; `doctor` prints the same walk.

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};

use super::adopt::AdoptBackend;
use super::capture::{self, CaptureChoice, CapturePath, CaptureSelection, Offered};
use super::hyprland::{HyprlandBackend, ipc};
use super::niri::NiriBackend;
use super::wlroots::WlrootsBackend;
use super::{Backend, BackendId};
use crate::wayland::registry::Snapshot;

/// The README's support table, for refusals.
pub const README_SETUPS: &str =
    "https://github.com/peetzweg/opendisplay/blob/main/linux/README.md#supported-setups";

pub const ISSUE: &str = "https://github.com/peetzweg/opendisplay/issues/299";

/// The process environment detection reads.
#[derive(Debug, Clone, Default)]
pub struct Environment {
    pub runtime_dir: Option<PathBuf>,
    pub hyprland_signature: Option<String>,
    pub swaysock: Option<String>,
    /// `NIRI_SOCKET`: niri's IPC socket, set by the compositor.
    pub niri_socket: Option<PathBuf>,
    pub wayland_display: Option<String>,
    pub session_type: Option<String>,
    pub current_desktop: Option<String>,
    pub kde_full_session: bool,
    /// `DISPLAY`: an X server, which a Wayland session also has (Xwayland).
    pub display: Option<String>,
}

impl Environment {
    pub fn from_process() -> Self {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Self {
            runtime_dir: var("XDG_RUNTIME_DIR").map(PathBuf::from),
            hyprland_signature: var("HYPRLAND_INSTANCE_SIGNATURE"),
            swaysock: var("SWAYSOCK"),
            niri_socket: var("NIRI_SOCKET").map(PathBuf::from),
            wayland_display: var("WAYLAND_DISPLAY"),
            session_type: var("XDG_SESSION_TYPE"),
            current_desktop: var("XDG_CURRENT_DESKTOP"),
            kde_full_session: var("KDE_FULL_SESSION").is_some(),
            display: var("DISPLAY"),
        }
    }
}

/// What the user asked for on the command line.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub backend: Option<BackendId>,
    pub output: Option<String>,
    /// `--capture` / config `capture`.
    pub capture: CaptureChoice,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Hyprland {
        socket: PathBuf,
    },
    Wlroots {
        swaysock: PathBuf,
    },
    /// niri with virtual outputs (PR #3800).
    Niri {
        socket: PathBuf,
    },
    Kde,
    /// GNOME: Mutter's ScreenCast/RemoteDesktop D-Bus APIs (probed when the
    /// backend starts, so `decide` stays free of D-Bus).
    Gnome,
    Adopt {
        output: String,
    },
    /// An X11 session: RandR, MIT-SHM, XTest (checked when the backend
    /// starts). `output` is `--output`: stream that output, create nothing.
    X11 {
        display: String,
        output: Option<String>,
    },
    Unsupported(String),
}

impl Environment {
    /// An X11 session, not Xwayland inside a Wayland one: a local X
    /// display, no live WAYLAND_DISPLAY, and the session type says x11 or
    /// nothing hints at Wayland. A missing WAYLAND_DISPLAY alone is not
    /// enough: systemd user units and ssh shells often lack it (and
    /// XDG_SESSION_TYPE) inside a Wayland session, which the desktop checks
    /// below still recognise. A forwarded display (`ssh -X`) is not the
    /// desktop the receiver should extend; `--backend x11` still tries it.
    fn x11_session(&self) -> bool {
        self.display.as_deref().is_some_and(local_display)
            && !self.wayland_display_live()
            && (self.session_type.as_deref() == Some("x11")
                || (self.session_type.as_deref() != Some("wayland")
                    && !self.wayland_socket_exists()))
    }

    /// WAYLAND_DISPLAY is set and its socket exists (relative to
    /// XDG_RUNTIME_DIR, or an absolute path). A systemd user manager can
    /// keep a stale one from an earlier Wayland login; that one does not
    /// count. Without a runtime dir to look in, a set one counts.
    fn wayland_display_live(&self) -> bool {
        let Some(d) = &self.wayland_display else {
            return false;
        };
        let path = std::path::Path::new(d);
        let path = match &self.runtime_dir {
            _ if path.is_absolute() => path.to_path_buf(),
            Some(rt) => rt.join(path),
            None => return true,
        };
        // Only a socket known to be gone is stale; an unreadable dir is not.
        !matches!(path.try_exists(), Ok(false))
    }

    /// A compositor's `wayland-N` socket in XDG_RUNTIME_DIR.
    fn wayland_socket_exists(&self) -> bool {
        let Some(dir) = &self.runtime_dir else {
            return false;
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        entries.flatten().any(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_prefix("wayland-"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
    }
}

/// `:N`, `:N.M`, `unix:N` or `unix:N.M`: an X server on this machine,
/// reached over its Unix socket. `localhost:10.0` (ssh -X) and `host:0`
/// are TCP.
fn local_display(d: &str) -> bool {
    let Some(rest) = d.strip_prefix(':').or_else(|| d.strip_prefix("unix:")) else {
        return false;
    };
    let (n, screen) = rest.split_once('.').unwrap_or((rest, "0"));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    digits(n) && digits(screen)
}

fn x11_decision(env: &Environment, output: Option<String>) -> Decision {
    match &env.display {
        Some(d) => Decision::X11 {
            display: d.clone(),
            output,
        },
        None => Decision::Unsupported("--backend x11: DISPLAY is not set".into()),
    }
}

/// The decision plus every probe that led to it, for `doctor`.
#[derive(Debug, Clone)]
pub struct Walk {
    pub steps: Vec<String>,
    pub decision: Decision,
}

fn has_capture(s: &Snapshot) -> bool {
    (s.has("ext_image_copy_capture_manager_v1")
        && s.has("ext_output_image_capture_source_manager_v1"))
        || s.has("zwlr_screencopy_manager_v1")
}

fn has_input(s: &Snapshot) -> bool {
    s.has("zwlr_virtual_pointer_manager_v1")
}

fn version_of(s: &Snapshot, interface: &str) -> Option<u32> {
    s.globals
        .iter()
        .find(|(i, _)| i == interface)
        .map(|(_, v)| *v)
}

/// KWin: virtual outputs need zkde_screencast v2+, absolute motion needs
/// fake input v3+. KWin < 6.8 hides both from programs that no .desktop file
/// lists in X-KDE-Wayland-Interfaces; 6.8 hides them only from sandboxes.
fn kde_decision(s: &Snapshot) -> Decision {
    let screencast = version_of(s, "zkde_screencast_unstable_v1");
    let fake = version_of(s, "org_kde_kwin_fake_input");
    match (screencast, fake) {
        (Some(sc), Some(fi)) if sc >= 2 && fi >= 3 => {
            if cfg!(feature = "kde") {
                Decision::Kde
            } else {
                Decision::Unsupported("this od-sender was built without KDE support (cargo feature `kde`)".into())
            }
        }
        (Some(sc), Some(fi)) => Decision::Unsupported(format!(
            "KWin is too old: zkde_screencast v{sc} / fake input v{fi}, od-sender needs v2 / v3 (Plasma 5.24+)"
        )),
        _ => Decision::Unsupported(
            "KWin does not offer zkde_screencast_unstable_v1 and org_kde_kwin_fake_input to od-sender. Plasma < 6.8 offers them only to programs listed in a .desktop file's X-KDE-Wayland-Interfaces: install od-sender's package (it ships one for /usr/bin/od-sender) or see `od-sender doctor`; inside Flatpak/Snap they are never offered".into(),
        ),
    }
}

/// What the wlroots backend needs beyond IPC: `capture.rs` speaks only
/// ext-image-copy-capture (Sway >= 1.10), and sizing goes through the output
/// manager.
fn wlroots_missing(s: &Snapshot) -> Vec<&'static str> {
    [
        "ext_image_copy_capture_manager_v1",
        "ext_output_image_capture_source_manager_v1",
        "zwlr_virtual_pointer_manager_v1",
        "zwlr_output_manager_v1",
    ]
    .into_iter()
    .filter(|g| !s.has(g))
    .collect()
}

/// Walk §3.3 in order, stopping at the first hit. `probe` is the Wayland
/// registry roundtrip; it runs at most once and only when needed.
pub fn decide(
    env: &Environment,
    req: &Request,
    probe: &mut dyn FnMut() -> Result<Snapshot>,
) -> Walk {
    let mut steps = Vec::new();
    let mut snapshot: Option<Result<Snapshot, String>> = None;
    let mut registry = |steps: &mut Vec<String>| -> Result<Snapshot, String> {
        snapshot
            .get_or_insert_with(|| {
                let r = probe().map_err(|e| format!("{e:#}"));
                match &r {
                    Ok(s) => steps.push(format!(
                        "wayland registry ({}): {} globals, capture {}, virtual pointer {}",
                        env.wayland_display.as_deref().unwrap_or("?"),
                        s.globals.len(),
                        yes(has_capture(s)),
                        yes(has_input(s)),
                    )),
                    Err(e) => steps.push(format!("wayland registry: {e}")),
                }
                r
            })
            .clone()
    };
    let done = |steps: Vec<String>, decision| Walk { steps, decision };

    let hyprland_socket = match (&env.hyprland_signature, &env.runtime_dir) {
        (Some(sig), Some(rt)) => {
            let socket = ipc::socket_path(rt, sig);
            let exists = socket.exists();
            steps.push(format!(
                "HYPRLAND_INSTANCE_SIGNATURE={sig}: socket {} {}",
                socket.display(),
                if exists { "exists" } else { "missing" }
            ));
            exists.then_some(socket)
        }
        (Some(_), None) => {
            steps.push("HYPRLAND_INSTANCE_SIGNATURE set but XDG_RUNTIME_DIR is not".into());
            None
        }
        (None, _) => {
            steps.push("HYPRLAND_INSTANCE_SIGNATURE not set".into());
            None
        }
    };

    // 1. Explicit choice.
    let adopt =
        |output: &String,
         steps: &mut Vec<String>,
         registry: &mut dyn FnMut(&mut Vec<String>) -> Result<Snapshot, String>| {
            match registry(steps) {
                Ok(s) if has_capture(&s) && has_input(&s) => Decision::Adopt {
                    output: output.clone(),
                },
                Ok(_) => Decision::Unsupported(format!(
                    "--output {output}: this compositor lacks ext-image-copy-capture or zwlr_virtual_pointer, which adopt mode needs"
                )),
                Err(e) => {
                    Decision::Unsupported(format!("--output {output}: no Wayland connection ({e})"))
                }
            }
        };
    match (req.backend, &req.output) {
        (Some(BackendId::X11), output) => {
            return done(steps, x11_decision(env, output.clone()));
        }
        (None, Some(output)) if env.x11_session() => {
            steps.push(format!("--output {output}: an existing X11 output"));
            return done(steps, x11_decision(env, Some(output.clone())));
        }
        (Some(BackendId::Adopt) | None, Some(output)) => {
            steps.push(format!("--output {output}: adopt mode"));
            let d = adopt(output, &mut steps, &mut registry);
            return done(steps, d);
        }
        (Some(BackendId::Adopt), None) => {
            return done(
                steps,
                Decision::Unsupported("--backend adopt needs --output <name>".into()),
            );
        }
        (Some(BackendId::Hyprland), _) => {
            if req.output.is_some() {
                steps.push("--output is ignored with --backend hyprland".into());
            }
            let d = match hyprland_socket {
                Some(socket) => Decision::Hyprland { socket },
                None => Decision::Unsupported(
                    "--backend hyprland: no Hyprland IPC socket (is HYPRLAND_INSTANCE_SIGNATURE set? try --instance)".into(),
                ),
            };
            return done(steps, d);
        }
        (Some(BackendId::Wlroots), _) => {
            if req.output.is_some() {
                steps.push("--output is ignored with --backend wlroots".into());
            }
            let d = match &env.swaysock {
                Some(sock) => {
                    steps.push(format!("SWAYSOCK={sock}"));
                    sway(sock, &mut steps, &mut registry)
                }
                None => Decision::Unsupported(
                    "--backend wlroots: SWAYSOCK is not set (only Sway can create outputs for now)"
                        .into(),
                ),
            };
            return done(steps, d);
        }
        (Some(BackendId::Niri), _) => {
            if req.output.is_some() {
                steps.push("--output is ignored with --backend niri".into());
            }
            let d = match &env.niri_socket {
                Some(socket) => {
                    steps.push(format!("NIRI_SOCKET={}", socket.display()));
                    niri(
                        socket,
                        env.wayland_display.as_deref(),
                        &mut steps,
                        &mut registry,
                    )
                }
                None => Decision::Unsupported(
                    "--backend niri: NIRI_SOCKET is not set (run od-sender inside niri)".into(),
                ),
            };
            return done(steps, d);
        }
        (Some(BackendId::Kde), _) => {
            let d = match registry(&mut steps) {
                Ok(s) => kde_decision(&s),
                Err(e) => {
                    Decision::Unsupported(format!("--backend kde: no Wayland connection ({e})"))
                }
            };
            return done(steps, d);
        }
        (Some(BackendId::Gnome), _) => return done(steps, gnome_decision()),
        (Some(b @ BackendId::Portal), _) => {
            return done(
                steps,
                Decision::Unsupported(format!("the {b} backend is not implemented yet ({ISSUE})")),
            );
        }
        (None, None) => {}
    }

    // 2. Hyprland. Never trust XDG_CURRENT_DESKTOP alone.
    if let Some(socket) = hyprland_socket {
        return done(steps, Decision::Hyprland { socket });
    }
    let looks_like_hyprland = env
        .current_desktop
        .as_deref()
        .is_some_and(|d| d.split(':').any(|p| p == "Hyprland"));
    let hyprland_hint = |m: String| {
        if looks_like_hyprland {
            format!(
                "{m}. XDG_CURRENT_DESKTOP says Hyprland but its IPC socket was not found: run od-sender from a terminal inside Hyprland, or pick an instance with --instance (see `od-sender doctor`)"
            )
        } else {
            m
        }
    };

    // 3. Sway.
    if let Some(sock) = &env.swaysock {
        steps.push(format!("SWAYSOCK={sock}"));
        let d = sway(sock, &mut steps, &mut registry);
        return done(steps, d);
    }

    // 3b. niri (virtual outputs need PR #3800; a stock niri is refused by
    // `instantiate` with a message that names it).
    if let Some(socket) = &env.niri_socket {
        steps.push(format!("NIRI_SOCKET={}", socket.display()));
        if socket.exists() {
            let d = niri(
                socket,
                env.wayland_display.as_deref(),
                &mut steps,
                &mut registry,
            );
            return done(steps, d);
        }
        steps.push(format!(
            "NIRI_SOCKET={} does not exist (stale?); ignoring it",
            socket.display()
        ));
    }

    // X11 before the desktop checks: GNOME and Plasma on Xorg set the same
    // XDG_CURRENT_DESKTOP as on Wayland.
    if let Some(d) = env.display.as_deref().filter(|d| !local_display(d)) {
        steps.push(format!(
            "DISPLAY={d} is not a local X server (ssh -X?); --backend x11 tries it anyway"
        ));
    }
    if env.x11_session() {
        steps.push(format!(
            "X11 session (XDG_SESSION_TYPE={}, DISPLAY={})",
            env.session_type.as_deref().unwrap_or("unset"),
            env.display.as_deref().unwrap_or("")
        ));
        return done(steps, x11_decision(env, None));
    }

    // 4. A Wayland compositor that can capture and inject, but no IPC we know.
    if env.wayland_display.is_some() {
        if let Ok(s) = registry(&mut steps) {
            if has_capture(&s) && has_input(&s) {
                return done(
                    steps,
                    Decision::Unsupported(hyprland_hint(
                        "your compositor can capture and inject input, but od-sender cannot create a display on it; pass --output <name> to use an existing output".into(),
                    )),
                );
            }
            // 5. KDE, GNOME.
            let kde = env.kde_full_session
                || env
                    .current_desktop
                    .as_deref()
                    .is_some_and(|d| d.split(':').any(|p| p == "KDE"));
            if kde {
                steps.push(format!(
                    "KDE session; zkde_screencast_unstable_v1 {}, org_kde_kwin_fake_input {}",
                    yes(s.has("zkde_screencast_unstable_v1")),
                    yes(s.has("org_kde_kwin_fake_input"))
                ));
                return done(steps, kde_decision(&s));
            }
        }
    } else {
        steps.push("WAYLAND_DISPLAY not set".into());
    }

    if let Some(d) = &env.current_desktop {
        steps.push(format!("XDG_CURRENT_DESKTOP={d}"));
        // `ubuntu:GNOME`, `GNOME-Classic:GNOME`, `GNOME`.
        if d.split(':').any(|p| p == "GNOME" || p == "GNOME-Classic") {
            return done(steps, gnome_decision());
        }
    }

    // 6. Portal (sandboxed and other desktops): lands with the portal backend.

    // 7. Nothing.
    let desktop = env.current_desktop.as_deref().unwrap_or("unknown desktop");
    done(
        steps,
        Decision::Unsupported(hyprland_hint(format!(
            "no supported compositor found ({desktop}). od-sender creates displays on Hyprland 0.55+, Sway 1.10+, KDE Plasma 6.8+, GNOME 48+ and X11; on other Wayland compositors pass --output <name> to use an output you created. See {README_SETUPS}"
        ))),
    )
}

fn gnome_decision() -> Decision {
    if cfg!(feature = "gnome") {
        Decision::Gnome
    } else {
        Decision::Unsupported(
            "this od-sender was built without GNOME support (cargo feature `gnome`)".into(),
        )
    }
}

/// Sway: its IPC socket must exist and the compositor must offer what the
/// wlroots backend uses.
fn sway(
    sock: &str,
    steps: &mut Vec<String>,
    registry: &mut dyn FnMut(&mut Vec<String>) -> Result<Snapshot, String>,
) -> Decision {
    let path = PathBuf::from(sock);
    if !path.exists() {
        return Decision::Unsupported(format!(
            "SWAYSOCK={sock} does not exist; run od-sender from a terminal inside Sway"
        ));
    }
    match registry(steps) {
        Ok(s) => {
            let missing = wlroots_missing(&s);
            if missing.is_empty() {
                Decision::Wlroots { swaysock: path }
            } else {
                Decision::Unsupported(format!(
                    "this Sway lacks {}; od-sender needs Sway >= 1.10",
                    missing.join(", ")
                ))
            }
        }
        Err(e) => Decision::Unsupported(format!("Sway: no Wayland connection ({e})")),
    }
}

/// niri: its IPC socket must exist, belong to the live Wayland session, and
/// the registry must offer what the backend uses. Whether that niri has
/// virtual outputs is one IPC call, probed when the backend connects (not
/// here, so `decide` stays pure).
fn niri(
    socket: &Path,
    wayland_display: Option<&str>,
    steps: &mut Vec<String>,
    registry: &mut dyn FnMut(&mut Vec<String>) -> Result<Snapshot, String>,
) -> Decision {
    if !socket.exists() {
        return Decision::Unsupported(format!(
            "NIRI_SOCKET={} does not exist; run od-sender from a terminal inside niri",
            socket.display()
        ));
    }
    if let (Some(wl), Some(name)) = (wayland_display, socket.file_name().and_then(|n| n.to_str())) {
        let wl = Path::new(wl)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(wl);
        if !name.split('.').any(|segment| segment == wl) {
            return Decision::Unsupported(format!(
                "NIRI_SOCKET={} does not belong to WAYLAND_DISPLAY={wl}; start od-sender from the niri terminal",
                socket.display()
            ));
        }
    }
    match registry(steps) {
        Ok(s) if has_capture(&s) && has_input(&s) => Decision::Niri {
            socket: socket.to_path_buf(),
        },
        Ok(s) => {
            let mut missing = Vec::new();
            if !has_capture(&s) {
                missing.push("ext-image-copy-capture");
            }
            if !has_input(&s) {
                missing.push("zwlr_virtual_pointer_manager_v1");
            }
            Decision::Unsupported(format!("this niri lacks {}", missing.join(" and ")))
        }
        Err(e) => Decision::Unsupported(format!(
            "NIRI_SOCKET={} but no Wayland connection ({e})",
            socket.display()
        )),
    }
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// Exit code for an unsupported desktop.
pub const EXIT_UNSUPPORTED: i32 = 2;

/// An unsupported desktop, carried as an error so `main` can exit with
/// [`EXIT_UNSUPPORTED`].
#[derive(Debug)]
pub struct Unsupported(pub String);

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unsupported {}

/// Turn a decision into a live backend (connects to Hyprland, checks its version).
pub fn instantiate(decision: Decision) -> Result<Box<dyn Backend>> {
    match decision {
        Decision::Hyprland { socket } => Ok(Box::new(HyprlandBackend::connect(socket)?)),
        Decision::Wlroots { swaysock } => Ok(Box::new(WlrootsBackend::connect(swaysock)?)),
        Decision::Niri { socket } => match NiriBackend::connect(socket) {
            Ok(b) => Ok(Box::new(b)),
            Err(e) => Err(anyhow!(Unsupported(format!("{e:#}")))),
        },
        #[cfg(feature = "kde")]
        Decision::Kde => Ok(Box::<super::kde::KdeBackend>::default()),
        #[cfg(not(feature = "kde"))]
        Decision::Kde => Err(anyhow!(Unsupported("built without KDE support".into()))),
        #[cfg(feature = "gnome")]
        Decision::Gnome => match super::gnome::GnomeBackend::connect() {
            Ok(b) => Ok(Box::new(b)),
            Err(e) => Err(anyhow!(Unsupported(format!(
                "GNOME: Mutter's ScreenCast/RemoteDesktop D-Bus APIs are not reachable ({e:#}); od-sender needs an unsandboxed GNOME Wayland session"
            )))),
        },
        #[cfg(not(feature = "gnome"))]
        Decision::Gnome => Err(anyhow!(Unsupported("built without GNOME support".into()))),
        Decision::Adopt { output } => Ok(Box::new(AdoptBackend::new(output))),
        Decision::X11 { display, output } => {
            match super::x11::X11Backend::connect(Some(display.clone()), output) {
                Ok(b) => Ok(Box::new(b)),
                Err(e) => Err(anyhow!(Unsupported(format!("X11 ({display}): {e:#}")))),
            }
        }
        Decision::Unsupported(msg) => Err(anyhow!(Unsupported(msg))),
    }
}

/// Detect from the process environment and choose the capture protocol.
pub fn detect(req: &Request) -> Result<Box<dyn Backend>> {
    let snapshot = crate::wayland::registry::snapshot();
    let walk = decide(&Environment::from_process(), req, &mut || match &snapshot {
        Ok(s) => Ok(s.clone()),
        Err(e) => Err(anyhow!("{e:#}")),
    });
    for s in &walk.steps {
        tracing::debug!("detect: {s}");
    }
    let mut backend = instantiate(walk.decision)?;
    match choose_capture(backend.as_ref(), req.capture, snapshot.as_ref().ok())? {
        Some(sel) => {
            tracing::info!("capture: {} ({})", sel.path, sel.reason);
            backend.set_capture(sel.path);
        }
        None => {
            if req.capture != CaptureChoice::Auto {
                tracing::warn!(
                    "--capture/config `capture` ignored: {} captures over PipeWire",
                    backend.id()
                );
            }
            tracing::info!("capture: n/a ({})", backend.capture_label());
        }
    }
    Ok(backend)
}

/// The capture protocol for `backend` (backend/capture.rs), or `None` for a
/// backend that captures over PipeWire. Without a registry snapshot both
/// protocols are assumed offered; capture then reports what is missing.
pub fn choose_capture(
    backend: &dyn Backend,
    choice: CaptureChoice,
    snapshot: Option<&Snapshot>,
) -> Result<Option<CaptureSelection>> {
    if !backend.wayland_capture() {
        return Ok(None);
    }
    let offered = snapshot.map_or(
        Offered {
            ext: true,
            wlr: true,
        },
        |s| Offered {
            ext: s.has(CapturePath::Ext.global())
                && s.has("ext_output_image_capture_source_manager_v1"),
            wlr: s.has(CapturePath::Wlr.global()),
        },
    );
    capture::select(choice, backend.capture_preference(), offered).map(Some)
}

/// Apply `--instance <sig|index>` to this process: point both the Hyprland
/// IPC and the Wayland connection at that instance. Must run before any
/// thread is spawned.
pub fn select_instance(sig_or_index: &str) -> Result<super::hyprland::instance::Instance> {
    let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR") else {
        bail!("--instance: XDG_RUNTIME_DIR not set");
    };
    let inst = super::hyprland::instance::resolve(std::path::Path::new(&rt), sig_or_index)?;
    // SAFETY: called from `main` before the runtime or any other thread starts.
    unsafe {
        std::env::set_var("HYPRLAND_INSTANCE_SIGNATURE", &inst.signature);
        std::env::set_var("WAYLAND_DISPLAY", &inst.wl_socket);
    }
    Ok(inst)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeBackend {
        wayland: bool,
    }

    impl Backend for FakeBackend {
        fn id(&self) -> BackendId {
            BackendId::Kde
        }
        fn describe(&self) -> String {
            "fake".into()
        }
        fn caps(&self) -> super::super::Caps {
            super::super::Caps {
                cursor_metadata: false,
                dmabuf: false,
                resize_in_place: false,
                creates_outputs: false,
            }
        }
        fn wayland_capture(&self) -> bool {
            self.wayland
        }
        fn set_capture(&mut self, _: CapturePath) {}
        fn open(
            &mut self,
            _: &super::super::DisplaySpec,
        ) -> Result<Box<dyn super::super::VirtualDisplay>> {
            unreachable!()
        }
        fn clean(&mut self) -> Result<Vec<String>> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn pipewire_backends_take_no_capture_choice() {
        let pw = FakeBackend { wayland: false };
        assert_eq!(choose_capture(&pw, CaptureChoice::Wlr, None).unwrap(), None);
        let wl = FakeBackend { wayland: true };
        let sel = choose_capture(&wl, CaptureChoice::Auto, None)
            .unwrap()
            .unwrap();
        assert_eq!(sel.path, CapturePath::Ext);
    }

    fn full_globals() -> Snapshot {
        Snapshot {
            globals: [
                "wl_shm",
                "ext_image_copy_capture_manager_v1",
                "ext_output_image_capture_source_manager_v1",
                "zwlr_virtual_pointer_manager_v1",
            ]
            .iter()
            .map(|g| (g.to_string(), 1))
            .collect(),
            outputs: vec![],
        }
    }

    /// A runtime dir with a fake Hyprland socket path (a plain file: detection
    /// only checks that it exists).
    fn runtime_with_socket(tag: &str, sig: &str) -> PathBuf {
        let rt = std::env::temp_dir().join(format!("od-detect-{tag}-{}", std::process::id()));
        let socket = ipc::socket_path(&rt, sig);
        std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
        std::fs::write(&socket, b"").unwrap();
        rt
    }

    fn run(env: &Environment, req: &Request, globals: Option<Snapshot>) -> (Walk, u32) {
        let mut calls = 0;
        let walk = decide(env, req, &mut || {
            calls += 1;
            globals.clone().ok_or_else(|| anyhow!("connection refused"))
        });
        (walk, calls)
    }

    fn unsupported(w: &Walk) -> &str {
        match &w.decision {
            Decision::Unsupported(m) => m,
            d => panic!("expected unsupported, got {d:?}"),
        }
    }

    #[test]
    fn hyprland_with_a_live_socket_wins_without_probing_wayland() {
        let rt = runtime_with_socket("hypr", "sig_1_2");
        let env = Environment {
            runtime_dir: Some(rt.clone()),
            hyprland_signature: Some("sig_1_2".into()),
            wayland_display: Some("wayland-1".into()),
            current_desktop: Some("Hyprland".into()),
            ..Default::default()
        };
        let (w, calls) = run(&env, &Request::default(), Some(full_globals()));
        assert_eq!(
            w.decision,
            Decision::Hyprland {
                socket: ipc::socket_path(&rt, "sig_1_2")
            }
        );
        assert_eq!(calls, 0);
        let _ = std::fs::remove_dir_all(rt);
    }

    #[test]
    fn signature_without_socket_falls_through() {
        let env = Environment {
            runtime_dir: Some("/nonexistent".into()),
            hyprland_signature: Some("stale".into()),
            wayland_display: Some("wayland-1".into()),
            current_desktop: Some("Hyprland".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &Request::default(), Some(Snapshot::default()));
        assert!(
            w.steps.iter().any(|s| s.contains("missing")),
            "{:?}",
            w.steps
        );
        assert!(unsupported(&w).contains("no supported compositor"));
    }

    #[test]
    fn xdg_current_desktop_alone_is_not_hyprland() {
        let env = Environment {
            current_desktop: Some("Hyprland".into()),
            ..Default::default()
        };
        let (w, calls) = run(&env, &Request::default(), None);
        assert_eq!(calls, 0);
        assert!(unsupported(&w).contains("no supported compositor"));
        assert!(
            w.steps
                .iter()
                .any(|s| s == "HYPRLAND_INSTANCE_SIGNATURE not set")
        );
    }

    #[test]
    fn sway_selects_wlroots_when_it_has_the_protocols() {
        let sock = std::env::temp_dir().join(format!("od-detect-sway-{}.sock", std::process::id()));
        std::fs::write(&sock, b"").unwrap();
        let env = Environment {
            swaysock: Some(sock.to_string_lossy().into()),
            wayland_display: Some("wayland-1".into()),
            ..Default::default()
        };
        let mut globals = full_globals();
        globals.globals.push(("zwlr_output_manager_v1".into(), 4));
        let (w, probes) = run(&env, &Request::default(), Some(globals.clone()));
        assert_eq!(
            w.decision,
            Decision::Wlroots {
                swaysock: sock.clone()
            }
        );
        assert_eq!(probes, 1);

        // Sway 1.9: no ext-image-copy-capture, no output manager listed here.
        let mut old = globals.clone();
        old.globals
            .retain(|(g, _)| !g.starts_with("ext_") && g != "zwlr_output_manager_v1");
        let (w, _) = run(&env, &Request::default(), Some(old));
        let msg = unsupported(&w);
        assert!(msg.contains("ext_image_copy_capture_manager_v1"), "{msg}");
        assert!(msg.contains("zwlr_output_manager_v1"), "{msg}");
        assert!(msg.contains("Sway >= 1.10"), "{msg}");

        // An explicit --output still means adopt, even on Sway.
        let req = Request {
            output: Some("HEADLESS-2".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &req, Some(globals));
        assert_eq!(
            w.decision,
            Decision::Adopt {
                output: "HEADLESS-2".into()
            }
        );
        std::fs::remove_file(&sock).unwrap();
    }

    #[test]
    fn stale_swaysock_is_named() {
        let env = Environment {
            swaysock: Some("/nonexistent/sway-ipc.sock".into()),
            wayland_display: Some("wayland-1".into()),
            ..Default::default()
        };
        let (w, probes) = run(&env, &Request::default(), Some(full_globals()));
        assert!(unsupported(&w).contains("does not exist"));
        assert_eq!(probes, 0);
    }

    fn niri_socket(tag: &str) -> PathBuf {
        // niri names its IPC socket after the Wayland socket.
        let path =
            std::env::temp_dir().join(format!("niri.wayland-1.{}.{tag}.sock", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        path
    }

    #[test]
    fn niri_selects_the_niri_backend() {
        let socket = niri_socket("auto");
        let env = Environment {
            niri_socket: Some(socket.clone()),
            wayland_display: Some("wayland-1".into()),
            current_desktop: Some("niri".into()),
            ..Default::default()
        };
        let (w, probes) = run(&env, &Request::default(), Some(full_globals()));
        assert_eq!(
            w.decision,
            Decision::Niri {
                socket: socket.clone()
            }
        );
        assert_eq!(probes, 1, "{:?}", w.steps);
        std::fs::remove_file(&socket).unwrap();
    }

    #[test]
    fn niri_without_capture_is_named() {
        let socket = niri_socket("old");
        let env = Environment {
            niri_socket: Some(socket.clone()),
            wayland_display: Some("wayland-1".into()),
            ..Default::default()
        };
        // wlroots Sway 1.9: neither capture protocol nor output manager.
        let (w, _) = run(&env, &Request::default(), Some(Snapshot::default()));
        let msg = unsupported(&w);
        assert!(msg.contains("ext-image-copy-capture"), "{msg}");
        std::fs::remove_file(&socket).unwrap();
    }

    #[test]
    fn a_stale_niri_socket_falls_through() {
        let env = Environment {
            niri_socket: Some("/nonexistent/niri.sock".into()),
            wayland_display: Some("wayland-0".into()),
            current_desktop: Some("niri".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &Request::default(), Some(full_globals()));
        assert!(unsupported(&w).contains("--output <name>"), "{:?}", w.steps);
        assert!(w.steps.iter().any(|s| s.contains("does not exist")));
    }

    #[test]
    fn forced_niri_requires_the_socket() {
        let env = Environment::default();
        let req = Request {
            backend: Some(BackendId::Niri),
            ..Default::default()
        };
        let (w, calls) = run(&env, &req, None);
        assert_eq!(calls, 0);
        assert!(unsupported(&w).contains("NIRI_SOCKET is not set"));
    }

    #[test]
    fn niri_socket_for_another_wayland_display_is_named() {
        let socket = niri_socket("mismatch");
        let env = Environment {
            niri_socket: Some(socket.clone()),
            wayland_display: Some("wayland-2".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &Request::default(), Some(full_globals()));
        assert!(
            unsupported(&w).contains("does not belong to WAYLAND_DISPLAY=wayland-2"),
            "{:?}",
            w.steps
        );
        std::fs::remove_file(&socket).unwrap();
    }

    #[test]
    fn niri_socket_segment_is_not_a_prefix_match() {
        let dir = std::env::temp_dir().join(format!("od-niri-detect-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("niri.wayland-10.1234.sock");
        std::fs::write(&socket, b"").unwrap();
        let env = Environment {
            niri_socket: Some(socket.clone()),
            wayland_display: Some("wayland-1".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &Request::default(), Some(full_globals()));
        assert!(
            unsupported(&w).contains("does not belong to WAYLAND_DISPLAY=wayland-1"),
            "{:?}",
            w.steps
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn niri_without_wayland_is_named() {
        let socket = niri_socket("nowl");
        let env = Environment {
            niri_socket: Some(socket.clone()),
            ..Default::default()
        };
        let (w, _) = run(&env, &Request::default(), None);
        assert!(
            unsupported(&w).contains("but no Wayland connection"),
            "{:?}",
            w.steps
        );
        std::fs::remove_file(&socket).unwrap();
    }

    #[test]
    fn output_beats_niri() {
        let socket = niri_socket("adopt");
        let env = Environment {
            niri_socket: Some(socket.clone()),
            wayland_display: Some("wayland-1".into()),
            ..Default::default()
        };
        let req = Request {
            output: Some("eDP-1".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &req, Some(full_globals()));
        assert_eq!(
            w.decision,
            Decision::Adopt {
                output: "eDP-1".into()
            }
        );
        std::fs::remove_file(&socket).unwrap();
    }

    #[test]
    fn capable_unknown_compositor_suggests_adopt_and_output_selects_it() {
        let env = Environment {
            wayland_display: Some("wayland-0".into()),
            current_desktop: Some("niri".into()),
            ..Default::default()
        };
        let (w, calls) = run(&env, &Request::default(), Some(full_globals()));
        assert!(unsupported(&w).contains("--output <name>"));
        assert_eq!(calls, 1);

        let req = Request {
            output: Some("HEADLESS-1".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &req, Some(full_globals()));
        assert_eq!(
            w.decision,
            Decision::Adopt {
                output: "HEADLESS-1".into()
            }
        );
        // Adopt needs the protocols.
        let (w, _) = run(&env, &req, Some(Snapshot::default()));
        assert!(unsupported(&w).contains("lacks"));
    }

    #[test]
    fn output_beats_hyprland() {
        let rt = runtime_with_socket("adopt", "sig_3_4");
        let env = Environment {
            runtime_dir: Some(rt.clone()),
            hyprland_signature: Some("sig_3_4".into()),
            wayland_display: Some("wayland-1".into()),
            ..Default::default()
        };
        let req = Request {
            output: Some("eDP-1".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &req, Some(full_globals()));
        assert_eq!(
            w.decision,
            Decision::Adopt {
                output: "eDP-1".into()
            }
        );
        let _ = std::fs::remove_dir_all(rt);
    }

    #[test]
    fn forced_backends() {
        let env = Environment::default();
        let force = |b| Request {
            backend: Some(b),
            ..Default::default()
        };
        let (w, _) = run(&env, &force(BackendId::Hyprland), None);
        assert!(unsupported(&w).contains("--instance"));
        let (w, _) = run(&env, &force(BackendId::Adopt), None);
        assert!(unsupported(&w).contains("needs --output"));
        let (w, _) = run(&env, &force(BackendId::Wlroots), None);
        assert!(unsupported(&w).contains("SWAYSOCK is not set"));
        let (w, _) = run(&env, &force(BackendId::Gnome), None);
        assert_gnome(&w);
        let (w, _) = run(&env, &force(BackendId::Kde), None);
        assert!(unsupported(&w).contains("--backend kde"));
        let (w, _) = run(&env, &force(BackendId::Portal), None);
        assert!(unsupported(&w).contains("not implemented yet"));
    }

    #[test]
    fn gnome_sessions_pick_the_gnome_backend() {
        for desktop in ["GNOME", "ubuntu:GNOME", "GNOME-Classic:GNOME"] {
            let env = Environment {
                wayland_display: Some("wayland-0".into()),
                current_desktop: Some(desktop.into()),
                ..Default::default()
            };
            // Mutter offers neither wlr virtual pointer nor KDE protocols.
            let (w, _) = run(&env, &Request::default(), Some(Snapshot::default()));
            assert_gnome(&w);
        }
    }

    /// KDE when built with it, else a message naming the missing feature.
    fn assert_kde(w: &Walk) {
        if cfg!(feature = "kde") {
            assert_eq!(w.decision, Decision::Kde, "{:?}", w.steps);
        } else {
            assert!(unsupported(w).contains("without KDE support"), "{w:?}");
        }
    }

    /// GNOME when built with it, else a message naming the missing feature.
    fn assert_gnome(w: &Walk) {
        if cfg!(feature = "gnome") {
            assert_eq!(w.decision, Decision::Gnome, "{:?}", w.steps);
        } else {
            assert!(unsupported(w).contains("without GNOME support"), "{w:?}");
        }
    }

    #[test]
    fn kde_and_x11_are_named() {
        let env = Environment {
            wayland_display: Some("wayland-0".into()),
            current_desktop: Some("KDE".into()),
            ..Default::default()
        };
        // KWin < 6.8 hides both globals from programs no .desktop file lists.
        let (w, _) = run(&env, &Request::default(), Some(Snapshot::default()));
        assert!(unsupported(&w).contains("X-KDE-Wayland-Interfaces"));

        let kwin = |sc: u32, fi: u32| Snapshot {
            globals: vec![
                ("zkde_screencast_unstable_v1".into(), sc),
                ("org_kde_kwin_fake_input".into(), fi),
            ],
            outputs: vec![],
        };
        let (w, _) = run(&env, &Request::default(), Some(kwin(6, 6)));
        assert_kde(&w);
        let (w, _) = run(&env, &Request::default(), Some(kwin(1, 2)));
        assert!(unsupported(&w).contains("too old"));
        // Forced, outside a KDE session, still decided by the globals.
        let forced = Request {
            backend: Some(BackendId::Kde),
            ..Default::default()
        };
        let plain = Environment {
            wayland_display: Some("wayland-0".into()),
            ..Default::default()
        };
        let (w, _) = run(&plain, &forced, Some(kwin(6, 6)));
        assert_kde(&w);
    }

    fn x11(display: &str, output: Option<&str>) -> Decision {
        Decision::X11 {
            display: display.into(),
            output: output.map(Into::into),
        }
    }

    #[test]
    fn x11_sessions_pick_the_x11_backend() {
        // Plasma and GNOME on Xorg name the same desktops as on Wayland.
        for desktop in ["KDE", "GNOME", "XFCE"] {
            let env = Environment {
                session_type: Some("x11".into()),
                display: Some(":0".into()),
                current_desktop: Some(desktop.into()),
                kde_full_session: desktop == "KDE",
                ..Default::default()
            };
            let (w, calls) = run(&env, &Request::default(), None);
            assert_eq!(w.decision, x11(":0", None), "{desktop}: {:?}", w.steps);
            assert_eq!(calls, 0);
        }
        // No session type (startx): an X display and no Wayland one.
        let env = Environment {
            display: Some(":1".into()),
            ..Default::default()
        };
        assert_eq!(
            run(&env, &Request::default(), None).0.decision,
            x11(":1", None)
        );
        // --output streams that X11 output.
        let env = Environment {
            session_type: Some("x11".into()),
            display: Some(":0".into()),
            ..Default::default()
        };
        let req = Request {
            output: Some("DP-1".into()),
            ..Default::default()
        };
        assert_eq!(run(&env, &req, None).0.decision, x11(":0", Some("DP-1")));
    }

    #[test]
    fn a_wayland_socket_without_wayland_display_is_not_x11() {
        // A systemd user unit or ssh shell in a GNOME Wayland session:
        // DISPLAY (Xwayland) was imported, WAYLAND_DISPLAY and the session
        // type were not. The compositor's socket gives it away.
        let rt = std::env::temp_dir().join(format!("od-detect-wl-{}", std::process::id()));
        std::fs::create_dir_all(&rt).unwrap();
        std::fs::write(rt.join("wayland-0.lock"), b"").unwrap();
        let env = Environment {
            runtime_dir: Some(rt.clone()),
            display: Some(":0".into()),
            current_desktop: Some("GNOME".into()),
            ..Default::default()
        };
        // A lock file alone is not a compositor.
        assert_eq!(
            run(&env, &Request::default(), None).0.decision,
            x11(":0", None)
        );
        std::fs::write(rt.join("wayland-0"), b"").unwrap();
        let (w, calls) = run(&env, &Request::default(), None);
        assert_gnome(&w);
        assert_eq!(calls, 0);
        let _ = std::fs::remove_dir_all(rt);
    }

    #[test]
    fn only_local_displays_are_x11_sessions() {
        for d in [":0", ":1.0", ":12", "unix:0", "unix:3.1"] {
            assert!(local_display(d), "{d}");
        }
        for d in [
            "localhost:10.0",
            "host:0",
            "127.0.0.1:0",
            ":",
            ":x",
            ":0.",
            "unix:",
            "",
        ] {
            assert!(!local_display(d), "{d}");
        }
        // ssh -X into an X11 desktop: not picked on its own.
        let env = Environment {
            session_type: Some("x11".into()),
            display: Some("localhost:10.0".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &Request::default(), None);
        assert!(unsupported(&w).contains("no supported compositor"));
        assert!(
            w.steps.iter().any(|s| s.contains("not a local X server")),
            "{:?}",
            w.steps
        );
        let req = Request {
            output: Some("DP-1".into()),
            ..Default::default()
        };
        assert!(!matches!(
            run(&env, &req, None).0.decision,
            Decision::X11 { .. }
        ));
        // Asked for, it is tried (and refused later if capture cannot work).
        let forced = Request {
            backend: Some(BackendId::X11),
            ..Default::default()
        };
        assert_eq!(
            run(&env, &forced, None).0.decision,
            x11("localhost:10.0", None)
        );
        let env = Environment {
            display: Some("unix:0".into()),
            ..Default::default()
        };
        assert_eq!(
            run(&env, &Request::default(), None).0.decision,
            x11("unix:0", None)
        );
    }

    #[test]
    fn wayland_display_beats_an_x11_session_type() {
        // A Wayland compositor started from an X11 login (or a stale
        // XDG_SESSION_TYPE): its live socket says where the desktop is.
        let rt = std::env::temp_dir().join(format!("od-detect-live-{}", std::process::id()));
        std::fs::create_dir_all(&rt).unwrap();
        std::fs::write(rt.join("wayland-0"), b"").unwrap();
        let env = Environment {
            runtime_dir: Some(rt.clone()),
            session_type: Some("x11".into()),
            wayland_display: Some("wayland-0".into()),
            display: Some(":0".into()),
            current_desktop: Some("GNOME".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &Request::default(), Some(Snapshot::default()));
        assert_gnome(&w);
        let req = Request {
            output: Some("DP-1".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &req, Some(full_globals()));
        assert_eq!(
            w.decision,
            Decision::Adopt {
                output: "DP-1".into()
            }
        );
        let _ = std::fs::remove_dir_all(rt);
    }

    #[test]
    fn a_stale_wayland_display_does_not_hide_an_x11_session() {
        // A systemd user manager kept WAYLAND_DISPLAY from an earlier
        // Wayland login; this X11 login has no such socket.
        let rt = std::env::temp_dir().join(format!("od-detect-stale-{}", std::process::id()));
        std::fs::create_dir_all(&rt).unwrap();
        let env = Environment {
            runtime_dir: Some(rt.clone()),
            session_type: Some("x11".into()),
            wayland_display: Some("wayland-1".into()),
            display: Some(":0".into()),
            current_desktop: Some("XFCE".into()),
            ..Default::default()
        };
        let (w, calls) = run(&env, &Request::default(), None);
        assert_eq!(w.decision, x11(":0", None), "{:?}", w.steps);
        assert_eq!(calls, 0);
        // An absolute path that is gone is stale too.
        let abs = Environment {
            wayland_display: Some(rt.join("wayland-1").to_string_lossy().into()),
            ..env.clone()
        };
        assert_eq!(
            run(&abs, &Request::default(), None).0.decision,
            x11(":0", None)
        );
        // The socket is there: Wayland wins.
        std::fs::write(rt.join("wayland-1"), b"").unwrap();
        assert!(!matches!(
            run(&env, &Request::default(), Some(Snapshot::default()))
                .0
                .decision,
            Decision::X11 { .. }
        ));
        assert!(!matches!(
            run(&abs, &Request::default(), Some(Snapshot::default()))
                .0
                .decision,
            Decision::X11 { .. }
        ));
        let _ = std::fs::remove_dir_all(rt);
    }

    #[test]
    fn xwayland_is_not_an_x11_session() {
        let env = Environment {
            session_type: Some("wayland".into()),
            wayland_display: Some("wayland-0".into()),
            display: Some(":0".into()),
            current_desktop: Some("GNOME".into()),
            ..Default::default()
        };
        let (w, _) = run(&env, &Request::default(), Some(Snapshot::default()));
        assert_gnome(&w);
        // Forced, it is tried anyway; without DISPLAY it is refused.
        let forced = Request {
            backend: Some(BackendId::X11),
            ..Default::default()
        };
        assert_eq!(run(&env, &forced, None).0.decision, x11(":0", None));
        let (w, _) = run(&Environment::default(), &forced, None);
        assert!(unsupported(&w).contains("DISPLAY is not set"));
    }
}
