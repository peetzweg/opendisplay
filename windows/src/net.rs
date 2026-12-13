//! TCP session handling (PROTOCOL.md §1, §6, §8.2) and Bonjour advertisement (§2.1).

use opendisplay_proto::control::{
    ControlMessage, Hello, Panel, Pencil, PencilPhase, Ping, Touch, TouchPhase,
};
use opendisplay_proto::{Channel, Deframer, SERVICE_TYPE, classify, encode_frame, version};
use opendisplay_session::clock::ClockSync;
use socket2::{Domain, Socket, Type};
use std::collections::HashSet;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Drop the sender after this long without any bytes (§8.2).
pub const LIVENESS: Duration = Duration::from_secs(5);
const PING_EVERY: Duration = Duration::from_secs(2);
/// Distinct ignored control types logged per connection; more are dropped silently.
const LOGGED_TYPES: usize = 32;

/// Milliseconds since the Unix epoch on this machine's clock, as `t`, `mt`, `cap` and `snd` use it.
pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.0
}

/// The `hello` this receiver sends (§6.1): the panel in its current orientation and the
/// encode limit in that orientation too (§6.5, §6.7). `cursor_port` 0 means no UDP channel.
pub fn hello(
    id: &str,
    (width, height, scale): (u32, u32, f64),
    refresh_hz: u32,
    max_encode: (u32, u32),
    cursor_port: u16,
) -> Hello {
    let max = if height > width {
        (max_encode.1, max_encode.0)
    } else {
        max_encode
    };
    Hello {
        // Deprecated in favor of `panel`; still sent for older senders (physical pixels).
        pixels_wide: width,
        pixels_high: height,
        scale,
        panel: Some(Panel {
            pixels_wide: Some(width),
            pixels_high: Some(height),
            scale: Some(scale),
            ..Default::default()
        }),
        device: Some("Windows".into()),
        id: Some(id.into()),
        pv: Some(version::PV),
        display_max_frame_rate: Some(refresh_hz),
        max_encode_wide: Some(max.0),
        max_encode_high: Some(max.1),
        cursor_port: (cursor_port != 0).then_some(cursor_port.into()),
        ..Default::default()
    }
}

/// What the app does with a session's traffic. Called on the network thread, so it must not block.
pub trait Handler: Send + Sync + 'static {
    /// A new sender is connected (hello already sent); reset decoder state. No frame of it has been delivered yet.
    fn connected(&self, session: &Arc<Session>);
    fn video(&self, session: &Session, payload: &[u8]);
    /// Every parsed sender-to-receiver message except unknown types.
    fn control(&self, session: &Session, msg: &ControlMessage);
}

/// One sender connection. Send from any thread.
pub struct Session {
    pub peer: SocketAddr,
    writer: Mutex<TcpStream>,
    ctl: TcpStream,
    closed: AtomicBool,
    pub clock: Mutex<ClockSync>,
    /// Counters from the sender's last `ping` (§6.2), for the overlay.
    pub health: Mutex<Ping>,
    /// Sender pv from `welcome`; 1 until one arrives (§6.2: no welcome means pv 1).
    sender_pv: AtomicU32,
}

impl Session {
    pub fn send(&self, msg: &ControlMessage) -> io::Result<()> {
        let payload = msg
            .to_payload()
            .map_err(|e| io::Error::new(ErrorKind::InvalidInput, e))?;
        let r = self
            .writer
            .lock()
            .unwrap()
            .write_all(&encode_frame(&payload));
        if r.is_err() {
            self.close();
        }
        r
    }

