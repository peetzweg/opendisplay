//! The session owner (PROTOCOL.md §1, §6, §8). One thread owns the listener, the live
//! connection, the UDP cursor socket, every deadline and the one shared [`ReceiverSession`].
//! Nothing else touches a socket: the window and the render thread post [`Cmd`]s, and the owner
//! hands video and cursor work to the render thread as [`Work`].
//!
//! A connection that arrives while a sender is live is parked until it sends bytes (§1).
//!
//! While the Windows session is locked the owner does not listen: no accepts, no UDP cursor port,
//! no Bonjour record, like the Apple receivers (Shared/StreamReceiver.swift `enterSleep`). The
//! live sender hears `sleeping` once; unlocking re-arms everything.
//!
//! Every adoption and every disconnect starts a new generation. Work, commands and the window's
//! input carry the generation they belong to, so nothing queued for one sender reaches the
//! screen or the socket of the next.
//!
//! A current-thread Tokio runtime waits on all of these at once; it replaces a reader thread, a
//! ping thread, an input thread and a UDP thread that each wrote to the socket on their own.

use crate::cursor::{self, Cursor};
use crate::net::{self, now_ms};
use crate::stats;
use opendisplay_proto::control::{
    ControlMessage, CursorImg, Hello, Pencil, PencilPhase, Ping, Proximity, Touch, TouchPhase,
    UpdateRequired,
};
use opendisplay_proto::encode_frame;
use opendisplay_session::Now;
use opendisplay_session::receiver::{
    ReceiverAction, ReceiverConfig, ReceiverEvent, ReceiverSession, VideoOut,
};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::mem::{Discriminant, discriminant};
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::Poll;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{MissedTickBehavior, timeout};

/// Frames that may wait for the decoder. Every P-frame is a reference, so a frame cannot be
/// skipped without losing the picture until the next IDR. Overflowing it means we are really
/// behind: drop up to the next IDR and ask for one.
///
/// A hardware decoder can take 50-170 ms on its first frame after being created or reset
/// (#629). At 60 fps three frames cover only ~50 ms, so one slow first frame used to overflow
/// the queue, request an IDR, and send the rebuilt decoder into the same stall again. Sixteen
/// frames cover ~267 ms at 60 fps and still bound the hand-off.
pub const QUEUE: usize = 16;
const TICK: Duration = Duration::from_millis(100);
/// A sender that takes none of what is queued for it this long stopped reading: drop it.
const WRITE_WITHIN: Duration = Duration::from_secs(2);
/// No picture and no frame this long after connecting: ask for a keyframe. The session asks by
/// itself when a P-frame arrives while it waits for an IDR; this covers a quiet sender, or one
/// whose IDR was lost.
const PICTURE_WITHIN: Duration = Duration::from_millis(500);
/// While still without a picture and nothing arrives, ask again this often.
const RETRY_EVERY: Duration = Duration::from_secs(1);
/// Warnings logged per connection; the session already reports each cause once.
const WARNINGS: usize = 32;
/// Superseded UDP flows remembered, so a late datagram cannot take the channel back.
const RETIRED_FLOWS: usize = 8;
/// `sleeping` and `closing` are best-effort (§6.1): a sender that does not take them this soon
/// gets none.
const GOODBYE_WITHIN: Duration = Duration::from_millis(500);
/// After a goodbye, how long to drain the sender's data while it hangs up.
const HANG_UP_WITHIN: Duration = Duration::from_millis(500);
/// Listening again after an unlock failed (port taken meanwhile): retry this often.
const RELISTEN_EVERY: Duration = Duration::from_secs(2);
/// How long a newcomer may stay silent before it is dropped (silence this long is death, §8.2).
const NEWCOMER_PROVES_WITHIN: Duration = Duration::from_secs(5);
/// How long a datagram may still arrive from a sender that left before one of its datagrams was
/// seen ([`State::unflowed`]): as long as silence takes to be death (§8.2), far beyond any
/// queueing on a LAN.
const UNFLOWED_FOR: Duration = Duration::from_secs(5);
/// Newcomers parked at once; the oldest goes first.
pub const NEWCOMERS: usize = 4;

/// What the window and the render thread ask of the owner. A generation that is no longer the
/// live one makes the command a no-op.
pub enum Cmd {
    /// Input captured at `at` (our clock, ms), `t` unset, against a picture of that generation.
    Input(u64, Box<ControlMessage>, f64),
    /// Windows cancelled the pen stroke of that generation (palm rejection, capture lost): end
    /// it without a click ([`State::pen_cancelled`]).
    PenCancel(u64, f64),
    /// The display or the decode ceiling changed: re-send `hello` (§6.1, §6.7).
    Rehello,
    /// The Windows session was locked (true) or unlocked (false).
    Lock(bool),
    /// Say `closing` and stop; `done` hears when that is over.
    Quit(Option<mpsc::Sender<()>>),
    /// The decoder lost the picture and needs an IDR (§5.3).
    DecodeLost(u64),
    /// A picture is on screen, decoded from a frame queued at that loss epoch
    /// ([`Frame::epoch`]): stop asking for one, unless the picture was lost again since.
    Presented(u64, u64),
    /// The render thread's measurements; the owner adds the link's and sends `stats`.
    Stats(u64, stats::Stats),
    /// Video cannot be shown for that generation (no decoder path works for its stream): the
    /// sender hears `closing` and the connection ends; the idle screen says why until the next
    /// sender.
    Halt(u64, String),
    /// The video worker is gone (device lost, crashed): a sender could only stream into
    /// nothing, so the owner says `closing`, drains and stops ([`Owner::join`] gives the reason).
    Down(String),
}

