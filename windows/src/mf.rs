//! FFI/COM layer for decoding: a D3D11 device and the Microsoft H.264 decoder MFT with DXVA
//! output that stays on the GPU (zero-copy). All decode-related `unsafe` lives in this file.

use crate::nv12::Nv12;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, HMODULE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIAdapter1, IDXGIFactory1,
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
    manager: IMFDXGIDeviceManager,
}

impl Gpu {
    /// A D3D11 device for decode and present on a thread whose [`Runtime`] is running.
    /// Uses the adapter driving `monitor` (a GDI device name), so presenting needs no cross-GPU copy;
    /// the default adapter if None or not found.
    pub fn new(_runtime: &Runtime, monitor: Option<&[u16; 32]>) -> Result<Self> {
        // SAFETY: standard init calls; out-params are local Options filled by the callee.
        unsafe {
            let adapter = monitor.and_then(adapter_for);
            match &adapter {
                Some(a) => {
                    let d = a.GetDesc1()?;
                    let n = d
                        .Description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(d.Description.len());
                    log::info!("GPU: {}", String::from_utf16_lossy(&d.Description[..n]));
                }
                None => log::info!("GPU: default adapter"),
            }
            let adapter = adapter.map(|a| a.cast::<IDXGIAdapter>()).transpose()?;
            // An explicit adapter requires the UNKNOWN driver type.
            let driver = if adapter.is_some() {
                D3D_DRIVER_TYPE_UNKNOWN
            } else {
                D3D_DRIVER_TYPE_HARDWARE
            };
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                adapter.as_ref(),
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let (device, context) = (device.unwrap(), context.unwrap());
            // The MFT touches the device from its own threads.
            let _ = context
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            manager.ResetDevice(&device, token)?;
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

/// The adapter with an output named `monitor`, if any.
fn adapter_for(monitor: &[u16; 32]) -> Option<IDXGIAdapter1> {
    // SAFETY: DXGI enumeration; each call returns an owned COM object or an error that ends the loop.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .find(|a| {
                (0..)
                    .map_while(|j| a.EnumOutputs(j).ok())
                    .any(|o| o.GetDesc().is_ok_and(|d| d.DeviceName == *monitor))
            })
    }
}

/// A decoded NV12 picture, still on the GPU (a slice of the decoder's texture array).
/// Holding it keeps the decoder from reusing the surface. Built only by [`Decoder`], which checks
/// that the visible size fits the texture and the slice exists.
pub struct Frame {
    texture: ID3D11Texture2D,
    index: u32,
    /// Visible size from the SPS cropping window.
    width: u32,
    height: u32,
    _sample: IMFSample,
}

impl Frame {
    /// Visible size, px.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The decoder texture array and the subresource holding this picture.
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
                return Err(Error::new(E_FAIL, "decoder output is not NV12"));
            }
            desc.ArraySize = 1;
            desc.MipLevels = 1;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging = None;
            gpu.device
                .CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging = staging.unwrap();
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
            let mapped = std::slice::from_raw_parts(m.pData as *const u8, layout.span());
            let mut out = Vec::with_capacity(layout.packed_len());
            for r in layout.rows() {
                out.extend_from_slice(&mapped[r]);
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

/// Microsoft H.264 decoder MFT in low-latency mode with a DXGI device manager.
pub struct Decoder {
    mft: IMFTransform,
    size: (u32, u32),
    time: i64,
}

impl Decoder {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        // SAFETY: COM calls on a freshly created MFT; the manager pointer outlives the MFT's use
        // because Gpu outlives every Decoder (the decode thread owns both).
        unsafe {
            let mft: IMFTransform =
                CoCreateInstance(&CLSID_MSH264_DECODER, None, CLSCTX_INPROC_SERVER)?;
            let attrs = mft.GetAttributes()?;
            if attrs.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or(0) == 0 {
                return Err(Error::new(E_FAIL, "H.264 decoder MFT is not D3D11-aware"));
            }
            attrs.SetUINT32(&CODECAPI_AVLowLatencyMode, 1)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gpu.manager.as_raw() as usize)?;

            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            mft.SetInputType(0, &input, 0)?;
            // Output surfaces must be sampleable by the presenter's shader.
            let out_attrs = mft.GetOutputStreamAttributes(0)?;
            out_attrs.SetUINT32(
                &MF_SA_D3D11_BINDFLAGS,
                (D3D11_BIND_DECODER.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            )?;

            let mut d = Self {
                mft,
                size: (0, 0),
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
            let mut out = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(None),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0;
            // SAFETY: the MFT provides samples; we take ownership of whatever it wrote into `out`.
            let r = unsafe { self.mft.ProcessOutput(0, &mut out, &mut status) };
            let sample = unsafe { ManuallyDrop::take(&mut out[0].pSample) };
            drop(unsafe { ManuallyDrop::take(&mut out[0].pEvents) });
            match r {
                Ok(()) => {
                    if let Some(s) = sample {
                        newest = Some(self.frame(s)?);
                    }
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(newest),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.set_output_type()?,
                Err(e) => return Err(e),
            }
        }
    }

    fn frame(&self, sample: IMFSample) -> Result<Frame> {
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
            Ok(Frame {
                texture,
                index,
                width: self.size.0,
                height: self.size.1,
                _sample: sample,
            })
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
                    // Asked again after every stream change: the output contract may change too.
                    let flags = self.mft.GetOutputStreamInfo(0)?.dwFlags;
                    if flags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 == 0 {
                        return Err(Error::new(
                            E_FAIL,
                            "decoder does not output D3D11 surfaces (no hardware decode?)",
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
