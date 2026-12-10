//! H.264 through the system FFmpeg: libx264 in software, a VA-API hardware
//! encoder ([`super::vaapi`]), or a V4L2 mem2mem hardware encoder. Capture hands us 4-byte RGB pixels in the compositor's
//! byte order ([`PixelFormat`]); swscale converts them to the encoder's
//! 4:2:0 format with BT.709 limited-range coefficients, which the
//! stream's VUI announces so the receiver converts back the same way
//! ([`Converter`], in parallel bands).

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Once;
use std::time::Instant;

use anyhow::{Context as _, Result, anyhow, bail};
use ff::format::Pixel;
use ff::util::color;
use ffmpeg_next as ff;
use opendisplay_proto::video::{AccessUnit, NalType, access_units, nal_units};

use super::convert::{Converter, band_count};
use super::stage::{YuvFrame, new_video};
use super::vaapi::HwFrames;
use super::{Encoded, EncoderSettings};
use crate::backend::PixelFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    X264,
    Vaapi,
    V4l2m2m,
}

pub struct FfmpegEncoder {
    enc: ff::encoder::Video,
    convert: Converter,
    yuv: ff::frame::Video,
    pts: i64,
    /// Capture instants of frames handed to the encoder, by pts. A hardware
    /// encoder may return a packet one call late.
    in_flight: VecDeque<(i64, Instant, Instant)>,
    /// Parameter sets from the last IDR, prepended to any IDR that arrives
    /// without them (§5.1). x264 repeats them itself; V4L2 drivers vary.
    param_sets: Vec<u8>,
    /// VA-API only: the surfaces `yuv` is uploaded into before encoding.
    hw: Option<HwFrames>,
}

static INIT: Once = Once::new();

fn init() {
    INIT.call_once(|| {
        let _ = ff::init();
        // FFmpeg's own log is noise next to ours (v4l2m2m probing in
        // particular logs every device it rejects).
        ff::util::log::set_level(ff::util::log::Level::Fatal);
    });
}

impl FfmpegEncoder {
    /// `width`/`height` are already even.
    pub fn new(kind: Kind, width: u32, height: u32, s: EncoderSettings) -> Result<Self> {
        if kind == Kind::Vaapi {
            bail!("h264_vaapi needs a device: use new_vaapi");
        }
        Self::open(kind, None, width, height, s)
    }

    /// `h264_vaapi` on the DRM render node `node`.
    pub fn new_vaapi(node: &Path, width: u32, height: u32, s: EncoderSettings) -> Result<Self> {
        init();
        // Before touching the device: the static release FFmpeg is built
        // without VA-API (packaging/ffmpeg/build-static.sh).
        if ff::encoder::find_by_name("h264_vaapi").is_none() {
            bail!("this FFmpeg build has no h264_vaapi");
        }
        let hw = HwFrames::new(node, width, height, Pixel::NV12)?;
        Self::open(Kind::Vaapi, Some(hw), width, height, s)
    }