/// What the render thread is handed, in order, tagged with its generation. The render thread
/// compares against [`Shared::generation`] and drops what is stale before it is decoded or shown.
/// However far behind it falls, this stays bounded: at most [`QUEUE`] frames, one sprite and one
/// cursor wake-up, and what each sender change or halt brings.
pub enum Work {
    /// A generation began: a sender was adopted (`Some`) or the last one left (`None`).
    Session {
        generation: u64,
        peer: Option<IpAddr>,
    },
    Frame(Frame),
    /// A new cursor sprite (§6.2) is in [`Shared::sprite`]. At most one is queued.
    Sprite,
    /// The cursor moved: redraw. At most one is queued ([`Cursor::woken`]).
    Cursor,
    /// No video for this generation: show the reason instead (an update is required, the codec
    /// is not supported, the decoder failed and the sender was let go). Nothing more of its
    /// video follows.
    Halt(u64, String),
}

/// One access unit for the decoder.
pub struct Frame {
    pub generation: u64,
    /// Annex B, 4-byte start codes, owned: moved here from the session without a copy.
    pub annexb: Vec<u8>,
    pub is_idr: bool,
    /// How many times the picture had been lost (or the decoder reset) when this frame was
    /// queued. The render thread reports the first picture of each epoch, so an older picture
    /// that shows up late cannot end the recovery from a newer loss.
    pub epoch: u64,
    /// Drop the decoder and any picture not yet shown first (new connection, §5.2 stream change,
    /// frames dropped before this IDR). Carried by the next frame, so resets cannot pile up.
    pub reset: bool,
    /// Sender capture time on our clock (ms), once the clock offset is known.
    pub cap: Option<f64>,
    /// Sender send to our socket read, ms, once the clock offset is known.
    pub net_ms: Option<f64>,
}

/// State the owner publishes for the render thread.
#[derive(Default)]
pub struct Shared {
    /// The live generation; bumped before anything of the new one is posted.
    pub(crate) generation: AtomicU64,
    /// Frames posted as [`Work::Frame`] and not yet taken.
    pub queued: AtomicUsize,
    pub cursor: Cursor,
    /// The newest cursor sprite and its generation, until the render thread takes it.
    pub sprite: Mutex<Option<(u64, CursorImg)>>,
    link: Mutex<Link>,
    /// Set by the render thread: video decodes in software, so `hello` announces a lower
    /// ceiling ([`crate::path::ceiling`]). A change comes with [`Cmd::Rehello`].
    pub software_decode: AtomicBool,
}

impl Shared {
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn link(&self) -> Link {
        self.link.lock().unwrap().clone()
    }
}

/// The connection's numbers, for the overlay and the stats line.
#[derive(Clone, Default)]
pub struct Link {
    pub rtt: Option<f64>,
    /// Counters from the sender's last `ping` (§6.2).
    pub health: Ping,
    pub kf: u64,
    /// Frames the session dropped while waiting for an IDR.
    pub skipped: u64,
    /// Frames dropped because the decoder queue was full.
    pub drops: u64,
}

pub struct Config {
    /// TCP port; 0 picks one (tests). The UDP cursor port is the next one (§6.3).
    pub port: u16,
    pub cursor_udp: bool,
    /// The Windows session is locked at start: wait for [`Cmd::Lock`]`(false)` to listen.
    pub locked: bool,
}

/// The app's side of things, called on the owner thread.
pub struct Hooks {
    /// The current `hello` (§6.1); the owner fills in `cursorPort`.
    pub hello: Box<dyn FnMut() -> Hello + Send>,
    /// The sender says this receiver must be updated (§6.2).
    pub alert: Box<dyn FnMut(String) + Send>,
    /// Advertise (true) or withdraw (false) the Bonjour service (§2.1): on while listening.
    pub advertise: Box<dyn FnMut(bool) + Send>,
}

pub struct Owner {
    /// Where the listener is bound.
    pub addr: SocketAddr,
    thread: JoinHandle<Option<String>>,
}

impl Owner {
    /// Waits until the owner stopped: after [`Cmd::Quit`] (None), or after [`Cmd::Down`] or a
    /// crash, with the reason.
    pub fn join(self) -> Option<String> {
        self.thread
            .join()
            .unwrap_or_else(|_| Some("the network thread crashed".into()))
    }
}

pub fn channel() -> (UnboundedSender<Cmd>, UnboundedReceiver<Cmd>) {
    unbounded_channel()
}

/// Binds the listener (so a busy port fails here, even when starting locked) and starts the
/// owner thread.
pub fn spawn(
    cfg: Config,
    hooks: Hooks,
    cmds: UnboundedReceiver<Cmd>,
    shared: Arc<Shared>,
    work: mpsc::Sender<Work>,
) -> io::Result<Owner> {
    let listener = net::listen(cfg.port)?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    // Locked: not even the kernel's backlog takes a connection.
    let listener = (!cfg.locked).then_some(listener);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let st = State {
        sess: ReceiverSession::new(ReceiverConfig::new(Hello::default())),
        start: Instant::now(),
        shared,
        work,
        hooks,
        port: addr.port(),
        cursor_udp: cfg.cursor_udp,
        listener: None,
        udp: None,
        cursor_port: None,
        relisten: None,
        parked: Vec::new(),
        generation: 0,
        flows: Flows::default(),
        unflowed: None,
        conn: None,
        out: Out::default(),
        deadline: None,
        epoch: 0,
        gap: false,
        reset: false,
        locked: cfg.locked,
        halted: false,
        stroke: None,
        held: Held::default(),
        kf: encode_frame(&ControlMessage::Kf.to_payload().expect("kf serializes")),
        warned: 0,
        drops: 0,
    };
    let thread = thread::Builder::new()
        .name("net".into())
        .spawn(move || rt.block_on(run(st, listener, cmds)))?;
    Ok(Owner { addr, thread })
}

/// The UDP cursor socket on `port + 1`; None (cursor over TCP only) if it cannot be bound.
fn bind_udp(port: u16) -> Option<UdpSocket> {
    let p = port.checked_add(1)?;
    net::bind_udp(p)
        .and_then(|u| {
            u.set_nonblocking(true)?;
            UdpSocket::from_std(u)
        })
        .inspect_err(|e| log::warn!("UDP {p} unavailable ({e}): cursor over TCP only"))
        .ok()
}

