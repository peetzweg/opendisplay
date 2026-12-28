//! FFI/COM layer for decoding: D3D11 devices and the Microsoft H.264 decoder MFT, either with
//! DXVA output that stays on the GPU (zero-copy) or in software with an upload. All
//! decode-related `unsafe` lives in this file.

use crate::nv12::{self, Nv12};
use std::ffi::c_void;
use std::marker::PhantomData;
use std::mem::{ManuallyDrop, MaybeUninit};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, HMODULE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1, D3D11_SRV_DIMENSION_TEXTURE2DARRAY,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_NV12, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter, IDXGIAdapter1, IDXGIFactory1,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{BOOL, Error, GUID, Interface, Result};

/// CLSID_CMSH264DecoderMFT (msmpeg2vdec.dll); not exported by the windows crate.
const CLSID_MSH264_DECODER: GUID = GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);

/// COM (MTA) and Media Foundation on the calling thread, shut down again when dropped. Each
/// [CoInitializeEx] and [MFStartup] must be balanced on the thread that made it, so this is not
/// `Send`. Start it before and drop it after every COM, D3D and MF object of the thread.
///
/// [CoInitializeEx]: https://learn.microsoft.com/en-us/windows/win32/api/combaseapi/nf-combaseapi-coinitializeex
/// [MFStartup]: https://learn.microsoft.com/en-us/windows/win32/api/mfapi/nf-mfapi-mfstartup
pub struct Runtime(PhantomData<*const ()>);

impl Runtime {
    pub fn start() -> Result<Self> {
        // SAFETY: init calls on this thread; a failed MFStartup undoes the COM init it followed.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                CoUninitialize();
                return Err(e);
            }
        }
        Ok(Self(PhantomData))
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: balances `start` on the same thread (the type is not Send).
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    /// For the hardware decoder; None where the device has no video support.
    manager: Option<IMFDXGIDeviceManager>,
}

