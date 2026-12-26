//! Video path (PROTOCOL.md §5): session owner -> bounded hand-off -> decode+present thread.

use crate::mf::{self, Adapter, Decoder, Frame, Gpu, Runtime};
use crate::monitor;
use crate::net::now_ms;
use crate::owner::{Cmd, Link, Shared, Work};
use crate::path::{self, Path, Paths};
use crate::present::{Presenter, Status};
use crate::stats;
use crate::window::{self, Event, Ui};
use opendisplay_proto::control::CursorImg;
use std::fmt::Write;
use std::io;
use std::net::IpAddr;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

const STATS_EVERY: Duration = Duration::from_secs(5);
/// Failures in a row of one step (decoding, presenting, resizing) after which it is
/// given up rather than retried forever.
const GIVE_UP_AFTER: u32 = 3;
/// Longest wait for the swap chain to take a frame before checking for new work again. Waiting on
/// the frame-latency handle wakes as soon as it is free; a sleep would round up to the 15.6 ms tick.
const PRESENT_WAIT: u32 = 4;
/// How long the render loop waits for work while it has nothing to draw.
const IDLE_WAIT: Duration = Duration::from_millis(100);
/// A new swap chain must take the idle screen this soon, or its path counts as not working.
const SPLASH_WITHIN: Duration = Duration::from_secs(1);
/// A swap chain that takes no frame this long while a sender is connected is stuck: video ends,
/// rather than a picture freezing while the receiver keeps taking senders.
const STUCK_AFTER: Duration = Duration::from_secs(3);
/// Access units decoded in a row without a picture after which the decoder counts as broken.
/// Far above what a decoder holds back for reordering (at most 16 reference frames in H.264).
const NO_PICTURE_AFTER: u32 = 64;

#[derive(Default)]
pub struct Stats {
    pub frames_in: u64,
    pub frames_out: u64,
    /// Frames skipped after a decode error, waiting for an IDR.
    pub skipped: u64,
    pub rebuilds: u64,
    pub errors: u64,
    /// Decoded frames replaced by a newer one before the swap chain could take them.
    pub stale: u64,
    /// Video payload bytes this interval.
    pub bytes: u64,
    /// Sender send -> our socket read, ms, when the clock offset is known.
    pub net_ms: Vec<f32>,
    /// CPU time inside the decoder per frame, µs (GPU work may still be in flight).
    pub dec_us: Vec<u32>,
    /// Draw + Present call per frame, µs.
    pub present_us: Vec<u32>,
    /// Sender capture -> Present returned, ms, when the clock offset is known.
    pub e2e_ms: Vec<f32>,
    pub size: (u32, u32),
}

/// Sorts `v` and returns the p-th percentile (0..=1).
pub fn percentile<T: Copy + PartialOrd>(v: &mut [T], p: f64) -> Option<T> {
    v.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v.get(((v.len() as f64 - 1.0) * p).round() as usize)
        .copied()
}

/// What became of one access unit.
pub enum Outcome {
    /// Decoded (the newest picture, if the decoder produced one yet), or skipped while waiting
    /// for an IDR.
    Decoded(Option<Frame>),
    /// The picture is lost until the next IDR.
    Lost,
    /// The decoder path does not work for this stream ([`Pipeline::give_up`]): no keyframe will
    /// help on it. The render loop moves to the next path, or stops asking once none is left.
    Failed(String),
}

/// The decoder and its measurements. Single-threaded.
pub struct Pipeline {
    pub gpu: Gpu,
    /// Decode on the CPU and upload to `gpu`, rather than on `gpu`.
    software: bool,
    /// The decoder path, for the log.
    label: String,
    decoder: Option<Decoder>,
    /// Decoders created so far; a new one means a new surface pool.
    pub builds: u64,
    /// Only an IDR decodes: after a reset or a decode error (§5.3).
    await_idr: bool,
    /// Decode errors since the last picture of a frame that was not a keyframe: a decoder whose
    /// keyframes decode but whose next frame always fails counts as broken too, instead of
    /// asking for a keyframe on every loss forever.
    decode_failures: u32,
    /// Access units decoded since the last picture came out.
    no_picture: u32,
    /// Given up on this stream; nothing decodes until [`Pipeline::reset`].
    failed: bool,
    pub stats: Stats,
}