struct Conn {
    stream: TcpStream,
    peer: SocketAddr,
    /// Offered the UDP cursor port.
    udp: bool,
}

/// A connection that arrived while a sender was live and has not sent anything yet (§1).
struct Newcomer {
    stream: TcpStream,
    peer: SocketAddr,
    since: Instant,
}

struct State {
    sess: ReceiverSession,
    start: Instant,
    shared: Arc<Shared>,
    work: mpsc::Sender<Work>,
    hooks: Hooks,
    /// TCP port, fixed at start; UDP is the next one.
    port: u16,
    cursor_udp: bool,
    /// None while locked (and until listening again works).
    listener: Option<TcpListener>,
    udp: Option<UdpSocket>,
    cursor_port: Option<u16>,
    /// Try listening again at this point.
    relisten: Option<Instant>,
    /// Newcomers waiting to prove themselves (§1).
    parked: Vec<Newcomer>,
    /// The live generation, mirrored in [`Shared::generation`].
    generation: u64,
    flows: Flows,
    /// The host of the last connection that was offered the UDP cursor port and sent nothing on
    /// it, and when it left: a datagram of that sender may still arrive, and the wire has no
    /// session token to tell it from the next one's (§6.3). Connections from that host keep their
    /// cursor on TCP for [`UNFLOWED_FOR`], also across reconnects that never had the port.
    unflowed: Option<(IpAddr, Instant)>,
    conn: Option<Conn>,
    /// What the live sender has yet to read.
    out: Out,
    /// Ask for a keyframe at this point unless a picture shows up first. A queued frame moves it
    /// out: while frames flow, the decoder has work and the session paces its own requests.
    deadline: Option<Instant>,
    /// Losses so far: frames dropped here, the decoder losing the picture, a decoder reset.
    /// Only a picture of the latest epoch ends the retries ([`Cmd::Presented`]).
    epoch: u64,
    /// A frame was dropped here: only an IDR may follow (§5.3), on a fresh decoder.
    gap: bool,
    /// The next frame starts on a fresh decoder ([`Frame::reset`]).
    reset: bool,
    locked: bool,
    /// The live connection gets no video, input or keyframe requests ([`Cmd::Halt`]).
    halted: bool,
    /// Whether the stylus stroke in progress goes out as `pencil` (decided at its `down`), so a
    /// `welcome` that arrives mid-stroke cannot switch it to another message type.
    stroke: Option<bool>,
    held: Held,
    /// A `kf` request on the wire: the session asks for one by itself when video arrives, and a
    /// halted connection gets none.
    kf: Vec<u8>,
    warned: usize,
    drops: u64,
}

async fn run(
    mut st: State,
    listener: Option<std::net::TcpListener>,
    mut cmds: UnboundedReceiver<Cmd>,
) -> Option<String> {
    match listener.map(TcpListener::from_std) {
        Some(Ok(l)) => st.listening(l),
        Some(Err(e)) => st.listen_failed(e),
        None => log::info!("session locked: not listening until it is unlocked"),
    }
    let mut buf = vec![0u8; 1 << 20];
    let mut first = vec![0u8; 64 * 1024];
    let mut udp_buf = [0u8; 2048];
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            cmd = cmds.recv() => match cmd {
                Some(Cmd::Quit(done)) => {
                    st.quit("quitting").await;
                    if let Some(d) = done {
                        let _ = d.send(());
                    }
                    return None;
                }
                // The video worker is gone for good (device lost, crashed): nobody may connect to
                // a receiver that cannot show anything, and the sender does not redial.
                Some(Cmd::Down(why)) => {
                    log::error!("video failed, stopping: {why}");
                    st.quit("video failed").await;
                    return Some(why);
                }
                Some(c) => st.command(c).await,
                None => {
                    st.quit("quitting").await;
                    return None;
                }
            },
            accepted = accept(&st.listener) => match accepted {
                Ok((stream, peer)) => st.accept(stream, peer).await,
                Err(e) => log::warn!("accept failed: {e}"),
            },
            (i, read) = read_newcomers(&mut st.parked, &mut first) => {
                let n = st.parked.remove(i);
                match read {
                    // The bytes that proved it are the new session's first.
                    Ok(len) if len > 0 => st.adopt(n.stream, n.peer, &first[..len]),
                    _ => log::debug!("newcomer {} left without a word", n.peer),
                }
            },
            read = read(&st.conn, &mut buf) => match read {
                Ok(0) => st.disconnect("closed by sender"),
                Ok(n) => {
                    let a = st.sess.handle(st.now(), ReceiverEvent::Bytes(&buf[..n]));
                    st.apply(a);
                }
                Err(e) => st.disconnect(&e.to_string()),
            },
            wrote = write(&st.conn, &st.out.bytes) => match wrote {
                Ok(n) => st.out.wrote(n),
                Err(e) => st.disconnect(&format!("write failed: {e}")),
            },
            dgram = recv_udp(&st.udp, &mut udp_buf) => match dgram {
                Ok((n, from)) => st.datagram(&udp_buf[..n], from),
                // WSAEMSGSIZE: larger than any cursor message, and already discarded.
                Err(e) if e.raw_os_error() == Some(10040) => {}
                Err(e) => {
                    log::error!("UDP cursor listener failed ({e}); withdrawing cursorPort");
                    st.udp = None;
                    st.cursor_port = None;
                    st.rehello("cursor listener stopped");
                }
            },
            _ = tick.tick() => st.tick(),
        }
    }
}

async fn accept(listener: &Option<TcpListener>) -> io::Result<(TcpStream, SocketAddr)> {
    match listener {
        Some(l) => l.accept().await,
        None => std::future::pending().await,
    }
}

