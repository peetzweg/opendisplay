//! Import the compositor's capture buffer and read it on the sender thread.
//! GBM and EGL are loaded only when this path is requested.
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::ptr;

use anyhow::{Context, Result, ensure};
use glow::HasContext as _;
use khronos_egl as egl;
use libloading::Library;

pub(super) const XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
const GBM_BO_USE_RENDERING: u32 = 1 << 2;
const EGL_PLATFORM_GBM: u32 = 0x31d7;
const EGL_LINUX_DMA_BUF: u32 = 0x3270;
const EGL_LINUX_DRM_FOURCC: usize = 0x3271;
const PLANE_ATTRIBUTES: [[usize; 5]; 4] = [
    [0x3272, 0x3273, 0x3274, 0x3443, 0x3444],
    [0x3275, 0x3276, 0x3277, 0x3445, 0x3446],
    [0x3278, 0x3279, 0x327a, 0x3447, 0x3448],
    [0x3440, 0x3441, 0x3442, 0x3449, 0x344a],
];
const DRM_FORMAT_MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;

/// Linux `dev_t` from the compositor's native-endian bytes: 4 bytes on
/// 32-bit `dev_t` kernels, 8 on 64-bit ones.
pub(super) fn parse_dev_t(bytes: &[u8]) -> Option<u64> {
    match bytes.len() {
        4 => Some(u64::from(u32::from_ne_bytes(bytes.try_into().ok()?))),
        8 => Some(u64::from_ne_bytes(bytes.try_into().ok()?)),
        _ => None,
    }
}

/// Advertised DMA-BUF modifiers, dropping the invalid sentinel.
pub(super) fn parse_modifiers(bytes: &[u8]) -> Vec<u64> {
    bytes
        .chunks_exact(8)
        .map(|chunk| u64::from_ne_bytes(chunk.try_into().expect("8-byte chunk")))
        .filter(|&value| value != DRM_FORMAT_MOD_INVALID)
        .collect()
}

type Handle = *mut c_void;
type PlaneValue = unsafe extern "C" fn(Handle, i32) -> u32;
type CreateBuffer = unsafe extern "C" fn(Handle, u32, u32, u32, *const u64, u32, u32) -> Handle;
type Destroy = unsafe extern "C" fn(Handle);

struct Device {
    lib: Library,
    handle: Handle,
    destroy: Destroy,
    _node: File,
}

impl Device {
    fn open(node_id: u64) -> Result<Self> {
        let path = std::fs::read_dir("/dev/dri")?
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("renderD"))
            .find(|entry| entry.metadata().is_ok_and(|m| m.rdev() == node_id))
            .context("no render node matches the compositor's DMA-BUF device")?
            .path();
        let node = OpenOptions::new().read(true).write(true).open(path)?;
        // SAFETY: this is the system libgbm and the declarations match gbm.h.
        unsafe {
            let lib = Library::new("libgbm.so.1")?;
            let destroy = *lib.get::<Destroy>(b"gbm_device_destroy")?;
            let create = lib.get::<unsafe extern "C" fn(i32) -> Handle>(b"gbm_create_device")?;
            let handle = create(node.as_raw_fd());
            ensure!(!handle.is_null(), "GBM device creation failed");
            Ok(Self {
                lib,
                handle,
                destroy,
                _node: node,
            })
        }
    }

    fn allocate(&self, width: u32, height: u32, modifiers: &[u64]) -> Result<Buffer> {
        // SAFETY: all symbols have the signatures in gbm.h. Buffer owns the
        // returned BO and each successful export transfers one fd to us.
        unsafe {
            let destroy = *self.lib.get::<Destroy>(b"gbm_bo_destroy")?;
            let create = self
                .lib
                .get::<CreateBuffer>(b"gbm_bo_create_with_modifiers2")?;
            let handle = create(
                self.handle,
                width,
                height,
                XRGB8888,
                modifiers.as_ptr(),
                modifiers.len().try_into()?,
                GBM_BO_USE_RENDERING,
            );
            ensure!(
                !handle.is_null(),
                "no advertised XRGB8888 modifier could be allocated"
            );
            let mut buffer = Buffer {
                handle,
                destroy,
                planes: Vec::new(),
                modifier: 0,
            };
            let modifier = self
                .lib
                .get::<unsafe extern "C" fn(Handle) -> u64>(b"gbm_bo_get_modifier")?;
            buffer.modifier = modifier(handle);
            ensure!(
                modifiers.contains(&buffer.modifier),
                "GBM chose an unadvertised modifier"
            );
            let count = self
                .lib
                .get::<unsafe extern "C" fn(Handle) -> i32>(b"gbm_bo_get_plane_count")?;
            let fd = self
                .lib
                .get::<unsafe extern "C" fn(Handle, i32) -> i32>(b"gbm_bo_get_fd_for_plane")?;
            let stride = self.lib.get::<PlaneValue>(b"gbm_bo_get_stride_for_plane")?;
            let offset = self.lib.get::<PlaneValue>(b"gbm_bo_get_offset")?;
            let count = count(handle);
            ensure!((1..=4).contains(&count), "invalid GBM plane count");
            for i in 0..count {
                let exported = fd(handle, i);
                ensure!(exported >= 0, "could not export GBM plane {i}");
                buffer.planes.push(Plane {
                    fd: OwnedFd::from_raw_fd(exported),
                    stride: stride(handle, i),
                    offset: offset(handle, i),
                });
            }
            Ok(buffer)
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: created once by this library and the node is still open.
        unsafe { (self.destroy)(self.handle) };
    }
}