    fn open(
        kind: Kind,
        hw: Option<HwFrames>,
        width: u32,
        height: u32,
        s: EncoderSettings,
    ) -> Result<Self> {
        init();
        let name = match kind {
            Kind::X264 => "libx264",
            Kind::Vaapi => "h264_vaapi",
            Kind::V4l2m2m => "h264_v4l2m2m",
        };
        let codec = ff::encoder::find_by_name(name)
            .ok_or_else(|| anyhow!("this FFmpeg build has no {name}"))?;
        let format = pick_format(&codec, kind);

        let mut v = ff::codec::context::Context::new_with_codec(codec)
            .encoder()
            .video()?;
        v.set_width(width);
        v.set_height(height);
        match &hw {
            // The encoder takes surfaces; `format` is what is uploaded into them.
            Some(hw) => {
                v.set_format(Pixel::from(ff::ffi::AVPixelFormat::AV_PIX_FMT_VAAPI));
                // SAFETY: field write on a context we own and have not opened;
                // the context takes the new reference and unrefs it on drop.
                unsafe { (*v.as_mut_ptr()).hw_frames_ctx = hw.new_ref()? };
            }
            None => v.set_format(format),
        }
        v.set_time_base((1, 1_000_000));
        let fps = s.max_fps.round().max(1.0) as i32;
        v.set_frame_rate(Some((fps, 1)));
        v.set_max_b_frames(0);
        v.set_colorspace(color::Space::BT709);
        v.set_color_primaries(color::Primaries::BT709);
        v.set_color_transfer_characteristic(color::TransferCharacteristic::BT709);
        v.set_color_range(color::Range::MPEG);

        let mut opts = ff::Dictionary::new();
        match kind {
            Kind::X264 => {
                // Quality-targeted with a VBV cap: a static desktop costs
                // almost nothing, motion is held to the bitrate, and a
                // quarter-second buffer keeps one frame from stalling the link.
                let kbps = (s.bitrate_bps / 1000).max(500);
                v.set_max_bit_rate(s.bitrate_bps as usize);
                // SAFETY: plain field write on a context we own and have not opened.
                unsafe { (*v.as_mut_ptr()).rc_buffer_size = (s.bitrate_bps / 4) as i32 };
                opts.set("preset", "superfast");
                opts.set("tune", "zerolatency");
                opts.set("crf", "21");
                // A pict_type of I becomes an IDR, not a recovery-point I frame.
                opts.set("forced-idr", "1");
                // §5.3: keyframes only on demand.
                opts.set(
                    "x264-params",
                    &format!(
                        "keyint=infinite:scenecut=0:vbv-maxrate={kbps}:vbv-bufsize={}",
                        kbps / 4
                    ),
                );
                if s.threads > 0 {
                    opts.set("threads", &s.threads.to_string());
                }
            }
            Kind::Vaapi => {
                // Capped at the target bitrate, with the same quarter-second
                // buffer as x264.
                v.set_bit_rate(s.bitrate_bps as usize);
                v.set_max_bit_rate(s.bitrate_bps as usize);
                // SAFETY: plain field write on a context we own and have not opened.
                unsafe { (*v.as_mut_ptr()).rc_buffer_size = (s.bitrate_bps / 4) as i32 };
                // §5.3: keyframes only on demand; a pict_type of I forces an IDR.
                v.set_gop(i32::MAX as u32);
                opts.set("profile", "high");
                opts.set("rc_mode", "VBR");
                // One frame in flight: the default depth lets the driver
                // hold several pictures before returning the first.
                opts.set("async_depth", "1");
                // No SEI (identifier, timing, recovery point): the receiver
                // has no use for them.
                opts.set("sei", "0");
            }
            Kind::V4l2m2m => {
                v.set_bit_rate(s.bitrate_bps as usize);
                // The longest GOP drivers accept without complaint; IDRs are
                // forced on demand anyway.
                v.set_gop(32_767);
            }
        }
        let enc = v
            .open_with(opts)
            .with_context(|| format!("opening {name} at {width}x{height}"))?;

        let convert = Converter::new(width, height, format, band_count(height, s.threads))?;

        let yuv = new_video(format, width, height);

        Ok(Self {
            enc,
            convert,
            yuv,
            pts: 0,
            in_flight: VecDeque::new(),
            param_sets: Vec::new(),
            hw,
        })
    }

    /// The 4:2:0 format the encoder was opened with.
    pub fn format(&self) -> Pixel {
        self.yuv.format()
    }

    pub fn encode(
        &mut self,
        pixels: &[u8],
        stride: u32,
        format: PixelFormat,
        force_idr: bool,
        captured_at: Instant,
    ) -> Result<Vec<Encoded>> {
        let t0 = Instant::now();
        self.convert
            .convert(pixels, stride, format, &mut self.yuv)?;
        if let Some(hw) = &self.hw {
            let mut surface = hw.upload(&self.yuv)?;
            return self.submit(&mut surface, force_idr, captured_at, t0);
        }
        let mut yuv = std::mem::replace(&mut self.yuv, ff::frame::Video::empty());
        let out = self.submit(&mut yuv, force_idr, captured_at, t0);
        self.yuv = yuv;
        out
    }