async fn read(conn: &Option<Conn>, buf: &mut [u8]) -> io::Result<usize> {
    let Some(c) = conn else {
        return std::future::pending().await;
    };
    loop {
        c.stream.readable().await?;
        match c.stream.try_read(buf) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            r => return r,
        }
    }
}

/// Writes what the socket takes of `bytes` now; waits while there is nothing to write.
async fn write(conn: &Option<Conn>, bytes: &[u8]) -> io::Result<usize> {
    let Some(c) = conn.as_ref().filter(|_| !bytes.is_empty()) else {
        return std::future::pending().await;
    };
    loop {
        c.stream.writable().await?;
        match c.stream.try_write(bytes) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            r => return r,
        }
    }
}

/// The first newcomer to send bytes or close, with what its read returned.
async fn read_newcomers(newcomers: &mut [Newcomer], buf: &mut [u8]) -> (usize, io::Result<usize>) {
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

async fn recv_udp(udp: &Option<UdpSocket>, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
    match udp {
        Some(s) => s.recv_from(buf).await,
        None => std::future::pending().await,
    }
}

impl State {
    fn now(&self) -> Now {
        Now::new(self.start.elapsed(), now_ms())
    }

    /// The app's current `hello` with our `cursorPort`.
    fn hello(&mut self) -> Hello {
        let udp = self.conn.as_ref().is_none_or(|c| c.udp);
        Hello {
            cursor_port: self.cursor_port.filter(|_| udp).map(u32::from),
            ..(self.hooks.hello)()
        }
    }

    fn post(&self, w: Work) {
        let _ = self.work.send(w);
    }

    /// Retires everything of the current generation: the render thread drops its queued work
    /// and shows idle at once, the cursor is hidden, and stale commands become no-ops.
    fn next_generation(&mut self, peer: Option<IpAddr>) {
        self.generation += 1;
        self.shared
            .generation
            .store(self.generation, Ordering::Release);
        self.shared.cursor.clear();
        // The overlay and `stats` describe this sender only, never the last one's numbers.
        *self.shared.link.lock().unwrap() = Link::default();
        self.post(Work::Session {
            generation: self.generation,
            peer,
        });
    }

    /// Listening: the UDP cursor port too, `hello` updated, Bonjour on (§2.1, §6.3).
    fn listening(&mut self, listener: TcpListener) {
        self.listener = Some(listener);
        self.relisten = None;
        self.udp = if self.cursor_udp {
            bind_udp(self.port)
        } else {
            None
        };
        self.cursor_port = self.udp.as_ref().map(|_| self.port + 1);
        let hello = self.hello();
        self.sess.update_hello(hello);
        (self.hooks.advertise)(true);
        log::info!(
            "listening on TCP {} (cursor UDP {:?})",
            self.port,
            self.cursor_port
        );
    }

    fn listen_failed(&mut self, e: io::Error) {
        log::error!("cannot listen on TCP {} ({e}); retrying", self.port);
        self.relisten = Some(Instant::now() + RELISTEN_EVERY);
    }

    fn listen(&mut self) {
        match net::listen(self.port).and_then(|l| {
            l.set_nonblocking(true)?;
            TcpListener::from_std(l)
        }) {
            Ok(l) => self.listening(l),
            Err(e) => self.listen_failed(e),
        }
    }

    /// Nobody can see the screen: stop taking senders before the live one hears `sleeping`.
    async fn lock(&mut self) {
        if std::mem::replace(&mut self.locked, true) {
            return;
        }
        log::info!("session locked: not listening, Bonjour withdrawn");
        self.stop_listening();
        if let Some(s) = self
            .goodbye(ControlMessage::Sleeping, "session locked")
            .await
        {
            tokio::spawn(hang_up(s));
        }
    }

    fn unlock(&mut self) {
        if std::mem::replace(&mut self.locked, false) {
            log::info!("session unlocked");
            self.listen();
        }
    }

    fn stop_listening(&mut self) {
        if self.listener.take().is_some() {
            (self.hooks.advertise)(false);
        }
        self.relisten = None;
        self.parked.clear();
        self.udp = None;
        self.cursor_port = None;
    }

    async fn accept(&mut self, stream: TcpStream, peer: SocketAddr) {
        let _ = stream.set_nodelay(true);
        if self.conn.is_none() {
            return self.adopt(stream, peer, &[]);
        }
        // §1: a newcomer proves itself with bytes before it replaces the live sender; it may be
        // the loser of a dial race or a probe (§6.4). Its hello leaves out cursorPort: a UDP flow
        // started now could not be told apart from the live sender's.
        let hello = Hello {
            cursor_port: None,
            ..self.sess.hello().clone()
        };
        let mut stream = stream;
        if let ReceiverAction::Send(b) = self.sess.control(&ControlMessage::Hello(hello))
            && let Ok(Ok(())) = timeout(WRITE_WITHIN, stream.write_all(&b)).await
        {
            log::debug!("newcomer {peer} waits for its first bytes");
            if self.parked.len() == NEWCOMERS {
                self.parked.remove(0);
            }
            self.parked.push(Newcomer {
                stream,
                peer,
                since: Instant::now(),
            });
        }
    }

    /// Makes `stream` the live connection, replacing any other: decoder reset and full `hello`
    /// first (§6.1), then `first`, the bytes it proved itself with. The race is decided, so
    /// parked rivals go, also when the receiver was idle (as the Apple and Linux receivers do).
    fn adopt(&mut self, stream: TcpStream, peer: SocketAddr, first: &[u8]) {
        self.parked.clear();
        match self.conn.take() {
            Some(mut old) => {
                log::info!("sender {peer} replaces {}", old.peer);
                self.left(&old);
                // Off the new sender's path: the old one gets a moment to hear its contacts end,
                // after what it was still to read.
                let mut bye = std::mem::take(&mut self.out).bytes;
                bye.extend(self.release());
                if !bye.is_empty() {
                    tokio::spawn(async move {
                        let _ = timeout(GOODBYE_WITHIN, old.stream.write_all(&bye)).await;
                    });
                }
            }
            None => log::info!("sender connected from {peer}"),
        }
        let host = peer.ip().to_canonical();
        let udp = self.cursor_port.is_some()
            && !self
                .unflowed
                .is_some_and(|(h, t)| h == host && t.elapsed() < UNFLOWED_FOR);
        if !udp && self.cursor_port.is_some() {
            log::info!("{peer}: cursor over TCP, a datagram of the last sender may still arrive");
        }
        self.conn = Some(Conn { stream, peer, udp });
        // The hello `Connected` sends offers the cursor port only if `udp`; the old sender is
        // gone, so the hello this would send it is not.
        let hello = self.hello();
        drop(self.sess.update_hello(hello));
        self.halted = false;
        self.stroke = None;
        self.held = Held::default();
        self.warned = 0;
        self.drops = 0;
        self.gap = false;
        self.flows.new_connection();
        self.next_generation(Some(host));
        self.deadline = Some(Instant::now() + PICTURE_WITHIN);
        let now = self.now();
        let mut a = self.sess.handle(now, ReceiverEvent::Connected);
        a.extend(self.sess.handle(now, ReceiverEvent::Bytes(first)));
        self.apply(a);
    }

    fn disconnect(&mut self, why: &str) {
        drop(self.end(why));
    }

    /// Ends the live connection and hands back its socket.
    fn end(&mut self, why: &str) -> Option<TcpStream> {
        let c = self.conn.take()?;
        log::info!("sender {} disconnected: {why}", c.peer);
        self.left(&c);
        self.out = Out::default();
        self.sess.handle(self.now(), ReceiverEvent::Disconnected);
        self.deadline = None;
        self.next_generation(None);
        Some(c.stream)
    }

    /// `c` is no longer the live connection ([`State::unflowed`]).
    fn left(&mut self, c: &Conn) {
        if c.udp && self.flows.current.is_none() {
            self.unflowed = Some((c.peer.ip().to_canonical(), Instant::now()));
        }
    }

    /// Queues wire bytes for the live sender ([`Out`]).
    fn write(&mut self, bytes: &[u8]) {
        if self.conn.is_some() {
            self.out.push(bytes, None);
        }
    }

    /// Queues `msg`; a move replaces one of its kind that has not started to go out.
    fn send(&mut self, msg: &ControlMessage) {
        let moves = matches!(
            msg,
            ControlMessage::Touch(Touch {
                phase: TouchPhase::Moved,
                ..
            }) | ControlMessage::Pencil(Pencil {
                phase: PencilPhase::Move | PencilPhase::Hover,
                ..
            })
        );
        if let (Some(_), ReceiverAction::Send(b)) = (&self.conn, self.sess.control(msg)) {
            self.out.push(&b, moves.then(|| discriminant(msg)));
        }
    }

    /// Carries out the session's actions in order. Stops at a disconnect: whatever followed
    /// belonged to the connection that just ended.
    fn apply(&mut self, actions: Vec<ReceiverAction>) {
        let mut dropped = false;
        for a in actions {
            if self.conn.is_none() {
                break;
            }
            match a {
                ReceiverAction::Send(b) if self.halted && b == self.kf => {}
                ReceiverAction::Send(b) => self.write(&b),
                ReceiverAction::ResetDecoder => self.reset_decoder(),
                ReceiverAction::Video(v) => dropped |= self.video(v),
                ReceiverAction::Cursor { x, y, visible } => {
                    if self.shared.cursor.set(x, y, visible) {
                        self.wake();
                    }
                }
                ReceiverAction::CursorImage(img) => {
                    let slot = self
                        .shared
                        .sprite
                        .lock()
                        .unwrap()
                        .replace((self.generation, img));
                    // A wake-up still queued takes this one instead.
                    if slot.is_none() {
                        self.post(Work::Sprite);
                    }
                }
                ReceiverAction::Welcome(w) => {
                    log::info!("welcome: sender pv {}, min {}", w.pv, w.min)
                }
                ReceiverAction::SenderOutdated {
                    sender_pv,
                    required,
                } => log::warn!("sender speaks pv {sender_pv}, this receiver needs {required}"),
                // §6.2: the sender may keep streaming; blocking is ours to do.
                ReceiverAction::UpdateRequired(u) => {
                    log::error!("sender requires an update of this receiver: {u:?}");
                    let text = update_text(&u);
                    (self.hooks.alert)(text.clone());
                    self.halt(text);
                }
                ReceiverAction::StreamConfig(s) => {
                    log::info!(
                        "streamConfig {} {}x{} @{}",
                        s.codec,
                        s.width,
                        s.height,
                        s.frames_per_second
                    );
                    // We never offer anything else in videoCaps (§6.4), so this is a sender bug;
                    // without streamConfig the stream is H.264.
                    if s.codec != "h264" {
                        self.halt(format!(
                            "The sender streams {}, which this receiver cannot decode.",
                            s.codec
                        ));
                    }
                }
                ReceiverAction::SenderHealth(p) => self.shared.link.lock().unwrap().health = p,
                ReceiverAction::Close(why) => self.disconnect(&format!("{why:?}")),
                ReceiverAction::Warn(m) => {
                    if self.warned < WARNINGS {
                        self.warned += 1;
                        log::info!("{m}");
                    }
                }
            }
        }
        // No IDR made it after the drop.
        if dropped && self.gap {
            self.want_idr();
        }
    }

    /// Queues a frame for the decoder; returns whether it was dropped instead.
    fn video(&mut self, v: VideoOut) -> bool {
        if self.halted {
            return false;
        }
        if (self.gap && !v.is_idr) || self.shared.queued.load(Ordering::Acquire) >= QUEUE {
            self.drops += 1;
            // A new loss from the first drop on, also for an IDR that still fits in this read:
            // ask again unless a picture of it shows up, even when that IDR needs no request.
            if !std::mem::replace(&mut self.gap, true) {
                self.epoch += 1;
                self.deadline = Some(Instant::now() + RETRY_EVERY);
            }
            return true;
        }
        // A decoder may still hold pictures from before the gap ([ProcessInput]); one of them
        // would pass for the IDR's and end the recovery with an old picture.
        //
        // [ProcessInput]: https://learn.microsoft.com/en-us/windows/win32/api/mftransform/nf-mftransform-imftransform-processinput
        self.reset |= std::mem::take(&mut self.gap);
        if let Some(d) = &mut self.deadline {
            *d = Instant::now() + RETRY_EVERY;
        }
        let net_ms = v.sent_local_ms.map(|s| now_ms() - s);
        self.shared.queued.fetch_add(1, Ordering::AcqRel);
        let f = Frame {
            generation: self.generation,
            annexb: v.annexb,
            is_idr: v.is_idr,
            epoch: self.epoch,
            reset: std::mem::take(&mut self.reset),
            cap: v.captured_local_ms,
            net_ms,
        };
        if self.work.send(Work::Frame(f)).is_err() {
            self.shared.queued.fetch_sub(1, Ordering::AcqRel);
        }
        false
    }

    /// No more video, input or keyframe requests for the live connection, which stays up (the
    /// sender learns what to update, §6.2); the render thread shows `why` instead, and contacts
    /// in progress end. The next connection starts afresh.
    fn halt(&mut self, why: String) {
        if self.conn.is_none() || std::mem::replace(&mut self.halted, true) {
            return;
        }
        log::error!("no video for this sender: {why}");
        self.deadline = None;
        self.post(Work::Halt(self.generation, why));
        let bye = self.release();
        self.write(&bye);
    }

    /// No decoder path works for this sender's stream: it hears `closing` (§6.1) rather than
    /// streaming into a receiver that cannot show it, and the idle screen keeps saying why until
    /// the next sender.
    async fn fail(&mut self, why: String) {
        log::error!("no video for this sender: {why}");
        if let Some(s) = self.goodbye(ControlMessage::Closing, "video failed").await {
            tokio::spawn(hang_up(s));
        }
        self.post(Work::Halt(self.generation, why));
    }

    /// The wire bytes that end every contact the live sender was told began, at its last
    /// position: best effort for a connection about to go or to stop taking input.
    fn release(&mut self) -> Vec<u8> {
        self.stroke = None;
        let mut bytes = Vec::new();
        for m in self.held.release() {
            if let ReceiverAction::Send(b) = self.sess.control(&m) {
                bytes.extend(b);
            }
        }
        bytes
    }

    /// The decoder starts over (new connection, new parameter sets, §5.2): what it shows next
    /// is a new epoch, and a decoder that holds the IDR back on a quiet screen is asked again.
    fn reset_decoder(&mut self) {
        self.reset = true;
        self.epoch += 1;
        if !self.halted {
            self.deadline = Some(Instant::now() + PICTURE_WITHIN);
        }
    }

    /// The picture is lost: the session asks for an IDR, paced by its limiter, and the deadline
    /// asks again while none arrives (the limiter may have swallowed this one, or its IDR may be
    /// dropped too) and no picture of this epoch is up.
    fn lost(&mut self) {
        self.epoch += 1;
        self.want_idr();
    }

    /// Asks for an IDR for the current loss; a halted connection is asked for nothing.
    fn want_idr(&mut self) {
        if self.halted {
            return;
        }
        self.deadline = Some(Instant::now() + RETRY_EVERY);
        for a in self.sess.handle(self.now(), ReceiverEvent::DecodeLost) {
            if let ReceiverAction::Send(b) = a {
                self.write(&b);
            }
        }
    }

    /// Wakes the render thread to redraw the cursor; at most one wake-up is ever queued.
    fn wake(&self) {
        let c = &self.shared.cursor;
        if !c.woken.swap(true, Ordering::AcqRel) && self.work.send(Work::Cursor).is_err() {
            c.woken.store(false, Ordering::Release);
        }
    }

    /// One datagram on the cursor port (§6.3), accepted only from the live sender's host.
    fn datagram(&mut self, payload: &[u8], from: SocketAddr) {
        let Some(c) = self.conn.as_ref().filter(|c| c.udp) else {
            return;
        };
        // UDP needs `s`, unlike the TCP mirror; the session would take one without.
        if c.peer.ip().to_canonical() != from.ip().to_canonical()
            || cursor::datagram(payload).is_none()
        {
            return;
        }
        let mut h = DefaultHasher::new();
        from.hash(&mut h);
        let flow = h.finish();
        if !self.flows.admit(flow) {
            return;
        }
        let a = self
            .sess
            .handle(self.now(), ReceiverEvent::CursorDatagram { flow, payload });
        self.apply(a);
    }

    fn tick(&mut self) {
        if self.out.since.is_some_and(|t| t.elapsed() >= WRITE_WITHIN) {
            self.disconnect("sender stopped reading");
        }
        let silent = |n: &Newcomer| n.since.elapsed() >= NEWCOMER_PROVES_WITHIN;
        for n in self.parked.iter().filter(|n| silent(n)) {
            log::debug!("newcomer {} stayed silent; dropped", n.peer);
        }
        self.parked.retain(|n| !silent(n));
        if self.relisten.is_some_and(|t| Instant::now() >= t) {
            self.listen();
        }
        let now = self.now();
        let mut a = self.sess.handle(now, ReceiverEvent::Tick);
        if self.conn.is_some() && self.deadline.is_some_and(|d| Instant::now() >= d) {
            self.deadline = Some(Instant::now() + RETRY_EVERY);
            a.extend(self.sess.handle(now, ReceiverEvent::DecodeLost));
        }
        if self.conn.is_some() {
            let mut l = self.shared.link.lock().unwrap();
            l.rtt = self.sess.clock().best_rtt_ms();
            l.kf = self.sess.counters.kf_requests;
            l.skipped = self.sess.counters.dropped_awaiting_idr;
            l.drops = self.drops;
        }
        self.apply(a);
    }

    async fn command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Input(generation, msg, at) => {
                if self.conn.is_none() || self.halted || generation != self.generation {
                    return;
                }
                let t = self.sess.clock().to_sender(at);
                let now = self.sess.sender_accepts_pencil();
                let pencil = match &*msg {
                    ControlMessage::Pencil(p) => match p.phase {
                        PencilPhase::Down => *self.stroke.insert(now),
                        PencilPhase::Move => self.stroke.unwrap_or(now),
                        PencilPhase::Up => self.stroke.take().unwrap_or(now),
                        PencilPhase::Hover => now,
                    },
                    _ => now,
                };
                if let Some(m) = net::for_sender(*msg, pencil, t) {
                    self.send(&m);
                    self.held.sent(&m);
                }
            }
            Cmd::PenCancel(generation, at) => {
                if self.conn.is_some() && !self.halted && generation == self.generation {
                    self.pen_cancelled(at);
                }
            }
            Cmd::Rehello => self.rehello("display or decoder changed"),
            Cmd::Lock(true) => self.lock().await,
            Cmd::Lock(false) => self.unlock(),
            Cmd::DecodeLost(generation) => {
                if self.conn.is_some() && !self.halted && generation == self.generation {
                    self.lost();
                }
            }
            Cmd::Presented(generation, epoch) => {
                if generation == self.generation && epoch == self.epoch {
                    self.deadline = None;
                }
            }
            Cmd::Stats(generation, mut s) => {
                if self.conn.is_none() || generation != self.generation {
                    return;
                }
                // As the Linux receiver: there is no cable path, and loopback is only a test.
                s.transport = "wifi";
                s.rtt = self.sess.clock().best_rtt_ms();
                s.offset_known = self.sess.clock().offset_ms().is_some();
                s.kf = self.sess.counters.kf_requests;
                s.drops = self.drops;
                self.send(&s.message());
            }
            Cmd::Halt(generation, why) => {
                if self.conn.is_some() && generation == self.generation {
                    self.fail(why).await;
                }
            }
            // Handled by the loop, which stops after them.
            Cmd::Quit(_) | Cmd::Down(_) => {}
        }
    }

    /// `pencil` has no cancelled phase: a stroke sent as `pencil` is lifted, and one sent as
    /// `touch` (a sender below pv 3) is cancelled, so it does not end in a click.
    fn pen_cancelled(&mut self, at: f64) {
        let m = match self.stroke.take() {
            Some(true) => self.held.pencil.clone().map(|p| {
                ControlMessage::Pencil(Pencil {
                    phase: PencilPhase::Up,
                    pressure: 0.0,
                    ..p
                })
            }),
            Some(false) => self.held.touch.map(|(x, y)| {
                ControlMessage::Touch(Touch {
                    phase: TouchPhase::Cancelled,
                    x,
                    y,
                    t: None,
                })
            }),
            None => None,
        };
        let t = self.sess.clock().to_sender(at);
        if let Some(m) = m.and_then(|m| net::for_sender(m, true, t)) {
            self.send(&m);
            self.held.sent(&m);
        }
    }

    fn rehello(&mut self, why: &str) {
        let hello = self.hello();
        if self.conn.is_some() {
            log::info!("{why}: re-sending hello");
        }
        let a = self.sess.update_hello(hello);
        self.apply(a);
    }

    /// Ends the contacts in progress, then sends `sleeping` or `closing` (§6.1), all within one
    /// short deadline after what the sender was still to read, and ends the live connection;
    /// returns its socket for [`hang_up`].
    async fn goodbye(&mut self, msg: ControlMessage, why: &str) -> Option<TcpStream> {
        self.conn.as_ref()?;
        let mut bytes = std::mem::take(&mut self.out).bytes;
        bytes.extend(self.release());
        if let ReceiverAction::Send(b) = self.sess.control(&msg) {
            bytes.extend(b);
        }
        let c = self.conn.as_mut()?;
        log::info!("{why}: saying {} to {}", msg.kind(), c.peer);
        let _ = timeout(GOODBYE_WITHIN, c.stream.write_all(&bytes)).await;
        self.end(why)
    }

    /// Stopping (quit, or video gone for good): Bonjour withdrawn and no more accepts first, then
    /// `closing`, delivered before the connection goes.
    async fn quit(&mut self, why: &str) {
        self.stop_listening();
        if let Some(s) = self.goodbye(ControlMessage::Closing, why).await {
            hang_up(s).await;
        }
    }
}