impl Pipeline {
    pub fn new(gpu: Gpu, software: bool, label: String) -> Self {
        let n = 4096;
        let stats = Stats {
            net_ms: Vec::with_capacity(n),
            dec_us: Vec::with_capacity(n),
            present_us: Vec::with_capacity(n),
            e2e_ms: Vec::with_capacity(n),
            ..Default::default()
        };
        Self {
            gpu,
            software,
            label,
            decoder: None,
            builds: 0,
            await_idr: true,
            decode_failures: 0,
            no_picture: 0,
            failed: false,
            stats,
        }
    }

    /// New sender: forget the stream entirely; counters and samples restart for the new session.
    pub fn reset(&mut self) {
        let s = &mut self.stats;
        (
            s.frames_in,
            s.frames_out,
            s.skipped,
            s.rebuilds,
            s.errors,
            s.stale,
            s.bytes,
        ) = (0, 0, 0, 0, 0, 0, 0);
        s.size = (0, 0);
        s.net_ms.clear();
        s.dec_us.clear();
        s.present_us.clear();
        s.e2e_ms.clear();
        self.decoder = None;
        self.await_idr = true;
        self.decode_failures = 0;
        self.no_picture = 0;
        self.failed = false;
    }

    /// Decode on another path from the next IDR on; the stream's counters carry on.
    pub fn switch(&mut self, gpu: Gpu, software: bool, label: String) {
        self.decoder = None;
        (self.gpu, self.software, self.label) = (gpu, software, label);
        self.await_idr = true;
        self.decode_failures = 0;
        self.no_picture = 0;
        self.failed = false;
    }

    /// The stream restarts (new parameter sets, §5.2, or frames dropped before the decoder):
    /// a new decoder for the next IDR, without pictures it still held.
    pub fn reset_decoder(&mut self) {
        if self.decoder.take().is_some() {
            log::info!("stream restarts: rebuilding decoder");
            self.stats.rebuilds += 1;
        }
        self.await_idr = true;
    }

    /// Decodes one access unit. A decoder that cannot be created, frames that keep failing to
    /// decode (`decode_failures`) or a decoder that takes frames but gives no pictures
    /// (`no_picture`) mean the decoder path does not work for this stream; anything else is a
    /// lost picture that the next IDR repairs.
    pub fn frame(&mut self, annexb: &[u8], is_idr: bool) -> Outcome {
        self.stats.frames_in += 1;
        self.stats.bytes += annexb.len() as u64;
        if self.failed || (self.await_idr && !is_idr) {
            self.stats.skipped += 1;
            return Outcome::Decoded(None);
        }
        if self.decoder.is_none() {
            let t = Instant::now();
            match Decoder::new(&self.gpu, self.software) {
                Ok(d) => {
                    log::info!(
                        "decoder created in {:.1} ms: {}",
                        t.elapsed().as_secs_f64() * 1000.0,
                        self.label
                    );
                    self.decoder = Some(d);
                    self.builds += 1;
                }
                Err(e) => {
                    self.stats.errors += 1;
                    return self.give_up(format!("the H.264 decoder could not be set up ({e})"));
                }
            }
        }
        let t0 = Instant::now();
        let out = match self.decoder.as_mut().unwrap().decode(annexb) {
            Ok(f) => f,
            Err(e) => {
                log::warn!("decode error ({e}); waiting for an IDR");
                self.stats.errors += 1;
                self.decoder = None;
                self.await_idr = true;
                self.decode_failures += 1;
                if self.decode_failures >= GIVE_UP_AFTER {
                    return self.give_up(format!("frames keep failing to decode ({e})"));
                }
                return Outcome::Lost;
            }
        };
        self.await_idr = false;
        if out.is_none() {
            self.no_picture += 1;
            if self.no_picture >= NO_PICTURE_AFTER {
                return self.give_up(format!(
                    "the decoder gave no picture for {} frames",
                    self.no_picture
                ));
            }
        }
        if let Some(f) = &out {
            self.no_picture = 0;
            // Only a picture proves the frames after a keyframe decode.
            if !is_idr {
                self.decode_failures = 0;
            }
            self.stats.frames_out += 1;
            self.stats.dec_us.push(t0.elapsed().as_micros() as u32);
            if f.size() != self.stats.size {
                self.stats.size = f.size();
                log::info!("decoding {}x{}", f.size().0, f.size().1);
            }
        }
        Outcome::Decoded(out)
    }

