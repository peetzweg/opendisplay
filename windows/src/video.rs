//! Video path (PROTOCOL.md §5): session owner -> bounded hand-off -> decode+present thread.

use crate::mf::{Decoder, Frame, Gpu, Runtime};
use crate::monitor;
use crate::net::now_ms;
use crate::owner::{Cmd, Link, Shared, Work};
use crate::present::Presenter;
use crate::stats;
use crate::window::{self, Event, Ui};
use std::fmt::Write;
use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

const STATS_EVERY: Duration = Duration::from_secs(5);
/// Longest wait for the swap chain to take a frame before checking for new work again. Waiting on
/// the frame-latency handle wakes as soon as it is free; a sleep would round up to the 15.6 ms tick.
const PRESENT_WAIT: u32 = 4;
/// How long quitting waits for the owner to say goodbye to the sender.
const QUIT_WITHIN: Duration = Duration::from_millis(1500);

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

/// The decoder and its measurements. Single-threaded.
pub struct Pipeline {
    pub gpu: Gpu,
    decoder: Option<Decoder>,
    /// Decoders created so far; a new one means a new surface pool.
    pub builds: u64,
    /// Only an IDR decodes: after a reset or a decode error (§5.3).
    await_idr: bool,
    pub stats: Stats,
}

impl Pipeline {
    pub fn new(gpu: Gpu) -> Self {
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
            decoder: None,
            builds: 0,
            await_idr: true,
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
    }

    /// The stream restarts with new parameter sets (§5.2): a new decoder for the next IDR.
    pub fn reset_decoder(&mut self) {
        if self.decoder.take().is_some() {
            log::info!("parameter sets changed: rebuilding decoder");
            self.stats.rebuilds += 1;
        }
        self.await_idr = true;
    }