/// Closes after a goodbye without losing it. Dropping a socket with unread video in it sends RST,
/// and a sender that writes a frame before reading the goodbye then fails on that write and never
/// sees it. Half-close instead and drain until the sender hangs up, for a bounded time (as the
/// Linux receiver does).
async fn hang_up(mut s: TcpStream) {
    let _ = s.shutdown().await;
    let mut buf = vec![0u8; 64 * 1024];
    let _ = timeout(HANG_UP_WITHIN, async {
        while matches!(s.read(&mut buf).await, Ok(n) if n > 0) {}
    })
    .await;
}

/// What the live sender has yet to read, in order. The loop writes as much as the socket takes,
/// so nothing waits for a slow reader: commands, a lock or a quit are handled at once, and a
/// goodbye only has the rest of this to send first. A move none of which is written yet gives
/// way to the next move of its kind, so input cannot pile up while the sender reads slowly; the
/// contact's other phases keep their order.
#[derive(Default)]
struct Out {
    bytes: Vec<u8>,
    /// Where the last message starts and its kind, while it is a move none of which is written.
    last_move: Option<(usize, Discriminant<ControlMessage>)>,
    /// Since when the sender took nothing, while something waits.
    since: Option<Instant>,
}

impl Out {
    /// Queues one wire frame; `moves` is its kind if it is a move.
    fn push(&mut self, frame: &[u8], moves: Option<Discriminant<ControlMessage>>) {
        if frame.is_empty() {
            return;
        }
        let at = match (self.last_move, moves) {
            (Some((at, last)), Some(kind)) if last == kind => at,
            _ => self.bytes.len(),
        };
        self.bytes.truncate(at);
        self.bytes.extend_from_slice(frame);
        self.last_move = moves.map(|kind| (at, kind));
        self.since.get_or_insert_with(Instant::now);
    }

