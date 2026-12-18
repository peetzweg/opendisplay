//! The Linux OpenDisplay receiver: a `ReceiverSession` wired to a TCP listener
//! (one sender at a time; a newcomer proves itself with bytes before it
//! replaces a live one, §1), an optional UDP cursor port
//! (§6.3), a Bonjour advertisement (§2.1), and a decode/present pipeline.

pub mod discovery;
#[cfg(feature = "gtk")]
pub mod gtk_ui;
pub mod id;
pub mod input;
pub mod outputs;
pub mod power;
pub mod stats;
pub mod video;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::Poll;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use opendisplay_proto::control::{ControlMessage, Hello};
use opendisplay_session::Now;
use opendisplay_session::receiver::{
    ReceiverAction, ReceiverConfig, ReceiverEvent, ReceiverSession,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::watch;
use tracing::{debug, info, warn};

use input::UserInput;
use opendisplay_proto::control::{Scroll, Touch};
use video::VideoOutput;

#[derive(Debug, Clone)]
pub struct Config {
    pub listen: SocketAddr,
    pub hello: Hello,
    /// Bind UDP `listen.port + 1` and offer it as `hello.cursorPort`.
    pub cursor_udp: bool,
    pub stats_every: Duration,
}

/// What happened over the receiver's lifetime, for tests and the exit log.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub connections: u32,
    pub adopted_over_live: u32,
    pub welcomes: u32,
    pub video_frames: u64,
    pub idr_frames: u64,
    pub decoder_resets: u32,
    pub decode_errors: u32,
    pub cursor_updates: u64,
    pub closes: u32,
    /// Touch/scroll messages sent from local input.
    pub input_events: u64,
    /// Sleep notifications handled.
    pub sleeps: u32,
    /// Frames that reached the sink (None when the backend cannot tell).
    pub rendered_frames: Option<u64>,
}

pub struct Receiver {
    cfg: Config,
    listener: TcpListener,
    udp: Option<UdpSocket>,
    video: Box<dyn VideoOutput>,
    /// Pointer input from the window, sent to the sender as touch/scroll.
    input: Option<tokio::sync::mpsc::UnboundedReceiver<UserInput>>,
    /// Sleep notifications (logind in the binary, a fake in tests).
    power: Option<tokio::sync::mpsc::UnboundedReceiver<power::PowerEvent>>,
}

fn now(start: Instant) -> Now {
    let wall_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    Now::new(start.elapsed(), wall_ms)
}

impl Receiver {
    /// Bind the TCP listener (and the UDP cursor port) but do not serve yet.
    pub async fn bind(mut cfg: Config, video: Box<dyn VideoOutput>) -> Result<Receiver> {
        let listener = TcpListener::bind(cfg.listen)
            .await
            .with_context(|| format!("binding {}", cfg.listen))?;
        let local = listener.local_addr()?;
        let udp = if cfg.cursor_udp {
            let port = local.port().wrapping_add(1);
            let addr = SocketAddr::new(local.ip(), port);
            match UdpSocket::bind(addr).await {
                Ok(s) => {
                    cfg.hello.cursor_port = Some(port as u32);
                    Some(s)
                }
                Err(e) => {
                    warn!("cursor UDP port {addr} unavailable ({e}); cursor stays on TCP");
                    cfg.hello.cursor_port = None;
                    None
                }
            }
        } else {
            cfg.hello.cursor_port = None;
            None
        };
        Ok(Receiver {
            cfg,
            listener,
            udp,
            video,
            input: None,
            power: None,
        })
    }

    /// Say `sleeping` and drop the sender when the machine goes to sleep.
    pub fn with_power(
        mut self,
        rx: tokio::sync::mpsc::UnboundedReceiver<power::PowerEvent>,
    ) -> Self {
        self.power = Some(rx);
        self
    }

    /// Forward local pointer input to the connected sender.
    pub fn with_input(mut self, rx: tokio::sync::mpsc::UnboundedReceiver<UserInput>) -> Self {
        self.input = Some(rx);
        self
    }

    pub fn local_addr(&self) -> Result<SocketAddr> {
        Ok(self.listener.local_addr()?)
    }

    pub fn hello(&self) -> &Hello {
        &self.cfg.hello
    }

    fn clear_video(&mut self) {
        if let Err(e) = self.video.clear() {
            warn!("clearing disconnected video failed: {e:#}");
        }
    }

