//! Capture one monitor with DXGI Desktop Duplication. The pointer is never
//! part of the duplicated image; it travels as `cursor`/`cursorImg` (§6.2).

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{HANDLE, HMODULE, LUID};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory, WTSINFOEXW,
    WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS,
    GetUserObjectInformationW, OpenInputDesktop, SetThreadDesktop, UOI_NAME,
};
use windows::core::Interface;
use windows::core::PWSTR;

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    /// The adapter's name, e.g. "AMD Radeon(TM) Graphics".
    pub adapter: String,
    /// The adapter's LUID, to pick encoders that run on it.
    pub luid: LUID,
}

fn adapter_desc(adapter: &IDXGIAdapter1) -> (String, LUID, u32) {
    match unsafe { adapter.GetDesc1() } {
        Ok(d) => {
            let name = String::from_utf16_lossy(&d.Description);
            (
                name.trim_end_matches('\0').trim().to_string(),
                d.AdapterLuid,
                d.Flags,
            )
        }
        Err(_) => ("unknown adapter".into(), LUID::default(), 0),
    }
}

pub fn same_luid(a: LUID, b: LUID) -> bool {
    a.LowPart == b.LowPart && a.HighPart == b.HighPart
}

/// Real GPUs (no software rasterizer), least dedicated video memory first,
/// so an integrated GPU comes before a discrete one.
fn hardware_adapters() -> Vec<(IDXGIAdapter1, String, LUID)> {
    let mut out: Vec<(usize, IDXGIAdapter1, String, LUID)> = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return Vec::new();
        };
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else {
                break;
            };
            let Ok(d) = adapter.GetDesc1() else { continue };
            // 0x1414: Microsoft (Basic Render Driver and other virtual adapters).
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || d.VendorId == 0x1414 {
                continue;
            }
            let (name, luid, _) = adapter_desc(&adapter);
            out.push((d.DedicatedVideoMemory, adapter, name, luid));
        }
    }
    out.sort_by_key(|(mem, ..)| *mem);
    out.into_iter().map(|(_, a, n, l)| (a, n, l)).collect()
}

/// Hardware adapters as (name, LUID), integrated first.
pub fn adapters() -> Vec<(String, LUID)> {
    hardware_adapters()
        .into_iter()
        .map(|(_, n, l)| (n, l))
        .collect()
}

/// Hardware adapters other than `except`, integrated first (hybrid laptops).
pub fn other_adapters(except: LUID) -> Vec<IDXGIAdapter1> {
    hardware_adapters()
        .into_iter()
        .filter(|(_, _, l)| !same_luid(*l, except))
        .map(|(a, ..)| a)
        .collect()
}

/// On a PC with more than one GPU, the integrated (power-saving) one, as
/// (name, LUID): the virtual monitor should render there so the discrete
/// GPU can stay asleep. `None` with a single GPU.
pub fn power_saving_adapter() -> Option<(String, LUID)> {
    let all = hardware_adapters();
    if all.len() < 2 {
        return None;
    }
    all.into_iter().next().map(|(_, n, l)| (n, l))
}

/// The adapter and output that scan out `device_name` (`\\.\DISPLAYn`).
fn find_output(device_name: &str) -> Result<(IDXGIAdapter1, IDXGIOutput)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut seen = Vec::new();
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else {
                break;
            };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else {
                    break;
                };
                let desc = output.GetDesc()?;
                let name = String::from_utf16_lossy(&desc.DeviceName);
                let name = name.trim_end_matches('\0').to_string();
                if name.eq_ignore_ascii_case(device_name) {
                    return Ok((adapter, output));
                }
                seen.push(name);
            }
        }
        bail!(
            "no DXGI output {device_name} (outputs: {})",
            seen.join(", ")
        )
    }
}

/// A device on the GPU that scans out `device_name`, without duplicating it
/// (which the lock screen denies).
pub fn output_gpu(device_name: &str) -> Result<Gpu> {
    create_device(&find_output(device_name)?.0)
}

pub fn create_device(adapter: &IDXGIAdapter1) -> Result<Gpu> {
    unsafe {
        let mut device = None;
        let mut context = None;
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .context("D3D11CreateDevice")?;
        let device: ID3D11Device = device.context("no device")?;
        // Media Foundation uses the device from its own threads.
        if let Ok(mt) = device.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }
        let (name, luid, _) = adapter_desc(adapter);
        Ok(Gpu {
            device,
            context: context.context("no context")?,
            adapter: name,
            luid,
        })
    }
}

pub enum Grab {
    /// The desktop image changed; `Capturer::frame` holds it.
    New,
    /// Nothing changed within the timeout.
    Idle,
}

pub struct Capturer {
    pub gpu: Gpu,
    dup: IDXGIOutputDuplication,
    /// Our copy of the latest desktop image (BGRA), owned so the duplication
    /// frame can be released right away.
    pub frame: ID3D11Texture2D,
    /// Size of the duplicated surface. For a rotated screen (Windows
    /// "Landscape (flipped)", "Portrait") this is the monitor's native raster
    /// and the image is *not* turned upright: see `rotation`.
    pub width: u32,
    pub height: u32,
    /// How the duplicated surface is rotated relative to the desktop as the
    /// user sees it (IDENTITY for an ordinary screen).
    pub rotation: DXGI_MODE_ROTATION,
    pub have_frame: bool,
}

