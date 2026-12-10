//! niri: virtual outputs over the IPC socket (PR #3800), captured and
//! driven through the shared `wayland/*` protocols.

pub mod display;
pub mod ipc;

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use tracing::{debug, info, warn};

use self::display::NiriOutput;
use self::ipc::NiriIpc;
use super::capture::CapturePath;
use super::lock::{lock_output, try_lock};
use super::{Backend, BackendId, Caps, DisplaySpec, VirtualDisplay};
use crate::wayland::display::CapturedDisplay;

pub struct NiriBackend {
    ipc: NiriIpc,
    version: String,
    capture: CapturePath,
}

impl NiriBackend {
    /// Connect to the instance behind `socket` and refuse a niri without
    /// virtual outputs (upstream before PR #3800).
    pub fn connect(socket: PathBuf) -> Result<Self> {
        let ipc = NiriIpc::new(socket);
        let version = ipc
            .version()
            .with_context(|| format!("talking to niri at {}", ipc.socket().display()))?;
        if !ipc.supports_virtual_outputs()? {
            bail!(
                "niri {version} has no virtual outputs: they need the patch from \
                 https://github.com/niri-wm/niri/pull/3800. Run a niri built with it, or pass \
                 --output <name> to stream an existing output"
            );
        }
        Ok(Self {
            ipc,
            version,
            capture: CapturePath::Ext,
        })
    }
}

impl Backend for NiriBackend {
    fn id(&self) -> BackendId {
        BackendId::Niri
    }

    fn describe(&self) -> String {
        format!(
            "niri {} (IPC {})",
            self.version,
            self.ipc.socket().display()
        )
    }

    fn caps(&self) -> Caps {
        Caps {
            // niri implements ext-image-copy-capture cursor sessions.
            cursor_metadata: true,
            dmabuf: false,
            resize_in_place: true,
            creates_outputs: true,
        }
    }

    fn set_capture(&mut self, path: CapturePath) {
        self.capture = path;
    }

    fn open(&mut self, spec: &DisplaySpec) -> Result<Box<dyn VirtualDisplay>> {
        let lock = lock_output(&spec.name)?;
        let output = NiriOutput::open(self.ipc.clone(), spec)?;
        Ok(Box::new(CapturedDisplay::new(output, lock, self.capture)))
    }

    fn clean(&mut self) -> Result<Vec<String>> {
        let mut removed = Vec::new();
        for name in self.ipc.outputs()?.into_keys() {
            if !name.starts_with("od-") {
                continue;
            }
            // Held while removing, so no sender can start on it meanwhile.
            let Some(_lock) = try_lock(&name)? else {
                warn!("{name} is in use by a running od-sender; leaving it");
                continue;
            };
            match self.ipc.remove_virtual_output(&name) {
                Ok(true) => {
                    info!("removed virtual display {name}");
                    removed.push(name);
                }
                Ok(false) => debug!("{name} is not a virtual output; leaving it"),
                Err(e) => warn!("could not remove {name}: {e:#}"),
            }
        }
        Ok(removed)
    }
}