impl Gpu {
    /// A D3D11 device on `adapter` (the default one if None) for a thread whose [`Runtime`] is
    /// running. A device without video support, or whose DXGI device manager cannot be set up,
    /// still renders: the software path presents with it.
    pub fn new(_runtime: &Runtime, adapter: Option<&Adapter>) -> Result<Self> {
        // SAFETY: standard init calls; out-params are local Options filled by the callee.
        unsafe {
            let adapter = adapter
                .map(|a| a.adapter.cast::<IDXGIAdapter>())
                .transpose()?;
            // An explicit adapter requires the UNKNOWN driver type.
            let driver = if adapter.is_some() {
                D3D_DRIVER_TYPE_UNKNOWN
            } else {
                D3D_DRIVER_TYPE_HARDWARE
            };
            let create = |flags| {
                let (mut device, mut context) = (None, None);
                D3D11CreateDevice(
                    adapter.as_ref(),
                    driver,
                    HMODULE::default(),
                    flags,
                    Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
                .map(|()| (device.unwrap(), context.unwrap()))
            };
            let (device, context, video) = match create(
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            ) {
                Ok((d, c)) => (d, c, true),
                Err(e) => {
                    log::warn!("no video device on this adapter ({e}); rendering only");
                    let (d, c) = create(D3D11_CREATE_DEVICE_BGRA_SUPPORT)?;
                    (d, c, false)
                }
            };
            // The MFT touches the device from its own threads.
            let _ = context
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
            let manager = video
                .then(|| {
                    let (mut token, mut manager) = (0, None);
                    MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
                    let manager = manager.unwrap();
                    manager.ResetDevice(&device, token)?;
                    Ok::<_, Error>(manager)
                })
                .transpose()
                .unwrap_or_else(|e| {
                    log::warn!("no DXGI device manager ({e}); rendering only");
                    None
                });
            Ok(Self {
                device,
                context,
                manager,
            })
        }
    }

    /// Why the device is gone (driver reset or update, adapter removed), if it is. Every later
    /// call on it fails, so this is the one check that tells a lost device from a failed call
    /// ([GetDeviceRemovedReason]).
    ///
    /// [GetDeviceRemovedReason]: https://learn.microsoft.com/en-us/windows/win32/api/d3d11/nf-d3d11-id3d11device-getdeviceremovedreason
    pub fn removed(&self) -> Option<Error> {
        // SAFETY: a query on our own device.
        unsafe { self.device.GetDeviceRemovedReason() }.err()
    }

    /// Blocks until the GPU has finished all submitted work. Measurement only; never in the live path.
    pub fn finish(&self) -> Result<()> {
        // SAFETY: event query on our own device; GetData writes a BOOL into `done` once ready.
        unsafe {
            let mut q = None;
            self.device.CreateQuery(
                &D3D11_QUERY_DESC {
                    Query: D3D11_QUERY_EVENT,
                    MiscFlags: 0,
                },
                Some(&mut q),
            )?;
            let q = q.unwrap();
            self.context.End(&q);
            let mut done = BOOL(0);
            while done.0 == 0 {
                self.context.GetData(
                    &q,
                    Some(&mut done as *mut _ as *mut c_void),
                    size_of::<BOOL>() as u32,
                    0,
                )?;
            }
            Ok(())
        }
    }
}

/// A hardware graphics adapter that may decode (the Microsoft Basic Render Driver is left out).
pub struct Adapter {
    adapter: IDXGIAdapter1,
    pub name: String,
    pub luid: String,
}

/// The hardware adapters: the one with an output named `monitor` first (presenting from it
/// needs no copy between adapters), then the others in DXGI's order.
pub fn adapters(monitor: Option<&[u16; 32]>) -> Vec<Adapter> {
    // SAFETY: DXGI enumeration; each call returns an owned COM object or an error that ends the loop.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return Vec::new();
        };
        let mut all: Vec<(bool, Adapter)> = (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .filter_map(|a| {
                let d = a.GetDesc1().ok()?;
                if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    return None;
                }
                let drives = monitor.is_some_and(|m| {
                    (0..)
                        .map_while(|j| a.EnumOutputs(j).ok())
                        .any(|o| o.GetDesc().is_ok_and(|d| d.DeviceName == *m))
                });
                let n = d.Description.iter().position(|&c| c == 0);
                let adapter = Adapter {
                    name: String::from_utf16_lossy(&d.Description[..n.unwrap_or(128)]),
                    luid: format!(
                        "{:08x}:{:08x}",
                        d.AdapterLuid.HighPart, d.AdapterLuid.LowPart
                    ),
                    adapter: a,
                };
                Some((!drives, adapter))
            })
            .collect();
        // Stable: the others keep DXGI's order.
        all.sort_by_key(|(other, _)| *other);
        all.into_iter().map(|(_, a)| a).collect()
    }
}

/// A decoded NV12 picture on the presenting device: a slice of the decoder's texture array, or
/// the decoder's [`Surface`] holding a copy. Holding a slice keeps the decoder from reusing it.
/// Built only by [`Decoder`], which checks that the visible size fits the texture and
/// the slice exists.
pub struct Frame {
    texture: ID3D11Texture2D,
    index: u32,
    /// Visible size from the SPS cropping window.
    width: u32,
    height: u32,
    _sample: Option<IMFSample>,
}

impl Frame {
    /// Visible size, px.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The texture and the subresource holding this picture.
    pub(crate) fn surface(&self) -> (&ID3D11Texture2D, u32) {
        (&self.texture, self.index)
    }