    /// Decodes one access unit. Returns the picture (if any) and whether the picture was lost,
    /// in which case nothing but an IDR decodes until one arrives.
    pub fn frame(&mut self, annexb: &[u8], is_idr: bool) -> (Option<Frame>, bool) {
        self.stats.frames_in += 1;
        self.stats.bytes += annexb.len() as u64;
        if self.await_idr && !is_idr {
            self.stats.skipped += 1;
            return (None, false);
        }
        if self.decoder.is_none() {
            let t = Instant::now();
            match Decoder::new(&self.gpu) {
                Ok(d) => {
                    log::info!(
                        "decoder created in {:.1} ms",
                        t.elapsed().as_secs_f64() * 1000.0
                    );
                    self.decoder = Some(d);
                    self.builds += 1;
                }
                Err(e) => {
                    log::error!("decoder init failed: {e}");
                    self.stats.errors += 1;
                    self.await_idr = true;
                    return (None, true);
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
                return (None, true);
            }
        };
        self.await_idr = false;
        if let Some(f) = &out {
            self.stats.frames_out += 1;
            self.stats.dec_us.push(t0.elapsed().as_micros() as u32);
            if f.size() != self.stats.size {
                self.stats.size = f.size();
                log::info!("decoding {}x{}", f.size().0, f.size().1);
            }
        }
        (out, false)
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

/// Opens the window and starts the decode+present thread. Window events only post [`Cmd`]s to
/// the session owner; nothing here writes to a socket.
pub fn spawn(
    name: String,
    cmd: UnboundedSender<Cmd>,
    shared: Arc<Shared>,
    work: Receiver<Work>,
) -> io::Result<Arc<Ui>> {
    let c = cmd.clone();
    let ui = window::spawn(move |e| {
        let _ = c.send(match e {
            Event::DisplayChanged => Cmd::Rehello,
            Event::Input(generation, m) => Cmd::Input(generation, m, now_ms()),
            Event::Locked(on) => Cmd::Lock(on),
            Event::Quit => {
                // The process exits when this returns: give the goodbye a moment to go out.
                let (tx, rx) = mpsc::channel();
                if c.send(Cmd::Quit(Some(tx))).is_ok() {
                    let _ = rx.recv_timeout(QUIT_WITHIN);
                }
                return;
            }
        });
    })?;
    let u = ui.clone();
    thread::Builder::new()
        .name("decode".into())
        .spawn(move || run(work, shared, cmd, u, &name))?;
    Ok(ui)
}

/// A decoded picture and its sender capture time on our clock (ms).
pub struct Decoded {
    pub frame: Frame,
    pub cap: Option<f64>,
}

/// The decode+present thread: decodes every frame of the live session generation, presents only
/// the newest. Work of an older generation is dropped unseen; a new one shows idle at once.
fn run(
    rx: Receiver<Work>,
    shared: Arc<Shared>,
    cmd: UnboundedSender<Cmd>,
    ui: Arc<Ui>,
    name: &str,
) {
    // First in, last out: COM and Media Foundation outlive everything below.
    let runtime = match Runtime::start() {
        Ok(r) => r,
        Err(e) => return log::error!("COM / Media Foundation init failed, video disabled: {e}"),
    };
    let gpu = match Gpu::new(&runtime, monitor::current().ok().map(|m| m.device).as_ref()) {
        Ok(g) => g,
        Err(e) => return log::error!("GPU init failed, video disabled: {e}"),
    };
    let mut presenter = match Presenter::new(&gpu, ui.hwnd(), name) {
        Ok(p) => p,
        Err(e) => return log::error!("swap chain init failed, video disabled: {e}"),
    };
    let mut pl = Pipeline::new(gpu);
    // The session generation on screen (`Shared::generation` is the live one).
    let mut generation = 0;
    let mut connected = false;
    // No picture since the session started or the decoder lost it; the owner hears when one is up.
    let mut waiting = true;
    let mut last_report = Instant::now();
    let mut builds = 0;
    // Decoded but not yet taken by the swap chain; a newer frame replaces it.
    let mut pending: Option<Decoded> = None;
    // On screen; holding it keeps its decoder surface from being reused.
    let mut shown: Option<Decoded> = None;
    // Redraw `shown` (resize, overlay toggle) even without a new frame.
    let mut dirty = true;
    let mut overlay_on = false;
    // Cursor state last drawn; a different one means redraw.
    let mut drawn_cursor = 0;
    let (mut text, mut wide) = (String::with_capacity(1024), Vec::<u16>::with_capacity(1024));
    loop {
        let wait = if pending.is_some() || dirty {
            Duration::ZERO
        } else {
            Duration::from_millis(100)
        };
        let work = rx.recv_timeout(wait);
        let now = Instant::now();
        let live = shared.generation();
        if live != generation {
            // The sender left or another took over: nothing of the old one is drawn again.
            generation = live;
            presenter.set_status(None);
            presenter.clear_cursor();
            pl.reset();
            ui.set_video(presenter.video_rect, None, generation);
            connected = false;
            waiting = true;
            (pending, shown, dirty) = (None, None, true);
            last_report = now;
        }
        match work {
            Ok(Work::Session {
                generation: g,
                peer,
            }) if g == generation => {
                presenter.set_status(peer);
                connected = peer.is_some();
            }
            Ok(Work::ResetDecoder(g)) if g == generation => {
                pl.reset_decoder();
                pending = None;
            }
            Ok(Work::Frame(f)) => {
                shared.queued.fetch_sub(1, Ordering::AcqRel);
                if f.generation != generation {
                    continue;
                }
                if let Some(n) = f.net_ms {
                    pl.stats.net_ms.push(n as f32);
                }
                let (frame, lost) = pl.frame(&f.annexb, f.is_idr);
                if let Some(frame) = frame {
                    let d = Decoded { frame, cap: f.cap };
                    pl.stats.stale += pending.replace(d).is_some() as u64;
                }
                if lost {
                    waiting = true;
                    let _ = cmd.send(Cmd::DecodeLost(generation));
                }
            }
            Ok(Work::Sprite(g, img)) if g == generation => {
                if let Err(e) = presenter.set_cursor(&img) {
                    log::warn!("cursor sprite rejected: {e}");
                }
                dirty = true;
            }
            Ok(Work::Cursor) => shared.cursor.woken.store(false, Ordering::Release),
            // Of an older generation.
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if pl.builds != builds {
            builds = pl.builds;
            presenter.forget();
        }
        if ui.resized.swap(false, Ordering::AcqRel) {
            if let Err(e) = presenter.resize() {
                log::error!("swap chain resize failed: {e}");
            }
            dirty = true;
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
        if pending.is_some() || dirty {
            drawn_cursor = c;
            let t0 = Instant::now();
            let overlay = overlay_on.then(|| {
                let link = shared.link();
                pl.overlay(
                    &mut text,
                    now - last_report,
                    shared.queued.load(Ordering::Relaxed),
                    &link,
                );
                if connected {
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
                    dirty = false;
                    // Input is taken against this picture, for this generation only.
                    ui.set_video(presenter.video_rect, size, generation);
                    if let Some(d) = pending.take() {
                        pl.presented(d.cap, t0.elapsed());
                        shown = Some(d);
                        if std::mem::take(&mut waiting) {
                            let _ = cmd.send(Cmd::Presented(generation));
                        }
                    }
                }
                // Swap chain busy (e.g. still showing a cursor-only redraw): retry with the newest frame once free.
                Ok(false) => presenter.wait(PRESENT_WAIT),
                Err(e) => {
                    // shortcut: no device-lost recovery; a removed GPU (driver update, TDR) needs a restart.
                    log::error!("present failed: {e}");
                    dirty = false;
                    shown = pending.take().or(shown);
                }
            }
        }
        if now - last_report >= STATS_EVERY {
            if connected {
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
}