    /// The one place the decoder path is declared failed for this stream; the render loop then
    /// tries the next path ([`open`]).
    fn give_up(&mut self, why: String) -> Outcome {
        log::error!("{} failed: {why}", self.label);
        self.decoder = None;
        self.failed = true;
        Outcome::Failed(why)
    }

    /// Records a frame whose draw + Present took `took`; `cap` is its capture time on our clock.
    pub fn presented(&mut self, cap: Option<f64>, took: Duration) {
        self.stats.present_us.push(took.as_micros() as u32);
        if let Some(cap) = cap {
            self.stats.e2e_ms.push((now_ms() - cap) as f32);
        }
    }

    /// Live overlay text for the current interval, written into `out` (reused, so no allocation
    /// once it has grown). Sorts the sample vectors in place.
    pub fn overlay(&mut self, out: &mut String, since: Duration, queued: usize, link: &Link) {
        let s = &mut self.stats;
        let us =
            |out: &mut String, v: &mut Vec<u32>| match (percentile(v, 0.5), percentile(v, 0.95)) {
                (Some(a), Some(b)) => write!(
                    out,
                    "{:6.2} {:6.2} ms",
                    a as f64 / 1000.0,
                    b as f64 / 1000.0
                ),
                _ => write!(out, "     -      -"),
            };
        let ms =
            |out: &mut String, v: &mut Vec<f32>| match (percentile(v, 0.5), percentile(v, 0.95)) {
                (Some(a), Some(b)) => write!(out, "{a:6.2} {b:6.2} ms"),
                _ => write!(out, "     -      -    (no clock offset yet)"),
            };
        out.clear();
        let fps = s.present_us.len() as f64 / since.as_secs_f64().max(0.001);
        let _ = writeln!(
            out,
            "{}x{}  in {}  out {}  fps {fps:.1}",
            s.size.0, s.size.1, s.frames_in, s.frames_out
        );
        let _ = writeln!(out, "            p50    p95");
        let _ = out.write_str("net     ");
        let _ = ms(out, &mut s.net_ms);
        let _ = out.write_str("\ndecode  ");
        let _ = us(out, &mut s.dec_us);
        let _ = out.write_str("\npresent ");
        let _ = us(out, &mut s.present_us);
        let _ = out.write_str("\ne2e     ");
        let _ = ms(out, &mut s.e2e_ms);
        let _ = write!(
            out,
            "\nqueue {queued}  drops {}  stale {}  kf {}  skipped {}",
            link.drops,
            s.stale,
            link.kf,
            link.skipped + s.skipped
        );
        let _ = write!(out, "\n{}", self.label);
    }

    /// One summary line and the `stats` message (the link's fields are the owner's to fill in);
    /// clears the per-interval samples.
    pub fn report(&mut self, period: Duration) -> (String, stats::Stats) {
        let s = &mut self.stats;
        let secs = period.as_secs_f64();
        let ms_of = |v: Option<u32>| v.map(|x| x as f64 / 1000.0);
        let msg = stats::Stats {
            fps: s.present_us.len() as f64 / secs,
            mbps: s.bytes as f64 * 8.0 / secs / 1e6,
            dec50: ms_of(percentile(&mut s.dec_us, 0.5)),
            ph50: ms_of(percentile(&mut s.present_us, 0.5)),
            ph95: ms_of(percentile(&mut s.present_us, 0.95)),
            e2e50: percentile(&mut s.e2e_ms, 0.5).map(f64::from),
            e2e95: percentile(&mut s.e2e_ms, 0.95).map(f64::from),
            stalls: s.stale,
            ..Default::default()
        };
        let us = |v: &mut Vec<u32>, p| {
            percentile(v, p).map_or("-".into(), |x| format!("{:.2}ms", x as f64 / 1000.0))
        };
        let ms = |v: &mut Vec<f32>, p| percentile(v, p).map_or("-".into(), |x| format!("{x:.1}ms"));
        let line = format!(
            "{}x{} in {} out {} skipped {} rebuilds {} errors {} stale {} | fps {:.1} {:.1} Mbit/s | net50 {} | dec50 {} dec95 {} | ph50 {} ph95 {} | e2e50 {} e2e95 {}",
            s.size.0,
            s.size.1,
            s.frames_in,
            s.frames_out,
            s.skipped,
            s.rebuilds,
            s.errors,
            s.stale,
            msg.fps,
            msg.mbps,
            ms(&mut s.net_ms, 0.5),
            us(&mut s.dec_us, 0.5),
            us(&mut s.dec_us, 0.95),
            us(&mut s.present_us, 0.5),
            us(&mut s.present_us, 0.95),
            ms(&mut s.e2e_ms, 0.5),
            ms(&mut s.e2e_ms, 0.95),
        );
        s.net_ms.clear();
        s.dec_us.clear();
        s.present_us.clear();
        s.e2e_ms.clear();
        s.bytes = 0;
        (line, msg)
    }
}