    /// Copies the visible picture to the CPU as NV12 (Y rows, then interleaved UV rows).
    /// Verification only: it stalls the GPU.
    pub fn read_nv12(&self, gpu: &Gpu) -> Result<Vec<u8>> {
        // SAFETY: staging copy of our own texture. The mapped pointer is read only at the ranges
        // `Nv12` computed from the staging texture's size and the mapping's RowPitch, which for
        // NV12 spans RowPitch x Height luma rows and RowPitch x Height/2 chroma rows.
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            self.texture.GetDesc(&mut desc);
            if desc.Format != DXGI_FORMAT_NV12 {
                return Err(Error::new(E_FAIL, "picture is not NV12"));
            }
            let staging = nv12_texture(
                &gpu.device,
                (desc.Width, desc.Height),
                D3D11_USAGE_STAGING,
                0,
                D3D11_CPU_ACCESS_READ.0 as u32,
            )?;
            gpu.context.CopySubresourceRegion(
                &staging,
                0,
                0,
                0,
                0,
                &self.texture,
                self.index,
                None,
            );
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            gpu.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let _unmap = Unmap(&gpu.context, &staging);
            let layout = Nv12::new(self.size(), (desc.Width, desc.Height), m.RowPitch as usize)
                .ok_or_else(|| {
                    Error::new(E_FAIL, "mapped NV12 picture does not fit its surface")
                })?;
            // Row by row: the pitch padding between rows is never written, so no slice covers it.
            let mut out = Vec::with_capacity(layout.packed_len());
            for r in layout.rows() {
                let row = (m.pData as *const u8).add(r.start);
                out.extend_from_slice(std::slice::from_raw_parts(row, r.len()));
            }
            Ok(out)
        }
    }
}

/// Unmaps subresource 0 of a mapped resource when dropped, on every return path.
struct Unmap<'a>(&'a ID3D11DeviceContext, &'a ID3D11Texture2D);

impl Drop for Unmap<'_> {
    fn drop(&mut self) {
        // SAFETY: the resource was mapped by this context, and is unmapped once.
        unsafe { self.0.Unmap(self.1, 0) };
    }
}

/// Views on one plane of slice `index` of an NV12 texture: luma as R8, chroma as R8G8.
pub(crate) fn plane_view(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
    index: u32,
    format: DXGI_FORMAT,
) -> Result<ID3D11ShaderResourceView> {
    let desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2DARRAY,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2DArray: D3D11_TEX2D_ARRAY_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
                FirstArraySlice: index,
                ArraySize: 1,
            },
        },
    };
    let mut v = None;
    // SAFETY: a view on a live texture of this device; the out-param is a local Option.
    unsafe { device.CreateShaderResourceView(texture, Some(&desc), Some(&mut v))? };
    v.ok_or_else(|| Error::new(E_FAIL, "no shader resource view"))
}

/// A reusable NV12 texture the presenter samples, for pictures it cannot sample where the decoder
/// left them: a GPU copy of a decoder slice, or a software picture uploaded through `staging`.
/// Recreated only when the size changes. Copies, uploads and draws run in order on one immediate
/// context, so redrawing an older picture after a newer one arrived shows the newer one, whole.
struct Surface {
    texture: ID3D11Texture2D,
    staging: Option<ID3D11Texture2D>,
    size: (u32, u32),
}

impl Surface {
    /// The surface in `slot`, made for `size` (with a staging texture for uploads) if needed.
    fn get<'a>(
        slot: &'a mut Option<Self>,
        device: &ID3D11Device,
        size: (u32, u32),
        upload: bool,
    ) -> Result<&'a Self> {
        if !slot
            .as_ref()
            .is_some_and(|s| s.size == size && s.staging.is_some() == upload)
        {
            *slot = None;
            let texture = nv12_texture(
                device,
                size,
                D3D11_USAGE_DEFAULT,
                D3D11_BIND_SHADER_RESOURCE.0 as u32,
                0,
            )?;
            let staging = upload
                .then(|| {
                    nv12_texture(
                        device,
                        size,
                        D3D11_USAGE_STAGING,
                        0,
                        D3D11_CPU_ACCESS_WRITE.0 as u32,
                    )
                })
                .transpose()?;
            log::info!("picture surface {}x{}", size.0, size.1);
            *slot = Some(Self {
                texture,
                staging,
                size,
            });
        }
        Ok(slot.as_ref().unwrap())
    }
}