pub(super) struct Plane {
    pub fd: OwnedFd,
    pub stride: u32,
    pub offset: u32,
}

struct Buffer {
    handle: Handle,
    destroy: Destroy,
    planes: Vec<Plane>,
    modifier: u64,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: the owner drops the BO before its GBM device.
        unsafe { (self.destroy)(self.handle) };
    }
}

struct GlReadback {
    api: egl::DynamicInstance<egl::EGL1_5>,
    display: egl::Display,
    context: Option<egl::Context>,
    image: Option<egl::Image>,
    gl: Option<glow::Context>,
    texture: Option<glow::Texture>,
    framebuffer: Option<glow::Framebuffer>,
    pbo: Option<glow::Buffer>,
}

impl GlReadback {
    fn new(device: &Device, buffer: &Buffer, width: i32, height: i32) -> Result<Self> {
        // SAFETY: use the system EGL implementation with our live GBM device.
        unsafe {
            let api =
                egl::DynamicInstance::<egl::EGL1_5>::load_required().context("loading EGL 1.5")?;
            let display =
                api.get_platform_display(EGL_PLATFORM_GBM, device.handle, &[egl::ATTRIB_NONE])?;
            if let Err(e) = api.initialize(display) {
                let _ = api.terminate(display);
                return Err(e.into());
            }
            let mut reader = Self {
                api,
                display,
                context: None,
                image: None,
                gl: None,
                texture: None,
                framebuffer: None,
                pbo: None,
            };
            // On any error from here on, Drop releases the EGL/GL objects
            // already created before the sender falls back to shared memory.
            reader.init(buffer, width, height)?;
            Ok(reader)
        }
    }

    unsafe fn init(&mut self, buffer: &Buffer, width: i32, height: i32) -> Result<()> {
        unsafe {
            let api = &self.api;
            let display = self.display;
            api.bind_api(egl::OPENGL_ES_API)?;
            let config = api
                .choose_first_config(
                    display,
                    &[
                        egl::RENDERABLE_TYPE,
                        egl::OPENGL_ES3_BIT,
                        egl::SURFACE_TYPE,
                        egl::PBUFFER_BIT,
                        egl::NONE,
                    ],
                )?
                .context("no EGL GLES 3 configuration")?;
            let context = api.create_context(
                display,
                config,
                None,
                &[egl::CONTEXT_CLIENT_VERSION, 3, egl::NONE],
            )?;
            self.context = Some(context);
            api.make_current(display, None, None, Some(context))?;
            let mut attributes = vec![
                egl::WIDTH as usize,
                width as usize,
                egl::HEIGHT as usize,
                height as usize,
                EGL_LINUX_DRM_FOURCC,
                XRGB8888 as usize,
            ];
            for (keys, plane) in PLANE_ATTRIBUTES.iter().zip(&buffer.planes) {
                let values = [
                    plane.fd.as_raw_fd() as usize,
                    plane.offset as usize,
                    plane.stride as usize,
                    buffer.modifier as u32 as usize,
                    (buffer.modifier >> 32) as usize,
                ];
                for (&key, value) in keys.iter().zip(values) {
                    attributes.extend([key, value]);
                }
            }
            attributes.push(egl::ATTRIB_NONE);
            let image = api.create_image(
                display,
                egl::Context::from_ptr(ptr::null_mut()),
                EGL_LINUX_DMA_BUF,
                egl::ClientBuffer::from_ptr(ptr::null_mut()),
                &attributes,
            )?;
            self.image = Some(image);
            let attach = api
                .get_proc_address("glEGLImageTargetTexture2DOES")
                .context("missing GL_OES_EGL_image")?;
            let attach: unsafe extern "system" fn(u32, Handle) = std::mem::transmute(attach);
            let gl = glow::Context::from_loader_function(|symbol| {
                api.get_proc_address(symbol)
                    .map_or(ptr::null(), |f| f as *const c_void)
            });
            let texture = gl.create_texture().map_err(anyhow::Error::msg)?;
            self.gl = Some(gl);
            self.texture = Some(texture);
            let gl = self.gl.as_ref().expect("just set");
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            attach(glow::TEXTURE_2D, image.as_ptr());
            let framebuffer = gl.create_framebuffer().map_err(anyhow::Error::msg)?;
            self.framebuffer = Some(framebuffer);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            ensure!(
                gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE,
                "DMA-BUF texture is not readable"
            );
            let pbo = gl.create_buffer().map_err(anyhow::Error::msg)?;
            self.pbo = Some(pbo);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(pbo));
            let len = width
                .checked_mul(height)
                .and_then(|n| n.checked_mul(4))
                .context("capture buffer size overflow")?;
            gl.buffer_data_size(glow::PIXEL_PACK_BUFFER, len, glow::STREAM_READ);
            ensure!(
                gl.get_error() == glow::NO_ERROR,
                "could not allocate GL readback buffer"
            );
            Ok(())
        }
    }
}