    /// Encode a frame the convert stage already converted. The encoder takes
    /// a reference to its buffers, no copy; `encode_ms` then excludes the
    /// conversion.
    pub fn encode_yuv(
        &mut self,
        frame: &YuvFrame,
        force_idr: bool,
        captured_at: Instant,
    ) -> Result<Vec<Encoded>> {
        let t0 = Instant::now();
        let v = frame.video();
        if (v.format(), v.width(), v.height())
            != (self.yuv.format(), self.yuv.width(), self.yuv.height())
        {
            bail!(
                "converted frame is {:?} {}x{}, the encoder takes {:?} {}x{}",
                v.format(),
                v.width(),
                v.height(),
                self.yuv.format(),
                self.yuv.width(),
                self.yuv.height()
            );
        }
        if let Some(hw) = &self.hw {
            let mut surface = hw.upload(v)?;
            return self.submit(&mut surface, force_idr, captured_at, t0);
        }
        let mut f = ff::frame::Video::empty();
        // SAFETY: both frames are valid; av_frame_ref shares the buffers by
        // reference count (pts and picture type are then set on our copy).
        if unsafe { ff::ffi::av_frame_ref(f.as_mut_ptr(), v.as_ptr()) } < 0 {
            bail!("av_frame_ref failed");
        }
        self.submit(&mut f, force_idr, captured_at, t0)
    }

    fn submit(
        &mut self,
        frame: &mut ff::frame::Video,
        force_idr: bool,
        captured_at: Instant,
        t0: Instant,
    ) -> Result<Vec<Encoded>> {
        frame.set_pts(Some(self.pts));
        frame.set_kind(if force_idr {
            ff::picture::Type::I
        } else {
            ff::picture::Type::None
        });
        self.enc.send_frame(frame).context("send_frame")?;
        self.in_flight.push_back((self.pts, captured_at, t0));
        // 1/60 s apart in the time base; the encoder only needs monotonic pts.
        self.pts += 16_667;

        // Usually one packet per call; a hardware encoder can lag by one and
        // then return two. Every picture goes out: dropping a P frame would
        // corrupt the ones that reference it.
        let mut out = Vec::new();
        let mut pkt = ff::Packet::empty();
        loop {
            match self.enc.receive_packet(&mut pkt) {
                Ok(()) => {}
                Err(ff::Error::Other { errno }) if errno == ff::util::error::EAGAIN => break,
                Err(e) => return Err(e).context("receive_packet"),
            }
            let Some(data) = pkt.data() else { continue };
            let (captured_at, started) = self.take_in_flight(pkt.pts());
            if let Some(unit) = self.access_unit(data) {
                out.push(Encoded {
                    unit,
                    captured_at,
                    encode_ms: started.elapsed().as_secs_f64() * 1000.0,
                });
            }
        }
        Ok(out)
    }

    fn take_in_flight(&mut self, pts: Option<i64>) -> (Instant, Instant) {
        while let Some(&(p, cap, started)) = self.in_flight.front() {
            self.in_flight.pop_front();
            if pts.is_none_or(|t| t <= p) {
                return (cap, started);
            }
        }
        let now = Instant::now();
        (now, now)
    }

    /// One packet is one picture; normalize it to an access unit and make
    /// sure an IDR carries SPS and PPS.
    fn access_unit(&mut self, data: &[u8]) -> Option<AccessUnit> {
        let mut unit = access_units(data).pop()?;
        if unit.is_idr {
            let mut sets = Vec::new();
            for nal in nal_units(&unit.annexb) {
                if matches!(NalType::of(nal), Some(NalType::Sps | NalType::Pps)) {
                    sets.extend_from_slice(&[0, 0, 0, 1]);
                    sets.extend_from_slice(nal);
                }
            }
            if sets.is_empty() {
                if self.param_sets.is_empty() {
                    return None;
                }
                let mut with = self.param_sets.clone();
                with.extend_from_slice(&unit.annexb);
                unit.annexb = with;
            } else {
                self.param_sets = sets;
            }
        }
        Some(unit)
    }
}