    /// The socket took the first `n` bytes.
    fn wrote(&mut self, n: usize) {
        self.bytes.drain(..n);
        // A move already partly written stays.
        self.last_move = self
            .last_move
            .and_then(|(at, kind)| Some((at.checked_sub(n)?, kind)));
        self.since = (!self.bytes.is_empty()).then(Instant::now);
    }
}

/// UDP flows (source address hashes) seen on the cursor port (§6.3). The session follows the
/// newest flow; a superseded one stays retired here, so a late datagram from it can neither take
/// the channel back nor earn the next sender a `cursorAck`. That holds for a connection's first
/// flow too: the wire carries no session token, so a retired tuple used again cannot be told
/// from the old sender's straggler. Such a sender keeps its cursor on the TCP mirror, which it
/// sends until acknowledged; the Mac and Linux senders open a new socket per connection anyway.
#[derive(Default)]
struct Flows {
    current: Option<u64>,
    retired: Vec<u64>,
}

impl Flows {
    fn admit(&mut self, flow: u64) -> bool {
        if self.current == Some(flow) {
            return true;
        }
        if self.retired.contains(&flow) {
            return false;
        }
        self.retire();
        self.current = Some(flow);
        true
    }

    fn new_connection(&mut self) {
        self.retire();
    }

    fn retire(&mut self) {
        if let Some(c) = self.current.take() {
            if self.retired.len() == RETIRED_FLOWS {
                self.retired.remove(0);
            }
            self.retired.push(c);
        }
    }
}