fn nv12_texture(
    device: &ID3D11Device,
    (width, height): (u32, u32),
    usage: D3D11_USAGE,
    bind: u32,
    cpu: u32,
) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: usage,
        BindFlags: bind,
        CPUAccessFlags: cpu,
        MiscFlags: 0,
    };
    let mut t = None;
    // SAFETY: a texture from a local descriptor; the out-param is a local Option.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut t))? };
    t.ok_or_else(|| Error::new(E_FAIL, "no texture"))
}

/// A locked media buffer's bytes and row pitch, unlocked when dropped.
struct Locked {
    buffer: IMFMediaBuffer,
    ptr: *const u8,
    len: usize,
    pitch: usize,
}

impl Locked {
    /// Locks `buffer`, one of our own plain memory buffers, for reading rows of `stride` bytes
    /// (the output type's).
    ///
    /// # Safety
    /// `buffer` must hold a picture written by the decoder; nothing else may lock it meanwhile.
    unsafe fn new(buffer: &IMFMediaBuffer, stride: i32) -> Result<Self> {
        let pitch = usize::try_from(stride)
            .ok()
            .filter(|&p| p > 0)
            .ok_or_else(|| Error::new(E_FAIL, format!("NV12 picture with row pitch {stride}")))?;
        let (mut p, mut len) = (std::ptr::null_mut(), 0);
        // SAFETY: balanced by the unlock in Drop once it succeeded.
        unsafe { buffer.Lock(&mut p, None, Some(&mut len))? };
        Ok(Self {
            buffer: buffer.clone(),
            ptr: p,
            len: len as usize,
            pitch,
        })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: the lock gave `len` readable bytes at `ptr`, valid until the unlock in Drop.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: balances the lock taken in `new`.
        let _ = unsafe { self.buffer.Unlock() };
    }
}

/// The Microsoft H.264 decoder MFT in low-latency mode. In hardware (a [`Gpu`] with a device
/// manager) it writes D3D11 surfaces that the presenter samples in place, or copies first where
/// the driver does not let a shader read them. In software it writes system memory, which is
/// uploaded to the presenting device.
pub struct Decoder {
    mft: IMFTransform,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    software: bool,
    /// Visible size; coded (padded) size and the output type's stride, for software pictures.
    size: (u32, u32),
    coded: (u32, u32),
    stride: i32,
    info: MFT_OUTPUT_STREAM_INFO,
    /// Software: an output sample the MFT has not written into yet.
    out: Option<IMFSample>,
    /// Hardware: whether the presenter can sample decoder surfaces, known from the first picture.
    direct: Option<bool>,
    surface: Option<Surface>,
    time: i64,
}

impl Decoder {
    /// A decoder on `gpu` (hardware), or one on the CPU whose pictures go to `gpu` (software).
    pub fn new(gpu: &Gpu, software: bool) -> Result<Self> {
        // SAFETY: COM calls on a freshly created MFT; the manager pointer outlives the MFT's use
        // because Gpu outlives every Decoder (the decode thread owns both).
        unsafe {
            let mft: IMFTransform =
                CoCreateInstance(&CLSID_MSH264_DECODER, None, CLSCTX_INPROC_SERVER)?;
            let attrs = mft.GetAttributes()?;
            let manager = if software {
                None
            } else {
                let m = gpu.manager.as_ref().ok_or_else(|| {
                    Error::new(E_FAIL, "the graphics device has no video decode support")
                })?;
                if attrs.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or(0) == 0 {
                    return Err(Error::new(E_FAIL, "H.264 decoder MFT is not D3D11-aware"));
                }
                Some(m)
            };
            attrs.SetUINT32(&CODECAPI_AVLowLatencyMode, 1)?;
            if let Some(m) = manager {
                mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, m.as_raw() as usize)?;
            }

            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            mft.SetInputType(0, &input, 0)?;
            if !software {
                // Ask for surfaces the presenter's shader can sample; checked on the first picture.
                mft.GetOutputStreamAttributes(0)?.SetUINT32(
                    &MF_SA_D3D11_BINDFLAGS,
                    (D3D11_BIND_DECODER.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                )?;
            }

            let mut d = Self {
                mft,
                device: gpu.device.clone(),
                context: gpu.context.clone(),
                software,
                size: (0, 0),
                coded: (0, 0),
                stride: 0,
                info: MFT_OUTPUT_STREAM_INFO::default(),
                out: None,
                direct: None,
                surface: None,
                time: 0,
            };
            d.set_output_type()?;
            d.mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            d.mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(d)
        }
    }