/// Opens the window and starts the decode+present thread, and returns once that thread can show
/// pictures, so nothing is advertised before video works. Window events only post [`Cmd`]s to
/// the session owner; nothing here writes to a socket. `decoder` is the diagnostic setting
/// ([`path::forced`]).
pub fn spawn(
    name: String,
    decoder: Option<String>,
    cmd: UnboundedSender<Cmd>,
    shared: Arc<Shared>,
    work: Receiver<Work>,
) -> io::Result<Arc<Ui>> {
    let c = cmd.clone();
    let ui = window::spawn(move |e| {
        let _ = c.send(match e {
            Event::DisplayChanged => Cmd::Rehello,
            Event::Input(generation, m) => Cmd::Input(generation, m, now_ms()),
            Event::PenCancel(generation) => Cmd::PenCancel(generation, now_ms()),
            Event::Locked(on) => Cmd::Lock(on),
            Event::Quit => Cmd::Quit(None),
        });
    })?;
    let (ready_tx, ready) = mpsc::channel();
    let u = ui.clone();
    thread::Builder::new()
        .name("decode".into())
        .spawn(move || {
            let mut ready = Some(ready_tx);
            let why = match panic::catch_unwind(AssertUnwindSafe(|| {
                run(
                    work,
                    &shared,
                    &cmd,
                    &u,
                    &name,
                    decoder.as_deref(),
                    &mut ready,
                )
            })) {
                Ok(Ok(())) => return,
                Ok(Err(why)) => why,
                Err(p) => format!(
                    "the video thread crashed: {}",
                    p.downcast_ref::<&str>()
                        .copied()
                        .or(p.downcast_ref::<String>().map(String::as_str))
                        .unwrap_or("panic")
                ),
            };
            match ready.take() {
                // Still starting: the app reports it.
                Some(r) => drop(r.send(Err(why))),
                // Every video failure after startup ends here: no stale picture stays up, and the
                // owner takes the receiver off the network.
                None => {
                    log::error!("video stopped: {why}");
                    u.hide();
                    let _ = cmd.send(Cmd::Down(why));
                }
            }
        })?;
    match ready.recv() {
        Ok(Ok(())) => Ok(ui),
        Ok(Err(why)) => {
            ui.hide();
            Err(io::Error::other(why))
        }
        Err(_) => Err(io::Error::other("the video thread did not start")),
    }
}

/// A decoded picture, its sender capture time on our clock (ms) and its loss epoch.
pub struct Decoded {
    pub frame: Frame,
    pub cap: Option<f64>,
    pub epoch: u64,
}

/// How long the swap chain has refused the frames it was offered, from the first busy present
/// after it last took one. Wall time, so decode time between attempts does not stretch it.
#[derive(Default)]
struct Stall {
    since: Option<Instant>,
}

impl Stall {
    /// The swap chain took a frame.
    fn took(&mut self) {
        self.since = None;
    }

    /// A present found the swap chain busy at `now`. `resize` is a resize still waiting for a
    /// window size (minimized), which pauses the clock. Returns how long it has been busy.
    fn busy(&mut self, now: Instant, resize: bool) -> Duration {
        if resize {
            self.since = None;
            return Duration::ZERO;
        }
        let since = *self.since.get_or_insert(now);
        now.saturating_duration_since(since)
    }
}