/// x264 wants planar I420; V4L2 encoders usually take NV12 and sometimes
/// only that. VA-API lists only its surface format; NV12 is what is
/// uploaded into the surfaces.
fn pick_format(codec: &ff::Codec, kind: Kind) -> Pixel {
    let listed: Vec<Pixel> = codec
        .video()
        .ok()
        .and_then(|v| v.formats())
        .map(|f| f.collect())
        .unwrap_or_default();
    let prefs: &[Pixel] = match kind {
        Kind::X264 => &[Pixel::YUV420P, Pixel::NV12],
        Kind::V4l2m2m => &[Pixel::NV12, Pixel::YUV420P],
        Kind::Vaapi => return Pixel::NV12,
    };
    prefs
        .iter()
        .copied()
        .find(|p| listed.is_empty() || listed.contains(p))
        .unwrap_or(prefs[0])
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use opendisplay_proto::video::{NalType, SpsInfo, nal_units};

    use super::*;
    use crate::encoder::{Backend, vaapi};

    /// Not a multiple of 16 in either direction, like most phone panels:
    /// the surfaces are padded and the SPS must crop back.
    const W: u32 = 1180;
    const H: u32 = 820;

    fn vaapi_encoder() -> Option<FfmpegEncoder> {
        let s = EncoderSettings {
            backend: Backend::Vaapi,
            bitrate_bps: 20_000_000,
            max_fps: 60.0,
            threads: 1,
        };
        let node = vaapi::render_nodes().into_iter().next()?;
        match FfmpegEncoder::new_vaapi(&node, W, H, s) {
            Ok(e) => Some(e),
            Err(e) => {
                eprintln!("no VA-API H.264 encoder here ({e:#}); skipped");
                None
            }
        }
    }

    fn picture(i: usize) -> (Vec<u8>, u32) {
        let stride = W * 4 + 64;
        let mut px = vec![0u8; (stride * H) as usize];
        for y in 0..H as usize {
            for x in 0..W as usize {
                let o = y * stride as usize + x * 4;
                px[o] = ((x + i * 7) % 256) as u8;
                px[o + 1] = ((y + i * 3) % 256) as u8;
                px[o + 2] = ((x ^ y) % 256) as u8;
                px[o + 3] = 255;
            }
        }
        (px, stride)
    }

    #[test]
    fn vaapi_produces_receiver_ready_access_units() {
        let Some(mut enc) = vaapi_encoder() else {
            return;
        };
        assert_eq!(enc.format(), Pixel::NV12);
        let base = Instant::now();
        let mut units = Vec::new();
        for i in 0..12 {
            let (px, stride) = picture(i);
            // An IDR on the first frame and again on request mid-stream.
            let force = i == 0 || i == 8;
            let at = base + Duration::from_millis(i as u64);
            for e in enc
                .encode(&px, stride, PixelFormat::Xrgb8888, force, at)
                .unwrap()
            {
                units.push((i, e));
            }
        }
        // No B-frames and no queueing (async_depth=1): one picture per frame,
        // returned by the call that submitted it, in capture order.
        assert_eq!(units.len(), 12, "one access unit per frame");
        for (i, e) in &units {
            assert_eq!(e.captured_at, base + Duration::from_millis(*i as u64));
        }
        let idrs: Vec<usize> = units
            .iter()
            .filter(|(_, e)| e.unit.is_idr)
            .map(|(i, _)| *i)
            .collect();
        assert_eq!(idrs, [0, 8], "IDR only when asked for");

        for (i, e) in &units {
            let annexb = &e.unit.annexb;
            assert_eq!(&annexb[..4], &[0, 0, 0, 1], "frame {i}: 4-byte start code");
            let types: Vec<NalType> = nal_units(annexb).filter_map(NalType::of).collect();
            assert!(!types.contains(&NalType::Sei), "frame {i}: SEI present");
            if e.unit.is_idr {
                let sps = nal_units(annexb)
                    .find(|n| NalType::of(n) == Some(NalType::Sps))
                    .unwrap_or_else(|| panic!("frame {i}: IDR without SPS"));
                assert!(types.contains(&NalType::Pps), "frame {i}: IDR without PPS");
                let info = SpsInfo::parse(sps).unwrap();
                assert_eq!(info.profile_idc, 100, "High profile");
                assert_eq!((info.width, info.height), (W, H));
            }
        }
    }
}