    /// Decodes one access unit (Annex B, 4-byte start codes); returns the newest picture produced.
    pub fn decode(&mut self, au: &[u8]) -> Result<Option<Frame>> {
        let sample = self.input_sample(au)?;
        // SAFETY: COM call with a valid sample.
        match unsafe { self.mft.ProcessInput(0, &sample, 0) } {
            Err(e) if e.code() == MF_E_NOTACCEPTING => {
                let earlier = self.pull()?;
                unsafe { self.mft.ProcessInput(0, &sample, 0)? };
                Ok(self.pull()?.or(earlier))
            }
            r => {
                r?;
                self.pull()
            }
        }
    }

    /// A new sample holding a copy of `au`. Each one is fresh: the MFT may keep an input sample
    /// as long as it likes ([ProcessInput]), and nothing reliable says when it is done with one.
    ///
    /// [ProcessInput]: https://learn.microsoft.com/en-us/windows/win32/api/mftransform/nf-mftransform-imftransform-processinput
    fn input_sample(&mut self, au: &[u8]) -> Result<IMFSample> {
        let len = u32::try_from(au.len())
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| {
                Error::new(E_INVALIDARG, format!("access unit of {} bytes", au.len()))
            })?;
        // SAFETY: plain MF calls; the copy writes au.len() bytes into a locked buffer whose
        // max length was checked to be at least that.
        unsafe {
            let buf = MFCreateMemoryBuffer(len)?;
            let (mut p, mut max) = (std::ptr::null_mut(), 0);
            buf.Lock(&mut p, Some(&mut max), None)?;
            if max >= len {
                std::ptr::copy_nonoverlapping(au.as_ptr(), p, au.len());
            }
            buf.Unlock()?;
            if max < len {
                return Err(Error::new(E_FAIL, "media buffer smaller than asked for"));
            }
            buf.SetCurrentLength(len)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            self.time += 1;
            sample.SetSampleTime(self.time)?;
            Ok(sample)
        }
    }

    fn pull(&mut self) -> Result<Option<Frame>> {
        let mut newest = None;
        loop {
            // Hardware: the MFT allocates its D3D11 output samples. Software: ours.
            let ours = if self.software {
                Some(self.out_sample()?)
            } else {
                None
            };
            let mut out = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(ours),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0;
            // SAFETY: we take back ownership of the sample and events in `out` after the call,
            // whether we passed the sample in or the MFT wrote it.
            let r = unsafe { self.mft.ProcessOutput(0, &mut out, &mut status) };
            let sample = unsafe { ManuallyDrop::take(&mut out[0].pSample) };
            drop(unsafe { ManuallyDrop::take(&mut out[0].pEvents) });
            // Bits 8 and 9 hold one value, not flags: NO_SAMPLE (0x300) also has the bits of
            // FORMAT_CHANGE (0x100) and STREAM_END (0x200) ([MFT_OUTPUT_DATA_BUFFER_FLAGS]).
            //
            // [MFT_OUTPUT_DATA_BUFFER_FLAGS]: https://learn.microsoft.com/en-us/windows/win32/api/mftransform/ne-mftransform-_mft_output_data_buffer_flags
            let field = out[0].dwStatus & MFT_OUTPUT_DATA_BUFFER_NO_SAMPLE.0 as u32;
            match r {
                Ok(()) if field == MFT_OUTPUT_DATA_BUFFER_FORMAT_CHANGE.0 as u32 => {
                    self.set_output_type()?
                }
                Ok(()) => {
                    let no_sample = field == MFT_OUTPUT_DATA_BUFFER_NO_SAMPLE.0 as u32;
                    if let Some(s) = sample.filter(|_| !no_sample)
                        && let Some(f) = self.picture(s)?
                    {
                        newest = Some(f);
                    }
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                    // Nothing was written: keep the sample for the next call.
                    if self.software {
                        self.out = sample;
                    }
                    return Ok(newest);
                }
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.set_output_type()?,
                Err(e) => return Err(e),
            }
        }
    }

    /// Our output sample, sized and aligned as the MFT asked; made again after a stream change.
    fn out_sample(&mut self) -> Result<IMFSample> {
        if self.out.is_none() {
            if self.info.cbSize == 0 {
                return Err(Error::new(E_FAIL, "the decoder gave no output size"));
            }
            // SAFETY: plain MF allocations.
            unsafe {
                let buf = MFCreateAlignedMemoryBuffer(
                    self.info.cbSize,
                    self.info.cbAlignment.saturating_sub(1),
                )?;
                let s = MFCreateSample()?;
                s.AddBuffer(&buf)?;
                self.out = Some(s);
            }
        }
        // Never one the MFT already wrote into: handed that back, Microsoft's software H.264
        // decoder fails every frame (CopyDecodedFrame, E_FAIL; seen on Windows 11 ARM64).
        Ok(self.out.take().unwrap())
    }

    fn picture(&mut self, sample: IMFSample) -> Result<Option<Frame>> {
        if self.software {
            self.upload(&sample)
        } else {
            self.frame(sample).map(Some)
        }
    }

    fn frame(&mut self, sample: IMFSample) -> Result<Frame> {
        // SAFETY: GetResource writes an AddRef'd ID3D11Texture2D pointer into the Option, whose layout is a nullable pointer.
        unsafe {
            let dxgi: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            let mut texture: Option<ID3D11Texture2D> = None;
            dxgi.GetResource(
                &ID3D11Texture2D::IID,
                &mut texture as *mut _ as *mut *mut c_void,
            )?;
            let texture =
                texture.ok_or_else(|| Error::new(E_FAIL, "no texture in decoder output"))?;
            let index = dxgi.GetSubresourceIndex()?;
            let mut td = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut td);
            // The views and copies of this picture rely on both.
            if index >= td.ArraySize.saturating_mul(td.MipLevels)
                || Nv12::new(self.size, (td.Width, td.Height), td.Width as usize).is_none()
            {
                return Err(Error::new(
                    E_FAIL,
                    format!(
                        "decoder output {}x{} slice {index} does not fit its {}x{}x{} texture",
                        self.size.0, self.size.1, td.Width, td.Height, td.ArraySize
                    ),
                ));
            }
            // Decoder arrays may refuse shader views even when asked for them (D3D11_BIND_FLAG):
            // try real views once, and copy each picture if they are refused.
            let direct = *self.direct.get_or_insert_with(|| {
                let probe = if td.BindFlags & D3D11_BIND_SHADER_RESOURCE.0 as u32 == 0 {
                    Err(Error::new(E_FAIL, "no shader bind flag"))
                } else {
                    plane_view(&self.device, &texture, index, DXGI_FORMAT_R8_UNORM).and_then(|_| {
                        plane_view(&self.device, &texture, index, DXGI_FORMAT_R8G8_UNORM)
                    })
                };
                match &probe {
                    Ok(_) => log::info!("presenting decoder surfaces in place"),
                    Err(e) => log::info!("decoder surfaces cannot be sampled ({e}): copying"),
                }
                probe.is_ok()
            });
            // A copy no longer needs the decoder's sample: its surface may be reused at once.
            let (texture, index, sample) = if direct {
                (texture, index, Some(sample))
            } else {
                let s = Surface::get(
                    &mut self.surface,
                    &self.device,
                    (td.Width, td.Height),
                    false,
                )?;
                self.context
                    .CopySubresourceRegion(&s.texture, 0, 0, 0, 0, &texture, index, None);
                (s.texture.clone(), 0, None)
            };
            Ok(Frame {
                texture,
                index,
                width: self.size.0,
                height: self.size.1,
                _sample: sample,
            })
        }
    }

    /// Uploads a software picture into the reusable surface. None for an empty buffer.
    fn upload(&mut self, sample: &IMFSample) -> Result<Option<Frame>> {
        let bad = |what| Error::new(E_FAIL, format!("software picture {what}"));
        // SAFETY: the buffer is read through `Locked` within the length it reported; the staging
        // texture is written only at the ranges `Nv12` computed from its size and RowPitch, which
        // for NV12 maps RowPitch x Height luma and RowPitch x Height/2 chroma bytes.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            if buffer.GetCurrentLength()? == 0 {
                return Ok(None);
            }
            let src = Locked::new(&buffer, self.stride)?;
            let from = Nv12::new(self.size, self.coded, src.pitch)
                .ok_or_else(|| bad("does not fit its coded size"))?;
            let (w, h) = self.size;
            let size = (w + w % 2, h + h % 2);
            let s = Surface::get(&mut self.surface, &self.device, size, true)?;
            let staging = s.staging.as_ref().unwrap();
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(staging, 0, D3D11_MAP_WRITE, 0, Some(&mut m))?;
            let unmap = Unmap(&self.context, staging);
            let to = Nv12::new(self.size, size, m.RowPitch as usize)
                .ok_or_else(|| bad("does not fit the upload texture"))?;
            // A new staging texture has undefined contents (CreateTexture2D without initial data).
            let dst = std::slice::from_raw_parts_mut(m.pData.cast::<MaybeUninit<u8>>(), to.span());
            let copied = nv12::copy(src.bytes(), &from, dst, &to);
            drop(unmap);
            if !copied {
                return Err(bad("is shorter than its layout"));
            }
            self.context
                .CopySubresourceRegion(&s.texture, 0, 0, 0, 0, staging, 0, None);
            Ok(Some(Frame {
                texture: s.texture.clone(),
                index: 0,
                width: w,
                height: h,
                _sample: None,
            }))
        }
    }

    fn set_output_type(&mut self) -> Result<()> {
        // SAFETY: enumerating and setting media types on our MFT.
        unsafe {
            let mut i = 0;
            loop {
                let t = self.mft.GetOutputAvailableType(0, i)?;
                if t.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12 {
                    self.mft.SetOutputType(0, &t, 0)?;
                    self.size = visible_size(&t)?;
                    let fs = t.GetUINT64(&MF_MT_FRAME_SIZE)?;
                    self.coded = ((fs >> 32) as u32, fs as u32);
                    self.stride = t
                        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                        .map_or(self.coded.0 as i32, |s| s as i32);
                    // Asked again after every stream change: the output contract may change too.
                    self.info = self.mft.GetOutputStreamInfo(0)?;
                    self.out = None;
                    let provides =
                        self.info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
                    if !self.software && !provides {
                        return Err(Error::new(
                            E_FAIL,
                            "decoder does not output D3D11 surfaces (no hardware decode?)",
                        ));
                    }
                    if self.software && provides {
                        return Err(Error::new(
                            E_FAIL,
                            "software decoder insists on its own output samples",
                        ));
                    }
                    return Ok(());
                }
                i += 1;
            }
        }
    }
}

/// Visible size: the minimum display aperture (SPS cropping) if set, else the coded frame size.
/// shortcut: crop offsets are assumed 0 (true for every encoder that crops only right/bottom); handle if a sender crops top/left.
fn visible_size(t: &IMFMediaType) -> Result<(u32, u32)> {
    let mut area = MFVideoArea::default();
    // SAFETY: MFVideoArea is plain data and GetBlob writes at most the slice length.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(
            &mut area as *mut _ as *mut u8,
            size_of::<MFVideoArea>(),
        );
        if t.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None)
            .is_ok()
            && area.Area.cx > 0
            && area.Area.cy > 0
        {
            return Ok((area.Area.cx as u32, area.Area.cy as u32));
        }
        let fs = t.GetUINT64(&MF_MT_FRAME_SIZE)?;
        Ok(((fs >> 32) as u32, fs as u32))
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: messages to our own MFT. The stream is over: queued input goes, streaming ends.
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
        }
    }
}