    pub fn close(&self) {
        if !self.closed.swap(true, Ordering::AcqRel) {
            let _ = self.ctl.shutdown(Shutdown::Both);
        }
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    pub fn sender_pv(&self) -> u32 {
        self.sender_pv.load(Ordering::Relaxed)
    }

    /// Sends user input captured at `at` (our clock, ms). Stamps `t` in the sender's clock
    /// (§8.1) and degrades the stylus to `touch` for senders below pv 3 (§6.1).
    pub fn send_input(&self, msg: ControlMessage, at: f64) -> io::Result<()> {
        let mut msg = if version::sender_accepts_pencil(self.sender_pv()) {
            msg
        } else {
            match msg {
                ControlMessage::Pencil(p) => {
                    let phase = match p.phase {
                        PencilPhase::Down => TouchPhase::Began,
                        PencilPhase::Move => TouchPhase::Moved,
                        PencilPhase::Up => TouchPhase::Ended,
                        PencilPhase::Hover => return Ok(()),
                    };
                    ControlMessage::Touch(Touch {
                        phase,
                        x: p.x,
                        y: p.y,
                        t: None,
                    })
                }
                ControlMessage::Proximity(_) => return Ok(()),
                m => m,
            }
        };
        if let ControlMessage::Touch(Touch { t, .. }) | ControlMessage::Pencil(Pencil { t, .. }) =
            &mut msg
        {
            *t = self.clock.lock().unwrap().to_sender(at);
        }
        self.send(&msg)
    }

    fn handle(&self, msg: &ControlMessage) {
        match msg {
            ControlMessage::Pong(p) => {
                self.clock.lock().unwrap().add_sample(p.t, p.mt, now_ms());
            }
            ControlMessage::Ping(h) => *self.health.lock().unwrap() = h.clone(),
            ControlMessage::Welcome(w) => {
                self.sender_pv.store(w.pv, Ordering::Relaxed);
                log::info!("welcome: sender pv {}, min {}", w.pv, w.min);
            }
            ControlMessage::UpdateRequired(u) => log::error!(
                "sender requires an update of this receiver: {} {}",
                u.message,
                u.store
            ),
            _ => {}
        }
    }
}

/// Dual-stack listener, so senders reach us on whichever address Bonjour resolved.
pub fn listen(port: u16) -> io::Result<TcpListener> {
    let sock = Socket::new(Domain::IPV6, Type::STREAM, None)?;
    sock.set_only_v6(false)?;
    sock.bind(&SocketAddr::from(([0u16; 8], port)).into())?;
    sock.listen(8)?;
    Ok(sock.into())
}

/// Dual-stack UDP socket for the cursor side channel (§6.3).
pub fn bind_udp(port: u16) -> io::Result<UdpSocket> {
    let sock = Socket::new(Domain::IPV6, Type::DGRAM, None)?;
    sock.set_only_v6(false)?;
    sock.bind(&SocketAddr::from(([0u16; 8], port)).into())?;
    Ok(sock.into())
}

/// Accepts senders forever. A new connection replaces the current one (§1).
/// Ambiguity: §6.4 mentions the official receiver waiting for a newcomer's first bytes; §1's MUST adopt wins here.
pub fn serve(
    listener: TcpListener,
    hello: impl Fn() -> Hello,
    handler: Arc<dyn Handler>,
) -> io::Result<()> {
    let mut current: Option<(Arc<Session>, JoinHandle<()>)> = None;
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(s) => s,
            Err(e) => {
                log::warn!("accept failed: {e}");
                continue;
            }
        };
        if let Some((old, reader)) = current.take() {
            old.close();
            let _ = reader.join();
        }
        match start(stream, &hello, &handler) {
            Ok(c) => current = Some(c),
            Err(e) => log::warn!("session setup failed: {e}"),
        }
    }
    Ok(())
}

fn start(
    stream: TcpStream,
    hello: &impl Fn() -> Hello,
    handler: &Arc<dyn Handler>,
) -> io::Result<(Arc<Session>, JoinHandle<()>)> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(LIVENESS))?;
    stream.set_write_timeout(Some(LIVENESS))?;
    let s = Arc::new(Session {
        peer: stream.peer_addr()?,
        writer: Mutex::new(stream.try_clone()?),
        ctl: stream.try_clone()?,
        closed: AtomicBool::new(false),
        clock: Mutex::default(),
        health: Mutex::default(),
        sender_pv: AtomicU32::new(version::IMPLICIT_PV),
    });
    s.send(&ControlMessage::Hello(hello()))?; // hello first, always (§6.1)
    log::info!("sender connected from {}", s.peer);
    handler.connected(&s);

    let ping = s.clone();
    thread::Builder::new().name("ping".into()).spawn(move || {
        let ping_now = || {
            ControlMessage::Ping(Ping {
                t: Some(now_ms()),
                ..Default::default()
            })
        };
        while !ping.is_closed() && ping.send(&ping_now()).is_ok() {
            thread::sleep(PING_EVERY);
        }
    })?;

    let (rs, h) = (s.clone(), handler.clone());
    let reader = thread::Builder::new()
        .name("net-rx".into())
        .spawn(move || {
            let why = match read_loop(stream, &rs, &*h) {
                Ok(()) => "closed by sender".into(),
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                    "no bytes for 5 s".into()
                }
                Err(e) => e.to_string(),
            };
            if !rs.is_closed() {
                log::info!("sender {} disconnected: {why}", rs.peer);
            }
            rs.close();
        })?;
    Ok((s, reader))
}