impl Drop for GlReadback {
    fn drop(&mut self) {
        if let Some(gl) = self.gl.as_ref() {
            unsafe {
                if let Some(pbo) = self.pbo.take() {
                    gl.delete_buffer(pbo);
                }
                if let Some(framebuffer) = self.framebuffer.take() {
                    gl.delete_framebuffer(framebuffer);
                }
                if let Some(texture) = self.texture.take() {
                    gl.delete_texture(texture);
                }
            }
        }
        self.gl = None;
        if let Some(image) = self.image.take() {
            let _ = self.api.destroy_image(self.display, image);
        }
        let _ = self.api.make_current(self.display, None, None, None);
        if let Some(context) = self.context.take() {
            let _ = self.api.destroy_context(self.display, context);
        }
        let _ = self.api.terminate(self.display);
    }
}

pub(super) struct Readback {
    // Drop context and buffer before the GBM device and its library.
    gl: GlReadback,
    buffer: Buffer,
    _device: Device,
    width: i32,
    height: i32,
    len: usize,
}

impl Readback {
    pub fn new(node: u64, width: u32, height: u32, modifiers: &[u64]) -> Result<Self> {
        ensure!(
            width > 0 && height > 0 && !modifiers.is_empty(),
            "invalid DMA-BUF constraints"
        );
        let device = Device::open(node)?;
        let buffer = device.allocate(width, height, modifiers)?;
        let (width, height) = (width.try_into()?, height.try_into()?);
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .context("capture buffer size overflow")?;
        ensure!(len <= i32::MAX as usize, "capture buffer too large");
        let gl = GlReadback::new(&device, &buffer, width, height)?;
        Ok(Self {
            gl,
            buffer,
            _device: device,
            width,
            height,
            len,
        })
    }

    pub fn planes(&self) -> &[Plane] {
        &self.buffer.planes
    }
    pub fn modifier(&self) -> u64 {
        self.buffer.modifier
    }

    pub fn read(&self, pixels: &mut Vec<u8>) -> Result<()> {
        let gl = self.gl.gl.as_ref().expect("initialized");
        // Checked at allocation time. The frame-ready event precedes this
        // read and the capture buffer is not reattached until it returns.
        let len = i32::try_from(self.len).context("capture buffer too large")?;
        // SAFETY: the thread owns the current GL context, framebuffer and
        // pixel pack buffer. The mapped range is read before unmapping.
        unsafe {
            gl.read_pixels(
                0,
                0,
                self.width,
                self.height,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::BufferOffset(0),
            );
            ensure!(
                gl.get_error() == glow::NO_ERROR,
                "GPU frame readback failed"
            );
            let ptr = gl.map_buffer_range(glow::PIXEL_PACK_BUFFER, 0, len, glow::MAP_READ_BIT);
            ensure!(!ptr.is_null(), "could not map GL readback buffer");
            pixels.clear();
            pixels.extend_from_slice(std::slice::from_raw_parts(ptr, self.len));
            gl.unmap_buffer(glow::PIXEL_PACK_BUFFER);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_ids_take_native_32_or_64_bit_dev_t() {
        assert_eq!(parse_dev_t(&[1, 0, 0, 0]), Some(1));
        assert_eq!(
            parse_dev_t(&[0x78, 0x56, 0x34, 0x12, 0, 0, 0, 0]),
            Some(0x1234_5678)
        );
        assert_eq!(parse_dev_t(&[]), None);
        assert_eq!(parse_dev_t(&[1, 2, 3]), None);
    }

    #[test]
    fn modifiers_drop_only_the_invalid_sentinel_and_partial_tail() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1u64.to_ne_bytes());
        bytes.extend_from_slice(&DRM_FORMAT_MOD_INVALID.to_ne_bytes());
        bytes.extend_from_slice(&2u64.to_ne_bytes());
        bytes.push(9);
        assert_eq!(parse_modifiers(&bytes), vec![1, 2]);
        assert!(parse_modifiers(&[0; 4]).is_empty());
    }
}