/// What a decoder path is, for the log and the F2 overlay.
fn describe(path: Path, adapters: &[Adapter]) -> String {
    match path {
        Path::Hardware(i) => format!("hardware decode on {}", adapters[i].name),
        Path::Software => format!(
            "software decode, presented on {}",
            adapters.first().map_or("the default adapter", |a| &a.name)
        ),
    }
}

/// Sets up the first path, from `paths.current()` on, that works: a device on its adapter, a
/// decoder on that device, then the presenter showing the idle screen. `old` is dropped just
/// before (a window takes one flip-model swap chain; see `Presenter`'s Drop). Each failure is recorded and the next path
/// tried. When none is left, `old` is still there if no path got as far as dropping it, so the
/// caller can show why.
fn open(
    runtime: &Runtime,
    paths: &mut Paths,
    adapters: &[Adapter],
    old: &mut Option<Presenter>,
    ui: &Ui,
    name: &str,
) -> Result<(Path, Gpu, Presenter), String> {
    while let Some(path) = paths.current() {
        let label = describe(path, adapters);
        let adapter = match path {
            Path::Hardware(i) => adapters.get(i),
            Path::Software => adapters.first(),
        };
        let gpu = Gpu::new(runtime, adapter)
            .map_err(|e| format!("no Direct3D 11 device ({e})"))
            .and_then(|g| {
                Decoder::new(&g, path == Path::Software)
                    .map(|_| g)
                    .map_err(|e| format!("the H.264 decoder could not be set up ({e})"))
            });
        let gpu = match gpu {
            Ok(g) => g,
            Err(why) => {
                log::warn!("{label}: {why}");
                paths.fail(why);
                continue;
            }
        };
        drop(old.take());
        let decoding = match path {
            Path::Hardware(_) => "hardware decode",
            Path::Software => "software decode",
        };
        let presenter = Presenter::new(&gpu, ui.hwnd(), name, decoding)
            .map_err(|e| format!("the swap chain could not be set up ({e})"))
            .and_then(|mut p| splash(&mut p).map(|()| p));
        match presenter {
            Ok(p) => {
                log::info!("video: {label}");
                return Ok((path, gpu, p));
            }
            Err(why) => {
                log::warn!("{label}: {why}");
                paths.fail(why);
            }
        }
    }
    let why = paths.last_failure().unwrap_or("no graphics device");
    Err(format!("no way to decode works here: {why}"))
}

/// Shows the idle screen on a new presenter, waiting a bounded time for the swap chain to take
/// it: a swap chain that never takes a frame would otherwise pass for one that works.
fn splash(p: &mut Presenter) -> Result<(), String> {
    let until = Instant::now() + SPLASH_WITHIN;
    let failed = |e: &dyn std::fmt::Display| format!("the swap chain could not be set up ({e})");
    while !p.present(None, None, None).map_err(|e| failed(&e))? {
        if Instant::now() >= until {
            return Err(format!(
                "the swap chain took no frame within {} s",
                SPLASH_WITHIN.as_secs()
            ));
        }
        p.wait(PRESENT_WAIT).map_err(|e| failed(&e))?;
    }
    Ok(())
}