/// Contacts the live sender was told began and has not yet seen end (§6.1), as sent (after the
/// pencil to touch fallback), so a connection that goes or stops taking input can be told they
/// ended instead of keeping a button or a stroke down.
#[derive(Default)]
struct Held {
    touch: Option<(f64, f64)>,
    pencil: Option<Pencil>,
    near: Option<(f64, f64)>,
}

impl Held {
    /// Follows `m`, which reached the socket.
    fn sent(&mut self, m: &ControlMessage) {
        match m {
            ControlMessage::Touch(t) => {
                self.touch =
                    matches!(t.phase, TouchPhase::Began | TouchPhase::Moved).then_some((t.x, t.y));
            }
            ControlMessage::Pencil(p) => match p.phase {
                PencilPhase::Down | PencilPhase::Move => self.pencil = Some(p.clone()),
                PencilPhase::Up => self.pencil = None,
                PencilPhase::Hover => {}
            },
            ControlMessage::Proximity(p) => self.near = p.entering.then_some((p.x, p.y)),
            _ => {}
        }
    }

    /// What ends them all where they were last: the touch cancelled (not ended, so it is no
    /// click), the pen lifted (`pencil` has no cancel), the pen out of range.
    fn release(&mut self) -> Vec<ControlMessage> {
        let mut out = Vec::new();
        if let Some((x, y)) = self.touch.take() {
            out.push(ControlMessage::Touch(Touch {
                phase: TouchPhase::Cancelled,
                x,
                y,
                t: None,
            }));
        }
        if let Some(p) = self.pencil.take() {
            out.push(ControlMessage::Pencil(Pencil {
                phase: PencilPhase::Up,
                pressure: 0.0,
                t: None,
                ..p
            }));
        }
        if let Some((x, y)) = self.near.take() {
            out.push(ControlMessage::Proximity(Proximity {
                entering: false,
                x,
                y,
            }));
        }
        out
    }
}

