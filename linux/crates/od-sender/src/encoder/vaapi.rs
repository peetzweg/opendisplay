//! VA-API surfaces for the FFmpeg encoder (`h264_vaapi`): a device on a DRM
//! render node and a pool of NV12 surfaces the encoder is opened with.
//! Frames are converted to NV12 on the CPU as for the other backends
//! ([`super::convert`]) and uploaded into a surface; the encode itself runs
//! on the GPU's video engine (AMD VCN, Intel Quick Sync).
//!
//! ffmpeg-next has no wrapper for hardware contexts, so this is raw FFI,
//! kept in this one module.

use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::ptr;

use anyhow::{Result, anyhow, bail};
use ff::ffi;
use ffmpeg_next as ff;

/// Input surfaces in the pool: one being uploaded, the one being encoded,
/// and slack. Reference pictures live in the encoder's own pool.
const POOL_SURFACES: i32 = 8;

/// DRM render nodes, in order (`/dev/dri/renderD128` first).
pub fn render_nodes() -> Vec<PathBuf> {
    let mut nodes: Vec<PathBuf> = std::fs::read_dir("/dev/dri")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("renderD"))
        })
        .collect();
    nodes.sort();
    nodes
}

/// A VA-API device and a pool of surfaces of one size, uploaded to from
/// `sw_format` frames.
pub struct HwFrames {
    device: *mut ffi::AVBufferRef,
    frames: *mut ffi::AVBufferRef,
}

// SAFETY: the buffers are reference-counted by FFmpeg (atomically) and only
// used from the thread that owns the encoder at a time; nothing here is
// tied to the thread that created it.
unsafe impl Send for HwFrames {}

fn check(ret: i32, what: &str) -> Result<()> {
    if ret < 0 {
        bail!("{what}: {}", ff::Error::from(ret));
    }
    Ok(())
}

impl HwFrames {
    pub fn new(node: &Path, width: u32, height: u32, sw_format: ff::format::Pixel) -> Result<Self> {
        let path = CString::new(node.as_os_str().as_encoded_bytes())
            .map_err(|_| anyhow!("bad device path {}", node.display()))?;
        let mut device = ptr::null_mut();
        // SAFETY: out-pointer and a valid C string; on failure `device` stays null.
        check(
            unsafe {
                ffi::av_hwdevice_ctx_create(
                    &mut device,
                    ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
                    path.as_ptr(),
                    ptr::null_mut(),
                    0,
                )
            },
            &format!("opening VA-API on {}", node.display()),
        )?;
        let mut me = Self {
            device,
            frames: ptr::null_mut(),
        };
        // SAFETY: `device` is a valid device reference.
        me.frames = unsafe { ffi::av_hwframe_ctx_alloc(me.device) };
        if me.frames.is_null() {
            bail!("av_hwframe_ctx_alloc failed");
        }
        // SAFETY: `frames` was just allocated and is not initialized yet; its
        // data is an AVHWFramesContext.
        unsafe {
            let ctx = (*me.frames).data as *mut ffi::AVHWFramesContext;
            (*ctx).format = ffi::AVPixelFormat::AV_PIX_FMT_VAAPI;
            (*ctx).sw_format = sw_format.into();
            (*ctx).width = width as i32;
            (*ctx).height = height as i32;
            (*ctx).initial_pool_size = POOL_SURFACES;
        }
        // SAFETY: as above.
        check(
            unsafe { ffi::av_hwframe_ctx_init(me.frames) },
            &format!("allocating {width}x{height} VA-API surfaces"),
        )?;
        Ok(me)
    }

    /// A new reference to the surface pool, for `AVCodecContext.hw_frames_ctx`
    /// (the codec context takes ownership of it).
    pub fn new_ref(&self) -> Result<*mut ffi::AVBufferRef> {
        // SAFETY: `frames` is a valid, initialized reference.
        let r = unsafe { ffi::av_buffer_ref(self.frames) };
        if r.is_null() {
            bail!("av_buffer_ref failed");
        }
        Ok(r)
    }

    /// Copy a CPU frame into a free surface; the result carries the source
    /// frame's properties (colour description).
    pub fn upload(&self, sw: &ff::frame::Video) -> Result<ff::frame::Video> {
        let mut hw = ff::frame::Video::empty();
        // SAFETY: `hw` is an empty frame we own, `sw` a valid frame of the
        // pool's sw_format and size.
        unsafe {
            check(
                ffi::av_hwframe_get_buffer(self.frames, hw.as_mut_ptr(), 0),
                "no free VA-API surface",
            )?;
            check(
                ffi::av_hwframe_transfer_data(hw.as_mut_ptr(), sw.as_ptr(), 0),
                "uploading to a VA-API surface",
            )?;
            check(
                ffi::av_frame_copy_props(hw.as_mut_ptr(), sw.as_ptr()),
                "av_frame_copy_props",
            )?;
        }
        Ok(hw)
    }
}

impl Drop for HwFrames {
    fn drop(&mut self) {
        // SAFETY: both are null or references we own; av_buffer_unref nulls them.
        unsafe {
            ffi::av_buffer_unref(&mut self.frames);
            ffi::av_buffer_unref(&mut self.device);
        }
    }
}