    /// Serve until `shutdown` flips to true. Sends `closing` to a live sender
    /// on the way out.
    pub async fn run(mut self, mut shutdown: watch::Receiver<bool>) -> Result<Report> {
        let start = Instant::now();
        let mut report = Report::default();
        let mut sess = ReceiverSession::new(ReceiverConfig::new(self.cfg.hello.clone()));
        let mut current: Option<TcpStream> = None;
        let mut peer: Option<SocketAddr> = None;
        let mut newcomers: Vec<Newcomer> = Vec::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut newcomer_buf = vec![0u8; 64 * 1024];
        let mut udp_buf = vec![0u8; 2048];
        let mut tick = tokio::time::interval(Duration::from_millis(100));
        let mut stats_tick = tokio::time::interval(self.cfg.stats_every);
        stats_tick.reset();
        let mut window = stats::Window::default();
        let mut last_rendered: u64 = 0;
        info!(
            "listening on {} ({}x{} @{} scale {}, cursor UDP {:?}, video: {})",
            self.listener.local_addr()?,
            self.cfg.hello.pixels_wide,
            self.cfg.hello.pixels_high,
            self.cfg.hello.display_max_frame_rate.unwrap_or(60),
            self.cfg.hello.scale,
            self.cfg.hello.cursor_port,
            self.video.describe()
        );

        loop {
            let actions: Vec<ReceiverAction> = tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() { break; } else { continue; }
                }
                accepted = self.listener.accept() => {
                    let (mut stream, addr) = accepted.context("accept")?;
                    let _ = stream.set_nodelay(true);
                    report.connections += 1;
                    if current.is_some() {
                        // §1, §6.4: a newcomer proves itself with bytes before
                        // it replaces a live session. The loser of a sender's
                        // dial race, a reachability probe or a cable-upgrade
                        // probe that goes nowhere must not end it. Its hello
                        // leaves out cursorPort: a UDP flow started now could
                        // not be told apart from the live sender's.
                        let hello = Hello { cursor_port: None, ..sess.hello().clone() };
                        if let ReceiverAction::Send(bytes) = sess.control(&ControlMessage::Hello(hello)) {
                            if stream.write_all(&bytes).await.is_ok() {
                                debug!("newcomer {addr} waits for its first bytes");
                                newcomers.push(Newcomer { stream, addr, since: Instant::now() });
                            }
                        }
                        continue;
                    }
                    info!("sender connected from {addr}");
                    newcomers.clear();
                    current = Some(stream);
                    peer = Some(addr);
                    sess.handle(now(start), ReceiverEvent::Connected)
                }
                (i, read) = read_newcomers(&mut newcomers, &mut newcomer_buf) => {
                    let n = newcomers.swap_remove(i);
                    let len = match read {
                        Ok(0) | Err(_) => {
                            debug!("newcomer {} left without a word", n.addr);
                            continue;
                        }
                        Ok(len) => len,
                    };
                    // The race is decided: rival newcomers go.
                    newcomers.clear();
                    if let Some(old) = current.take() {
                        self.clear_video();
                        report.adopted_over_live += 1;
                        info!("sender {} replaces {}", n.addr, peer.map(|p| p.to_string()).unwrap_or_default());
                        tokio::spawn(hang_up(old, HANG_UP_WITHIN));
                    } else {
                        info!("sender connected from {}", n.addr);
                    }
                    current = Some(n.stream);
                    peer = Some(n.addr);
                    // The full hello (with cursorPort) follows, then the
                    // bytes that proved it, so none of them are lost.
                    let mut a = sess.handle(now(start), ReceiverEvent::Connected);
                    a.extend(sess.handle(now(start), ReceiverEvent::Bytes(&newcomer_buf[..len])));
                    a
                }
                read = read_current(&mut current, &mut buf) => {
                    match read {
                        Ok(0) | Err(_) => {
                            info!("sender {} disconnected", peer.map(|p| p.to_string()).unwrap_or_default());
                            current = None;
                            self.clear_video();
                            sess.handle(now(start), ReceiverEvent::Disconnected)
                        }
                        Ok(n) => sess.handle(now(start), ReceiverEvent::Bytes(&buf[..n])),
                    }
                }
                Some(power::PowerEvent::Sleeping { done }) = recv_power(&mut self.power) => {
                    report.sleeps += 1;
                    if let Some(mut s) = current.take() {
                        info!("going to sleep: telling the sender");
                        // §6.1: best effort, right before closing; the sender
                        // keeps listening for the wake and redials.
                        if let ReceiverAction::Send(bytes) = sess.control(&ControlMessage::Sleeping) {
                            let _ = s.write_all(&bytes).await;
                        }
                        tokio::spawn(hang_up(s, HANG_UP_WITHIN));
                        peer = None;
                        self.clear_video();
                        sess.handle(now(start), ReceiverEvent::Disconnected);
                    }
                    if let Some(done) = done {
                        let _ = done.send(());
                    }
                    continue;
                }
                Some(ev) = recv_input(&mut self.input) => {
                    if !sess.is_connected() {
                        debug!("input while no sender is connected: {ev:?}");
                        continue;
                    }
                    report.input_events += 1;
                    let msg = match ev {
                        UserInput::Touch { phase, x, y, local_ms } => ControlMessage::Touch(Touch {
                            phase,
                            x,
                            y,
                            // §6.1: in the sender's clock, omitted until the offset is known.
                            t: sess.clock().to_sender(local_ms),
                        }),
                        UserInput::Scroll { dx, dy } => ControlMessage::Scroll(Scroll { dx, dy }),
                    };
                    debug!("input {msg:?}");
                    vec![sess.control(&msg)]
                }
                dgram = recv_udp(&self.udp, &mut udp_buf) => {
                    let (n, from) = dgram.context("udp recv")?;
                    let mut h = DefaultHasher::new();
                    from.hash(&mut h);
                    sess.handle(now(start), ReceiverEvent::CursorDatagram { flow: h.finish(), payload: &udp_buf[..n] })
                }
                _ = tick.tick() => {
                    newcomers.retain(|n| {
                        let keep = n.since.elapsed() < NEWCOMER_PROVES_WITHIN;
                        if !keep {
                            debug!("newcomer {} stayed silent; dropped", n.addr);
                        }
                        keep
                    });
                    let mut a = sess.handle(now(start), ReceiverEvent::Tick);
                    if let Some(err) = self.video.poll_error() {
                        warn!("decoder error: {err}");
                        report.decode_errors += 1;
                        window.decode_error();
                        a.extend(sess.handle(now(start), ReceiverEvent::DecodeLost));
                    }
                    a
                }
                _ = stats_tick.tick() => {
                    let mut extra = serde_json::Map::new();
                    extra.insert("transport".into(), "wifi".into());
                    extra.insert("offsetKnown".into(), sess.clock().offset_ms().is_some().into());
                    if let Some(r) = sess.clock().best_rtt_ms() { extra.insert("rtt".into(), r.into()); }
                    extra.insert("stalls".into(), sess.counters.dropped_awaiting_idr.into());
                    extra.insert("decoder".into(), self.video.describe().into());
                    if let Some(r) = self.video.rendered() {
                        // The running total too: decoded-but-never-shown
                        // shows up as a total stuck at 0.
                        extra.insert("rendered".into(), r.into());
                        let delta = r - last_rendered;
                        last_rendered = r;
                        extra.insert("renderFps".into(), ((delta as f64 / self.cfg.stats_every.as_secs_f64() * 10.0).round() / 10.0).into());
                    }
                    for ms in self.video.take_decode_ms() {
                        window.decoded(ms);
                    }
                    let stats = window.flush(extra);
                    info!("stats {stats}");
                    if sess.is_connected() { vec![sess.control(&ControlMessage::Stats(stats))] } else { vec![] }
                }
            };
            let mut pending_decode_lost = false;
            for action in actions {
                match action {
                    ReceiverAction::Send(bytes) => {
                        if let Some(s) = current.as_mut() {
                            if let Err(e) = s.write_all(&bytes).await {
                                warn!("write to sender failed: {e}");
                                current = None;
                                self.clear_video();
                                sess.handle(now(start), ReceiverEvent::Disconnected);
                                // Actions parsed from the same read may include
                                // video/cursors; never redraw a closed session.
                                break;
                            }
                        }
                    }
                    ReceiverAction::ResetDecoder => {
                        report.decoder_resets += 1;
                        if let Err(e) = self.video.reset() {
                            warn!("decoder reset failed: {e:#}");
                        }
                    }
                    ReceiverAction::Video(v) => {
                        let n = now(start);
                        let e2e = v.captured_local_ms.map(|c| n.wall_ms - c);
                        let net = v.sent_local_ms.map(|s| n.wall_ms - s);
                        window.frame(v.annexb.len(), v.is_idr, e2e, net);
                        report.video_frames += 1;
                        if v.is_idr {
                            report.idr_frames += 1;
                        }
                        if let Some(s) = v.sps {
                            debug!(
                                "stream {}x{} profile {} level {}",
                                s.width, s.height, s.profile_idc, s.level_idc
                            );
                        }
                        if let Err(e) = self.video.push(&v.annexb, v.is_idr) {
                            warn!("decoder push failed: {e:#}");
                            report.decode_errors += 1;
                            window.decode_error();
                            pending_decode_lost = true;
                        }
                    }
                    ReceiverAction::Cursor { x, y, visible } => {
                        report.cursor_updates += 1;
                        self.video.cursor(x, y, visible);
                    }
                    ReceiverAction::CursorImage(img) => self.video.cursor_image(&img),
                    ReceiverAction::Welcome(w) => {
                        report.welcomes += 1;
                        info!("welcome: sender pv {} min {}", w.pv, w.min);
                    }
                    ReceiverAction::SenderOutdated {
                        sender_pv,
                        required,
                    } => {
                        warn!(
                            "sender speaks pv {sender_pv}, this receiver needs {required}: update the sender"
                        );
                    }
                    ReceiverAction::UpdateRequired(u) => {
                        warn!(
                            "sender says this receiver must update: {} ({})",
                            u.message, u.store
                        );
                    }
                    ReceiverAction::StreamConfig(s) => {
                        info!(
                            "streamConfig {} {}x{} @{}",
                            s.codec, s.width, s.height, s.frames_per_second
                        );
                    }
                    ReceiverAction::SenderHealth(p) => debug!("sender health {p:?}"),
                    ReceiverAction::Close(reason) => {
                        report.closes += 1;
                        info!("closing connection: {reason:?}");
                        current = None;
                        self.clear_video();
                    }
                    ReceiverAction::Warn(m) => warn!("{m}"),
                }
            }
            if pending_decode_lost {
                let a = sess.handle(now(start), ReceiverEvent::DecodeLost);
                for action in a {
                    if let (ReceiverAction::Send(bytes), Some(s)) = (action, current.as_mut()) {
                        let _ = s.write_all(&bytes).await;
                    }
                }
            }
        }
        if let Some(mut s) = current.take() {
            self.clear_video();
            if let ReceiverAction::Send(bytes) = sess.control(&ControlMessage::Closing) {
                let _ = s.write_all(&bytes).await;
            }
            hang_up(s, HANG_UP_WITHIN).await;
        }
        report.rendered_frames = self.video.rendered();
        info!("{report:?}");
        Ok(report)
    }
}