fn frame_texture(device: &ID3D11Device, width: u32, height: u32) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut frame = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut frame))? };
    frame.context("no texture")
}

/// Follow the input desktop (Winlogon/UAC secure desktop vs Default) so a
/// recreated duplication attaches to whatever is on screen when allowed.
fn attach_input_desktop() {
    unsafe {
        if let Ok(desk) = OpenInputDesktop(
            DESKTOP_CONTROL_FLAGS(0),
            false,
            DESKTOP_ACCESS_FLAGS(0x10000000),
        ) {
            let _ = SetThreadDesktop(desk);
        }
    }
}

/// Whether Windows shows the lock screen or a secure prompt (UAC,
/// Ctrl+Alt+Del): the input desktop is not this session's Default desktop
/// (a desktop we may not open is the secure one), or the session is locked.
pub fn screen_locked() -> bool {
    unsafe {
        let Ok(desk) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS)
        else {
            return true;
        };
        let mut name = [0u16; 32];
        let named = GetUserObjectInformationW(
            HANDLE(desk.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        )
        .is_ok();
        let _ = CloseDesktop(desk);
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        if named && !String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("Default") {
            return true;
        }
        let mut info = PWSTR::null();
        let mut bytes = 0u32;
        if WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut info,
            &mut bytes,
        )
        .is_err()
            || info.is_null()
        {
            return false;
        }
        let ex = &*(info.0 as *const WTSINFOEXW);
        let locked = bytes as usize >= size_of::<WTSINFOEXW>()
            && ex.Level == 1
            && ex.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32;
        WTSFreeMemory(info.0.cast());
        locked
    }
}

/// An opaque black image to stand in for the desktop while it may not be
/// shown (see `screen_locked`).
pub fn black_frame(gpu: &Gpu, width: u32, height: u32) -> Result<ID3D11Texture2D> {
    let frame = frame_texture(&gpu.device, width, height)?;
    unsafe {
        let mut view = None;
        gpu.device
            .CreateRenderTargetView(&frame, None, Some(&mut view))?;
        let view = view.context("no render target view")?;
        gpu.context
            .ClearRenderTargetView(&view, &[0.0, 0.0, 0.0, 1.0]);
    }
    Ok(frame)
}

impl Capturer {
    pub fn new(device_name: &str) -> Result<Self> {
        attach_input_desktop();
        let (adapter, output) = find_output(device_name)?;
        let gpu = create_device(&adapter)?;
        unsafe {
            let dup = match output.cast::<IDXGIOutput5>() {
                Ok(o5) => o5
                    .DuplicateOutput1(&gpu.device, 0, &[DXGI_FORMAT_B8G8R8A8_UNORM])
                    .context("DuplicateOutput1")?,
                Err(_) => output
                    .cast::<IDXGIOutput1>()?
                    .DuplicateOutput(&gpu.device)
                    .context("DuplicateOutput")?,
            };
            let dd = dup.GetDesc();
            let rotation = dd.Rotation;
            let quarter =
                rotation == DXGI_MODE_ROTATION_ROTATE90 || rotation == DXGI_MODE_ROTATION_ROTATE270;
            // The mode is the desktop's size; the surface of a screen turned
            // by a quarter is the other way round. The first frame tells for sure.
            let (mut width, mut height) = (dd.ModeDesc.Width, dd.ModeDesc.Height);
            if quarter {
                std::mem::swap(&mut width, &mut height);
            }
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            let mut first: Option<ID3D11Texture2D> = None;
            let acquired = dup.AcquireNextFrame(250, &mut info, &mut resource).is_ok();
            if acquired && let Some(tex) = resource.and_then(|r| r.cast::<ID3D11Texture2D>().ok()) {
                let mut d = D3D11_TEXTURE2D_DESC::default();
                tex.GetDesc(&mut d);
                (width, height) = (d.Width, d.Height);
                first = Some(tex);
            }
            let frame = frame_texture(&gpu.device, width, height)?;
            let mut have_frame = false;
            if let Some(tex) = first {
                gpu.context.CopyResource(&frame, &tex);
                have_frame = true;
            }
            if acquired {
                let _ = dup.ReleaseFrame();
            }
            Ok(Self {
                gpu,
                dup,
                frame,
                width,
                height,
                rotation,
                have_frame,
            })
        }
    }

    /// Wait up to `timeout_ms` for a new desktop image. An error means the
    /// duplication is gone (mode change, secure desktop, display removed):
    /// drop this capturer and build a new one.
    pub fn grab(&mut self, timeout_ms: u32) -> Result<Grab> {
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            match self
                .dup
                .AcquireNextFrame(timeout_ms, &mut info, &mut resource)
            {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(Grab::Idle),
                Err(e) => return Err(e).context("AcquireNextFrame"),
            }
            let result = (|| {
                // LastPresentTime 0: only the pointer moved.
                if info.LastPresentTime == 0 && self.have_frame {
                    return Ok(Grab::Idle);
                }
                let tex: ID3D11Texture2D = resource.context("no frame resource")?.cast()?;
                self.gpu.context.CopyResource(&self.frame, &tex);
                self.have_frame = true;
                Ok(Grab::New)
            })();
            let _ = self.dup.ReleaseFrame();
            result
        }
    }
}
