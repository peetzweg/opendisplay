//! One monitor's picture as H.264: Desktop Duplication -> GPU colour
//! conversion -> Media Foundation encoder. The session drives it through this
//! small surface (tests stand in for it with `fake::video`).

use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use tracing::{info, warn};
use windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_ROTATION_IDENTITY;

use crate::annexb::Encoded;
use crate::capture::{self, Capturer, Gpu, Grab};
use crate::encoder::{Converter, Encoder};
pub use crate::encoder::{EncoderConfig, SOFTWARE_MAX_FPS};

pub struct Video {
    cap: Capturer,
    conv: Converter,
    enc: Encoder,
    /// The rate the encoder runs at (the software encoder caps it).
    pub fps: u32,
}

impl Video {
    /// Capture `device_name` (`\\.\DISPLAYn`) and encode it as `cfg` says.
    pub fn open(device_name: &str, cfg: &EncoderConfig) -> Result<Self> {
        let cap = Capturer::new(device_name)?;
        let conv = Converter::new(
            &cap.gpu,
            cap.width,
            cap.height,
            cfg.width,
            cfg.height,
            cfg.fps,
            cap.rotation,
        )?;
        warn_if_discrete(&cap.gpu);
        let enc = Encoder::new(&cap.gpu, cfg)?;
        info!(
            "capturing {device_name} {}x{} on {} -> {} {}x{} @{} {:.1} Mbit/s",
            cap.width,
            cap.height,
            cap.gpu.adapter,
            enc.name,
            cfg.width,
            cfg.height,
            enc.fps,
            cfg.bitrate as f64 / 1e6
        );
        Ok(Self {
            fps: enc.fps,
            cap,
            conv,
            enc,
        })
    }

    /// Wait up to `timeout_ms` for a new desktop image; whether one came.
    /// An error means the duplication is gone: open a new `Video`.
    pub fn grab(&mut self, timeout_ms: u32) -> Result<bool> {
        Ok(matches!(self.cap.grab(timeout_ms)?, Grab::New))
    }

    /// Whether there is an image to encode yet.
    pub fn have_frame(&self) -> bool {
        self.cap.have_frame
    }

    /// Encode the latest image; the access units the encoder gave back.
    pub fn encode(&mut self, idr: bool) -> Result<Vec<Encoded>> {
        let nv12 = self.conv.convert(&self.cap.frame)?;
        self.enc.encode(&nv12, idr)
    }

    /// Whether the encoder dropped an output it could not make conform
    /// (§5.1) since the last call: the receiver needs a keyframe.
    pub fn wants_keyframe(&mut self) -> bool {
        self.enc.take_wants_keyframe()
    }
}

/// Encode a black picture at the stream size on the GPU that scans out
/// `device_name`, without Desktop Duplication (which the lock screen
/// denies). Returns the encoder's rate and what it produced for up to a few
/// submissions, stopping at the first keyframe.
pub fn black_keyframe(device_name: &str, cfg: &EncoderConfig) -> Result<(u32, Vec<Encoded>)> {
    let gpu = capture::output_gpu(device_name)?;
    let black = capture::black_frame(&gpu, cfg.width, cfg.height)?;
    let mut conv = Converter::new(
        &gpu,
        cfg.width,
        cfg.height,
        cfg.width,
        cfg.height,
        cfg.fps,
        DXGI_MODE_ROTATION_IDENTITY,
    )?;
    let mut enc = Encoder::new(&gpu, cfg)?;
    let mut out = Vec::new();
    // An asynchronous hardware encoder can hold the first frames back.
    for i in 0..8 {
        let nv12 = conv.convert(&black)?;
        out.extend(enc.encode(&nv12, i == 0)?);
        if out.iter().any(|e| e.idr) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs_f64(1.0 / enc.fps as f64));
    }
    Ok((enc.fps, out))
}

/// A virtual monitor rendered on the discrete GPU keeps it awake (and the
/// driver picks the GPU with the most memory unless told otherwise).
fn warn_if_discrete(gpu: &Gpu) {
    static WARNED: AtomicBool = AtomicBool::new(false);
    if let Some((name, luid)) = capture::power_saving_adapter()
        && !capture::same_luid(luid, gpu.luid)
        && !WARNED.swap(true, Ordering::Relaxed)
    {
        warn!(
            "the screen being streamed renders on {}, not on the power-saving {name}; \
             run `od-sender install-driver` again to move the virtual monitor to {name}",
            gpu.adapter
        );
    }
}

/// COM and Media Foundation for a thread (see `encoder::Runtime`).
pub use crate::encoder::Runtime;