/// How long a newcomer may stay silent before it is dropped (as on
/// Android; silence this long is death anyway, §8.2).
const NEWCOMER_PROVES_WITHIN: Duration = Duration::from_secs(5);

/// A connection that arrived while a session was live and has not sent
/// anything yet.
struct Newcomer {
    stream: TcpStream,
    addr: SocketAddr,
    since: Instant,
}

/// The first newcomer to send bytes or close, with what its read returned.
async fn read_newcomers(
    newcomers: &mut [Newcomer],
    buf: &mut [u8],
) -> (usize, std::io::Result<usize>) {
    if newcomers.is_empty() {
        return std::future::pending().await;
    }
    std::future::poll_fn(|cx| {
        for (i, n) in newcomers.iter_mut().enumerate() {
            let mut rb = ReadBuf::new(buf);
            if let Poll::Ready(r) = Pin::new(&mut n.stream).poll_read(cx, &mut rb) {
                return Poll::Ready((i, r.map(|()| rb.filled().len())));
            }
        }
        Poll::Pending
    })
    .await
}

/// How long [`hang_up`] waits for the sender to close its side.
const HANG_UP_WITHIN: Duration = Duration::from_millis(500);

/// Close after a courtesy message (`sleeping`, `closing`) without losing it.
/// Dropping a socket with unread video in it sends RST, and a sender that
/// writes a frame before reading the message then fails on that write and
/// never sees it. Send FIN instead and drain until the sender hangs up.
async fn hang_up(mut s: TcpStream, within: Duration) {
    let _ = s.shutdown().await;
    let mut buf = vec![0u8; 64 * 1024];
    let _ = tokio::time::timeout(within, async {
        while matches!(s.read(&mut buf).await, Ok(n) if n > 0) {}
    })
    .await;
}