/// What to tell the user for `updateRequired` (§6.2). The sender's own words are used only when
/// they are meant for Windows: today's Mac sends App Store directions to every receiver that is
/// not a Mac (COMPATIBILITY.md).
fn update_text(u: &UpdateRequired) -> String {
    if u.target != "windows" || u.message.is_empty() {
        return "This sender needs a newer od-receiver. Update the OpenDisplay receiver for Windows, then reconnect.".into();
    }
    match u.store.as_str() {
        "" => u.message.clone(),
        store => format!("{}\n\n{store}", u.message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A move none of which is written gives way to the next one of its kind; anything else,
    /// and a move partly written, keeps its place.
    #[test]
    fn moves_give_way_and_the_rest_keeps_its_order() {
        let touch = Some(discriminant(&ControlMessage::Touch(Touch {
            phase: TouchPhase::Moved,
            x: 0.0,
            y: 0.0,
            t: None,
        })));
        let pen = Some(discriminant(&ControlMessage::Kf));
        let mut out = Out::default();
        out.push(b"down", None);
        out.push(b"m1", touch);
        out.push(b"m2", touch);
        assert_eq!(out.bytes, b"downm2");
        out.push(b"p1", pen);
        out.push(b"m3", touch);
        assert_eq!(out.bytes, b"downm2p1m3", "another kind in between");
        out.wrote(9);
        out.push(b"m4", touch);
        assert_eq!(out.bytes, b"3m4", "partly written: kept");
        out.push(b"m5", touch);
        out.push(b"up", None);
        out.push(b"m6", touch);
        assert_eq!(out.bytes, b"3m5upm6");
        out.wrote(7);
        assert!(out.bytes.is_empty() && out.since.is_none());
    }
}