/// Hot path: no logging per video frame. Unknown and malformed control messages are ignored
/// (§6), each distinct kind logged once.
fn read_loop(mut stream: TcpStream, s: &Session, h: &dyn Handler) -> io::Result<()> {
    let mut frames = Deframer::for_receiver();
    let mut buf = vec![0; 256 * 1024];
    let mut logged = HashSet::new();
    let mut ignore = |what: String| {
        if logged.len() < LOGGED_TYPES && logged.insert(what.clone()) {
            log::info!("ignoring control message: {what}");
        }
    };
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        frames.push(&buf[..n]);
        while let Some(p) = frames
            .next_frame()
            .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?
        {
            if classify(&p) == Channel::Video {
                h.video(s, &p);
                continue;
            }
            match ControlMessage::parse(&p) {
                Ok(ControlMessage::Unknown { kind, .. }) => {
                    ignore(format!("unknown type {kind:?}"))
                }
                Ok(m) => {
                    s.handle(&m);
                    h.control(s, &m);
                }
                Err(e) => ignore(e.to_string()),
            }
        }
    }
}

/// Registers `_opensidecar._tcp` with TXT `id` and `pv` (§2.1). Keep the daemon alive to stay advertised.
pub fn advertise(
    name: &str,
    id: &str,
    port: u16,
) -> Result<mdns_sd::ServiceDaemon, mdns_sd::Error> {
    let daemon = mdns_sd::ServiceDaemon::new()?;
    // A sender resolving our ::1 would dial its own loopback.
    daemon.disable_interface(vec![
        mdns_sd::IfKind::LoopbackV4,
        mdns_sd::IfKind::LoopbackV6,
    ])?;
    let host = format!(
        "{}.local.",
        std::env::var("COMPUTERNAME")
            .unwrap_or_else(|_| "od-receiver".into())
            .to_lowercase()
    );
    let pv = version::PV.to_string();
    let info = mdns_sd::ServiceInfo::new(
        &format!("{SERVICE_TYPE}.local."),
        name,
        &host,
        "",
        port,
        &[("id", id), ("pv", pv.as_str())][..],
    )?
    .enable_addr_auto();
    daemon.register(info)?;
    Ok(daemon)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn hello_wire_shape() {
        let h = hello("abc", (2560, 1440, 1.5), 144, (4096, 2304), 9001);
        let payload = ControlMessage::Hello(h.clone()).to_payload().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&payload).unwrap(),
            json!({"type":"hello","pixelsWide":2560,"pixelsHigh":1440,"scale":1.5,
                   "panel":{"pixelsWide":2560,"pixelsHigh":1440,"scale":1.5},
                   "device":"Windows","id":"abc","pv":3,"displayMaxFrameRate":144,
                   "maxEncodeWide":4096,"maxEncodeHigh":2304,"cursorPort":9001})
        );
        // What a sender's parser makes of it (§6.7).
        let ControlMessage::Hello(parsed) = ControlMessage::parse(&payload).unwrap() else {
            panic!("not a hello");
        };
        assert_eq!(parsed, h);
        assert!(parsed.panel_facts().is_some());
    }

    #[test]
    fn hello_in_portrait_without_cursor_port() {
        let h = hello("abc", (1440, 2560, 1.0), 60, (4096, 2304), 0);
        assert_eq!(
            (h.max_encode_wide, h.max_encode_high),
            (Some(2304), Some(4096))
        );
        assert_eq!(h.cursor_port, None);
    }
}