async fn read_current(current: &mut Option<TcpStream>, buf: &mut [u8]) -> std::io::Result<usize> {
    match current {
        Some(s) => s.read(buf).await,
        None => std::future::pending().await,
    }
}

async fn recv_power(
    power: &mut Option<tokio::sync::mpsc::UnboundedReceiver<power::PowerEvent>>,
) -> Option<power::PowerEvent> {
    match power {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn recv_input(
    input: &mut Option<tokio::sync::mpsc::UnboundedReceiver<UserInput>>,
) -> Option<UserInput> {
    match input {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn recv_udp(udp: &Option<UdpSocket>, buf: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
    match udp {
        Some(s) => s.recv_from(buf).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sender that keeps streaming after `sleeping` and reads it only
    /// later: its writes still go through and the message arrives before
    /// EOF. A plain drop answers the unread video with RST and fails both.
    #[tokio::test]
    async fn hang_up_keeps_the_message_for_a_streaming_sender() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut sender = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (mut rx, _) = listener.accept().await.unwrap();
        sender.write_all(&[0; 4096]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        rx.write_all(b"sleeping").await.unwrap();
        let hung = tokio::spawn(hang_up(rx, Duration::from_secs(2)));
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            sender
                .write_all(&[0; 4096])
                .await
                .expect("frame after sleeping");
        }
        let mut got = Vec::new();
        sender.read_to_end(&mut got).await.unwrap();
        assert_eq!(got, b"sleeping");
        drop(sender);
        tokio::time::timeout(Duration::from_secs(1), hung)
            .await
            .expect("hang_up ends when the sender closes")
            .unwrap();
    }
}