/// The decode+present thread: decodes every frame of the live session generation, presents only
/// the newest. Work of an older generation is dropped unseen; a new one shows idle at once.
/// Says on `ready` once it can present. A decoder path that fails gives way to the next one
/// ([`path::Paths`]). Returns an error only for what ends video for good: a lost device, a
/// failed wait, a presenter that keeps failing.
fn run(
    rx: Receiver<Work>,
    shared: &Shared,
    cmd: &UnboundedSender<Cmd>,
    ui: &Ui,
    name: &str,
    decoder: Option<&str>,
    ready: &mut Option<mpsc::Sender<Result<(), String>>>,
) -> Result<(), String> {
    // First in, last out: COM and Media Foundation outlive everything below.
    let runtime =
        Runtime::start().map_err(|e| format!("COM / Media Foundation did not start ({e})"))?;
    let adapters = mf::adapters(monitor::current().ok().map(|m| m.device).as_ref());
    for (i, a) in adapters.iter().enumerate() {
        log::info!("graphics adapter {i}: {} (LUID {})", a.name, a.luid);
    }
    let names: Vec<String> = adapters.iter().map(|a| a.name.clone()).collect();
    let mut paths = Paths::new(adapters.len(), path::forced(decoder, &names)?);
    let (path, gpu, mut presenter) = open(&runtime, &mut paths, &adapters, &mut None, ui, name)?;
    let software = path == Path::Software;
    shared.software_decode.store(software, Ordering::Release);
    let mut pl = Pipeline::new(gpu, software, describe(path, &adapters));
    if let Some(r) = ready.take() {
        let _ = r.send(Ok(()));
    }
    // What a failed call means: a lost device ends video, anything else is `what` failing.
    let fatal = |pl: &Pipeline, what: &str, e: &dyn std::fmt::Display| match pl.gpu.removed() {
        Some(r) => format!("the graphics device was lost ({r}) while {what}"),
        None => format!("{what} keeps failing ({e})"),
    };
    // The session generation on screen (`Shared::generation` is the live one).
    let mut generation = 0;
    let mut peer: Option<IpAddr> = None;
    // The sender's cursor sprite, kept for a presenter on another path.
    let mut sprite: Option<CursorImg> = None;
    // The loss epoch of the last picture reported to the owner: the first picture of each
    // epoch is ([`Cmd::Presented`]).
    let mut reported = None;
    let mut last_report = Instant::now();
    let mut builds = 0;
    // Decoded but not yet taken by the swap chain; a newer frame replaces it.
    let mut pending: Option<Decoded> = None;
    // On screen; holding it keeps its decoder surface from being reused.
    let mut shown: Option<Decoded> = None;
    // Redraw `shown` (resize, overlay toggle) even without a new frame.
    let mut dirty = true;
    // A present failed: try again then, with whatever is newest by then.
    let mut retry: Option<Instant> = None;
    // Since when the swap chain has taken nothing we had to draw, paused while a resize waits
    // for a window size.
    let mut stall = Stall::default();
    // The window changed size and the swap chain has not followed yet.
    let mut resize = false;
    let (mut present_failures, mut resize_failures) = (0, 0);
    let mut overlay_on = false;
    // Cursor state last drawn; a different one means redraw.
    let mut drawn_cursor = 0;
    let (mut text, mut wide) = (String::with_capacity(1024), Vec::<u16>::with_capacity(1024));
    loop {
        let wait = if (pending.is_some() || dirty) && presenter.bound() {
            retry.map_or(Duration::ZERO, |t| {
                t.saturating_duration_since(Instant::now())
            })
        } else {
            IDLE_WAIT
        };
        let work = rx.recv_timeout(wait);
        let now = Instant::now();
        // Before the generation is read: a sprite of a newer one that replaced the one this
        // wake-up was for came without a wake-up of its own.
        let sprite_in = matches!(work, Ok(Work::Sprite))
            .then(|| shared.sprite.lock().unwrap().take())
            .flatten();
        let live = shared.generation();
        if live != generation {
            // The sender left or another took over: nothing of the old one is drawn again.
            generation = live;
            presenter.set_status(Status::Waiting);
            presenter.clear_cursor();
            sprite = None;
            pl.reset();
            ui.set_video(presenter.video_rect, None, generation);
            peer = None;
            reported = None;
            (pending, shown, dirty) = (None, None, true);
            last_report = now;
            stall = Stall::default();
        }
        match work {
            Ok(Work::Session {
                generation: g,
                peer: p,
            }) if g == generation => {
                presenter.set_status(p.map_or(Status::Waiting, Status::Connected));
                peer = p;
            }
            Ok(Work::Frame(f)) => {
                shared.queued.fetch_sub(1, Ordering::AcqRel);
                if f.generation != generation {
                    continue;
                }
                if f.reset {
                    pl.reset_decoder();
                    pending = None;
                }
                if let Some(n) = f.net_ms {
                    pl.stats.net_ms.push(n as f32);
                }
                match pl.frame(&f.annexb, f.is_idr) {
                    Outcome::Decoded(Some(frame)) => {
                        let d = Decoded {
                            frame,
                            cap: f.cap,
                            epoch: f.epoch,
                        };
                        pl.stats.stale += pending.replace(d).is_some() as u64;
                    }
                    Outcome::Decoded(None) => {}
                    _ if pl.gpu.removed().is_some() => return Err(fatal(&pl, "decoding", &"")),
                    Outcome::Lost => drop(cmd.send(Cmd::DecodeLost(generation))),
                    // The next path takes over from the next IDR, or none is left.
                    Outcome::Failed(why) => {
                        (pending, shown, dirty) = (None, None, true);
                        paths.fail(why);
                        let mut old = Some(presenter);
                        match open(&runtime, &mut paths, &adapters, &mut old, ui, name) {
                            Ok((path, gpu, p)) => {
                                presenter = p;
                                presenter
                                    .set_status(peer.map_or(Status::Waiting, Status::Connected));
                                if let Some(img) = &sprite
                                    && let Err(e) = presenter.set_cursor(img)
                                {
                                    log::warn!("cursor sprite rejected: {e}");
                                }
                                ui.set_video(presenter.video_rect, None, generation);
                                let software = path == Path::Software;
                                pl.switch(gpu, software, describe(path, &adapters));
                                if shared.software_decode.swap(software, Ordering::AcqRel)
                                    != software
                                {
                                    let max = path::SOFTWARE_MAX;
                                    log::info!(
                                        "software decode: asking for at most {}x{}",
                                        max.0,
                                        max.1
                                    );
                                    let _ = cmd.send(Cmd::Rehello);
                                }
                                let _ = cmd.send(Cmd::DecodeLost(generation));
                            }
                            Err(why) => {
                                presenter = old.ok_or_else(|| why.clone())?;
                                let _ = cmd.send(Cmd::Halt(generation, why));
                            }
                        }
                    }
                }
            }
            // This sender gets no video: say why instead, and take no input against it.
            Ok(Work::Halt(g, why)) if g == generation => {
                pl.reset();
                (pending, shown, dirty) = (None, None, true);
                presenter.set_status(Status::Failed(&why));
                ui.set_video(presenter.video_rect, None, generation);
            }
            Ok(Work::Sprite) => {
                if let Some((g, img)) = sprite_in
                    && g == generation
                {
                    if let Err(e) = presenter.set_cursor(&img) {
                        log::warn!("cursor sprite rejected: {e}");
                    }
                    sprite = Some(img);
                    dirty = true;
                }
            }
            Ok(Work::Cursor) => shared.cursor.woken.store(false, Ordering::Release),
            // Of an older generation.
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        if pl.builds != builds {
            builds = pl.builds;
            presenter.forget();
        }
        resize |= ui.resized.swap(false, Ordering::AcqRel);
        if resize || !presenter.bound() {
            match presenter.resize() {
                Ok(true) => {
                    (resize, dirty) = (false, true);
                    resize_failures = 0;
                }
                // Minimized: retried at the idle pace until the window has a size again.
                Ok(false) => {}
                Err(e) => {
                    log::error!("swap chain resize failed: {e}");
                    resize_failures += 1;
                    if pl.gpu.removed().is_some() || resize_failures >= GIVE_UP_AFTER {
                        return Err(fatal(&pl, "resizing the swap chain", &e));
                    }
                }
            }
        }
        if ui.overlay.load(Ordering::Acquire) != overlay_on {
            overlay_on = !overlay_on;
            dirty = true;
        }
        let c = shared.cursor.raw();
        dirty |= c != drawn_cursor;
        // Checked again right before drawing: a frame decoded while the session ended stays unseen.
        if shared.generation() != generation {
            continue;
        }
        if (pending.is_some() || dirty)
            && presenter.bound()
            && retry.is_none_or(|t| Instant::now() >= t)
        {
            let t0 = Instant::now();
            let overlay = overlay_on.then(|| {
                let link = shared.link();
                pl.overlay(
                    &mut text,
                    now - last_report,
                    shared.queued.load(Ordering::Relaxed),
                    &link,
                );
                if peer.is_some() {
                    sender_lines(&mut text, &link);
                }
                wide.clear();
                wide.extend(text.encode_utf16());
                wide.as_slice()
            });
            let frame = pending.as_ref().or(shown.as_ref()).map(|d| &d.frame);
            let size = frame.map(Frame::size);
            match presenter.present(frame, crate::cursor::Cursor::unpack(c), overlay) {
                Ok(true) => {
                    (dirty, drawn_cursor, retry) = (false, c, None);
                    stall.took();
                    present_failures = 0;
                    // Input is taken against this picture, for this generation only.
                    ui.set_video(presenter.video_rect, size, generation);
                    if let Some(d) = pending.take() {
                        pl.presented(d.cap, t0.elapsed());
                        if reported.replace(d.epoch) != Some(d.epoch) {
                            let _ = cmd.send(Cmd::Presented(generation, d.epoch));
                        }
                        shown = Some(d);
                    }
                }
                // Swap chain busy (e.g. still showing a cursor-only redraw): retry with the newest
                // frame once free. Not counted without a sender, or while the window has no size
                // to resize to (minimized): the swap chain may rest then.
                Ok(false) => {
                    let stalled = stall.busy(t0, resize);
                    if peer.is_some() && stalled >= STUCK_AFTER {
                        return Err(format!(
                            "the swap chain took no frame for {} s",
                            STUCK_AFTER.as_secs()
                        ));
                    }
                    presenter
                        .wait(PRESENT_WAIT)
                        .map_err(|e| format!("waiting for the swap chain failed ({e})"))?
                }
                // A lost device ends video: rebuilding it is not implemented.
                Err(e) => {
                    log::error!("present failed: {e}");
                    present_failures += 1;
                    if pl.gpu.removed().is_some() || present_failures >= GIVE_UP_AFTER {
                        return Err(fatal(&pl, "presenting", &e));
                    }
                    // Nothing changed on screen, which may still show the last sender: draw again
                    // at the idle pace. Not marked shown, so the owner keeps asking for a picture.
                    retry = Some(Instant::now() + IDLE_WAIT);
                }
            }
        }
        if now - last_report >= STATS_EVERY {
            if peer.is_some() {
                let (line, msg) = pl.report(now - last_report);
                let l = shared.link();
                log::info!(
                    "{line} | kf {} drops {} skipped {}",
                    l.kf,
                    l.drops,
                    l.skipped
                );
                let _ = cmd.send(Cmd::Stats(generation, msg));
            }
            last_report = now;
        }
    }
}

/// Overlay lines about the link and the sender's own health (from its `ping`).
fn sender_lines(out: &mut String, link: &Link) {
    let opt = |out: &mut String, v: Option<f64>| match v {
        Some(v) => write!(out, "{v:.1}"),
        None => out.write_str("-"),
    };
    let h = &link.health;
    let _ = out.write_str("\nrtt ");
    let _ = opt(out, link.rtt);
    let _ = out.write_str(" ms\nsender cap ");
    let _ = opt(out, h.cap_fps);
    let _ = out.write_str(" fps  drops enc ");
    let _ = opt(out, h.enc_drops.or(h.drops));
    let _ = out.write_str(" net ");
    let _ = opt(out, h.net_drops);
    let _ = out.write_str("  pending ");
    let _ = opt(out, h.pending);
    let _ = out.write_str("\nsender input p50 ");
    let _ = opt(out, h.inp50);
    let _ = out.write_str(" p95 ");
    let _ = opt(out, h.inp95);
    let _ = out.write_str(" ms");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles() {
        let mut v = vec![5, 1, 4, 2, 3];
        assert_eq!(percentile(&mut v, 0.5), Some(3));
        assert_eq!(percentile(&mut v, 1.0), Some(5));
        assert_eq!(percentile::<u32>(&mut [], 0.5), None);
    }

    #[test]
    fn stall_counts_wall_time_while_frames_decode_between_presents() {
        let mut stall = Stall::default();
        let t0 = Instant::now();
        assert_eq!(stall.busy(t0, false), Duration::ZERO);
        // Frames keep decoding between busy presents; the stall is still measured in wall time.
        assert_eq!(stall.busy(t0 + STUCK_AFTER / 2, false), STUCK_AFTER / 2);
        assert!(stall.busy(t0 + STUCK_AFTER, false) >= STUCK_AFTER);
        // A present that takes a frame starts over.
        stall.took();
        assert_eq!(stall.busy(t0 + STUCK_AFTER * 2, false), Duration::ZERO);
    }

    #[test]
    fn stall_pauses_while_a_resize_waits_for_a_window_size() {
        let mut stall = Stall::default();
        let t0 = Instant::now();
        stall.busy(t0, false);
        assert_eq!(stall.busy(t0 + STUCK_AFTER, true), Duration::ZERO);
        assert_eq!(stall.busy(t0 + STUCK_AFTER * 2, false), Duration::ZERO);
    }
}
