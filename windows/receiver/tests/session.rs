//! Drives the real session owner over loopback: hello first, ping cadence, pong -> clock offset
//! for input, video/control/cursor routing, keyframe pacing, the decoder queue, newcomers that
//! must prove themselves before replacing a live sender (§1), liveness,
//! oversize frames, the UDP cursor channel, and the mixed-version rules (no welcome means pv 1,
//! stylus degrades to touch below pv 3).

use od_windows_receiver::owner::{self, Cmd, Config, Hooks, Shared, Work};
use od_windows_receiver::{cursor::Cursor, net};
use opendisplay_proto::control::{
    ControlMessage, Pencil, PencilPhase, Proximity, Touch, TouchPhase,
};
use opendisplay_proto::video::{AccessUnit, access_units};
use opendisplay_proto::{Deframer, encode_frame};
use serde_json::{Value, json};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, UdpSocket};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

/// The real stream the Linux receiver tests use: IDR with SPS/PPS first, then P-frames.
fn clip() -> &'static [AccessUnit] {
    static CLIP: OnceLock<Vec<AccessUnit>> = OnceLock::new();
    CLIP.get_or_init(|| {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../linux/testdata/clip-320x180-30.h264"
        );
        access_units(&std::fs::read(path).unwrap())
    })
}

fn idr() -> &'static [u8] {
    let au = &clip()[0];
    assert!(au.is_idr);
    &au.annexb
}

fn p_frame(i: usize) -> &'static [u8] {
    let au = &clip()[1 + i];
    assert!(!au.is_idr);
    &au.annexb
}

/// A receiver under test, with the render thread's end of the hand-off.
struct Rx {
    port: u16,
    cmd: UnboundedSender<Cmd>,
    shared: Arc<Shared>,
    work: mpsc::Receiver<Work>,
    alerts: Arc<Mutex<Vec<String>>>,
    /// Bonjour calls, in order: advertise (true), withdraw (false).
    adverts: Arc<Mutex<Vec<bool>>>,
    owner: Option<owner::Owner>,
}

fn start(cursor_udp: bool) -> Rx {
    start_with(cursor_udp, false)
}

fn start_with(cursor_udp: bool, locked: bool) -> Rx {
    let shared = Arc::new(Shared::default());
    let (cmd, cmds) = owner::channel();
    let (work_tx, work) = mpsc::channel();
    let alerts = Arc::new(Mutex::new(Vec::new()));
    let adverts = Arc::new(Mutex::new(Vec::new()));
    let (a, b) = (alerts.clone(), adverts.clone());
    let hooks = Hooks {
        hello: Box::new(|| net::hello("test-id", (2560, 1440, 1.5), 144, (4096, 2304), 0)),
        alert: Box::new(move |t| a.lock().unwrap().push(t)),
        advertise: Box::new(move |on| b.lock().unwrap().push(on)),
    };
    let cfg = Config {
        port: 0,
        cursor_udp,
        locked,
    };
    let o = owner::spawn(cfg, hooks, cmds, shared.clone(), work_tx).unwrap();
    Rx {
        port: o.addr.port(),
        cmd,
        shared,
        work,
        alerts,
        adverts,
        owner: Some(o),
    }
}

impl Rx {
    /// The next work item other than a cursor wake-up, acting as the render thread.
    fn next(&self) -> Work {
        loop {
            match self.work.recv_timeout(Duration::from_secs(3)) {
                Ok(Work::Cursor) => self.shared.cursor.woken.store(false, Ordering::Release),
                Ok(w) => {
                    if let Work::Frame(_) = w {
                        self.shared.queued.fetch_sub(1, Ordering::AcqRel);
                    }
                    return w;
                }
                Err(e) => panic!("no work: {e:?}"),
            }
        }
    }

    /// Frames taken until nothing arrives for `quiet`.
    fn frames(&self, quiet: Duration) -> Vec<owner::Frame> {
        let mut got = Vec::new();
        loop {
            match self.work.recv_timeout(quiet) {
                Ok(Work::Frame(f)) => {
                    self.shared.queued.fetch_sub(1, Ordering::AcqRel);
                    got.push(f);
                }
                Ok(Work::Cursor) => self.shared.cursor.woken.store(false, Ordering::Release),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return got,
                Err(e) => panic!("{e:?}"),
            }
        }
    }

    /// Input against the live generation, as the window sends it once a picture is up.
    fn input(&self, m: ControlMessage) {
        let g = self.shared.generation();
        self.cmd
            .send(Cmd::Input(g, Box::new(m), net::now_ms()))
            .unwrap();
    }

    /// `f`'s picture is on screen, as the render thread reports it.
    fn presented(&self, f: &owner::Frame) {
        self.cmd
            .send(Cmd::Presented(f.generation, f.epoch))
            .unwrap();
    }

    fn adverts(&self) -> Vec<bool> {
        self.adverts.lock().unwrap().clone()
    }

    /// Quits and waits for the owner to finish.
    fn quit(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.cmd.send(Cmd::Quit(Some(tx))).unwrap();
        rx.recv_timeout(Duration::from_secs(3)).expect("quit done");
        self.owner.take().unwrap().join();
    }
}

struct Client {
    s: TcpStream,
    frames: Deframer,
}

impl Client {
    fn connect(port: u16) -> Self {
        Self::connect_to(&format!("127.0.0.1:{port}"))
    }
    fn connect_to(addr: &str) -> Self {
        let s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Self {
            s,
            frames: Deframer::for_sender(),
        }
    }
    /// Next message, or None on EOF/reset.
    fn recv(&mut self) -> Option<Value> {
        let mut buf = [0; 4096];
        loop {
            if let Some(p) = self.frames.next_frame().unwrap() {
                return Some(serde_json::from_slice(&p).unwrap());
            }
            match self.s.read(&mut buf) {
                Ok(0) => return None,
                Ok(n) => self.frames.push(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::TimedOut || e.kind() == ErrorKind::WouldBlock => {
                    panic!("client read timed out")
                }
                Err(_) => return None,
            }
        }
    }
    /// Next message other than a `ping` or `kf` (the receiver asks for one while no picture is up).
    fn recv_input(&mut self) -> Value {
        loop {
            let m = self.recv().unwrap();
            if m["type"] != "ping" && m["type"] != "kf" {
                return m;
            }
        }
    }
    /// Next message other than a `ping`.
    fn recv_any(&mut self) -> Value {
        loop {
            let m = self.recv().unwrap();
            if m["type"] != "ping" {
                return m;
            }
        }
    }
    fn send_raw(&mut self, payload: &[u8]) {
        self.s.write_all(&encode_frame(payload)).unwrap();
    }
    fn send(&mut self, v: Value) {
        self.send_raw(v.to_string().as_bytes());
    }
    fn video(&mut self, annexb: &[u8]) {
        self.send_raw(annexb);
    }
    /// Reads until EOF, returning how long it took.
    fn wait_closed(&mut self) -> Duration {
        let t = Instant::now();
        while self.recv().is_some() {}
        t.elapsed()
    }
    /// Message types received within `d`.
    fn types_for(&mut self, d: Duration) -> Vec<(String, Duration)> {
        let t = Instant::now();
        let mut got = Vec::new();
        while t.elapsed() < d {
            self.s
                .set_read_timeout(Some(
                    d.saturating_sub(t.elapsed()).max(Duration::from_millis(1)),
                ))
                .unwrap();
            let mut buf = [0; 4096];
            loop {
                if let Some(p) = self.frames.next_frame().unwrap() {
                    let v: Value = serde_json::from_slice(&p).unwrap();
                    got.push((v["type"].as_str().unwrap().to_owned(), t.elapsed()));
                    continue;
                }
                break;
            }
            match self.s.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => self.frames.push(&buf[..n]),
                Err(_) => {}
            }
        }
        self.s
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        got
    }
}

fn wait_for(mut cond: impl FnMut() -> bool) {
    let t = Instant::now();
    while !cond() {
        assert!(
            t.elapsed() < Duration::from_secs(3),
            "condition not met in 3 s"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn touch() -> ControlMessage {
    ControlMessage::Touch(Touch {
        phase: TouchPhase::Began,
        x: 0.5,
        y: 0.5,
        t: None,
    })
}

#[test]
fn hello_first_then_ping_and_input_in_the_sender_clock() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    let hello = c.recv().unwrap();
    assert_eq!(hello["type"], "hello");
    assert_eq!(hello["id"], "test-id");
    assert_eq!(hello["pv"], 3);
    assert_eq!(hello["panel"]["pixelsWide"], 2560);
    assert!(hello.get("cursorPort").is_none(), "no UDP socket");

    let t0 = Instant::now();
    let ping = loop {
        let m = c.recv().unwrap();
        if m["type"] == "ping" {
            break m;
        }
        assert_eq!(m["type"], "kf", "nothing else before the first ping");
    };
    assert!(
        t0.elapsed() < Duration::from_millis(1300),
        "first ping after ~1 s"
    );
    // Pretend the sender clock is 1000 ms ahead.
    let t = ping["t"].as_f64().unwrap();
    c.send(json!({"type": "pong", "t": t, "mt": net::now_ms() + 1000.0}));
    wait_for(|| rx.shared.link().rtt.is_some());

    // `t` is stamped for the moment of the event, in the sender's clock (§6.1, §8.1).
    let at = net::now_ms() - 40.0;
    let g = rx.shared.generation();
    rx.cmd.send(Cmd::Input(g, Box::new(touch()), at)).unwrap();
    let m = c.recv_input();
    assert_eq!(
        (&m["type"], &m["phase"]),
        (&json!("touch"), &json!("began"))
    );
    let off = m["t"].as_f64().unwrap() - at;
    assert!((off - 1000.0).abs() < 50.0, "offset {off}");

    // Pings keep coming roughly every 2 s.
    let t0 = Instant::now();
    while c.recv().unwrap()["type"] != "ping" {}
    let gap = t0.elapsed();
    assert!(
        gap > Duration::from_millis(1500) && gap < Duration::from_millis(2600),
        "{gap:?}"
    );
}

#[test]
fn routes_video_cursor_and_control() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    assert!(matches!(rx.next(), Work::Session { peer: Some(ip), .. } if ip.is_loopback()));
    let mut prefixed = br#"{"cap":1,"snd":2}"#.to_vec();
    prefixed.extend_from_slice(idr());
    c.send_raw(&prefixed);
    c.send(json!({"type": "cursor", "x": 0.5, "y": 0.25, "v": 1}));
    c.send(
        json!({"type": "cursorImg", "png": "AA==", "nw": 0.01, "nh": 0.02, "ax": 0.0, "ay": 0.0}),
    );
    c.send(json!({"type": "someFutureThing"}));
    c.send(json!({"type": "ping", "capFps": 60}));
    c.send(
        json!({"type": "updateRequired", "target": "windows", "store": "", "message": "please"}),
    );
    let Work::Frame(f) = rx.next() else {
        panic!("frame first")
    };
    assert!(
        f.is_idr && f.reset,
        "a new connection starts on a fresh decoder"
    );
    assert_eq!(f.annexb, idr(), "telemetry prefix removed, nothing else");
    assert_eq!(f.cap, None, "no clock offset yet");
    assert!(matches!(rx.next(), Work::Sprite));
    assert!(matches!(&*rx.shared.sprite.lock().unwrap(), Some((_, i)) if i.png == "AA=="));
    wait_for(|| Cursor::unpack(rx.shared.cursor.raw()).is_some());
    let (x, y) = Cursor::unpack(rx.shared.cursor.raw()).unwrap();
    assert!((x - 0.5).abs() < 1e-6 && (y - 0.25).abs() < 1e-6);
    wait_for(|| rx.shared.link().health.cap_fps == Some(60.0));
    wait_for(|| !rx.alerts.lock().unwrap().is_empty());
    assert_eq!(
        rx.alerts.lock().unwrap()[0],
        "please",
        "the sender's words, meant for Windows"
    );
}

#[test]
fn reassembles_split_and_coalesced_frames() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    let mut wire = encode_frame(idr());
    wire.extend(encode_frame(br#"{"type":"cursor","x":0.1,"y":0.1,"v":1}"#));
    // Malformed known type and garbage are ignored without dropping the connection (§6).
    wire.extend(encode_frame(br#"{"type":"pong","t":"soon"}"#));
    wire.extend(encode_frame(b"{not json"));
    wire.extend(encode_frame(br#"{"type":"ping"}"#));
    c.s.write_all(&wire).unwrap(); // coalesced into one write
    for b in &encode_frame(p_frame(0)) {
        c.s.write_all(&[*b]).unwrap(); // and one byte per write
        c.s.flush().unwrap();
    }
    let got = rx.frames(Duration::from_millis(500));
    assert_eq!(got.len(), 2);
    assert_eq!(got[1].annexb, p_frame(0));
    assert!(Cursor::unpack(rx.shared.cursor.raw()).is_some());
    c.send(json!({"type": "ping"}));
    rx.input(touch());
    assert_eq!(c.recv_input()["type"], "touch", "still connected");
}

/// Sends `welcome` and waits until the owner has read it.
fn welcome(rx: &Rx, c: &mut Client, w: Value) {
    static MARK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let mark = MARK.fetch_add(1, Ordering::Relaxed) as f64;
    c.send(w);
    c.send(json!({"type": "ping", "capFps": mark}));
    wait_for(|| rx.shared.link().health.cap_fps == Some(mark));
}

/// Sends a stylus stroke the way the window does and returns what the sender receives.
fn stylus(rx: &Rx, c: &mut Client) -> Vec<Value> {
    let pencil = |phase| {
        ControlMessage::Pencil(Pencil {
            phase,
            x: 0.25,
            y: 0.5,
            pressure: 0.5,
            azimuth: 0.0,
            altitude: 1.0,
            rotation: 0.0,
            t: None,
        })
    };
    let near = ControlMessage::Proximity(Proximity {
        entering: true,
        x: 0.25,
        y: 0.5,
    });
    for m in [near, pencil(PencilPhase::Hover), pencil(PencilPhase::Down)] {
        rx.input(m);
    }
    rx.cmd.send(Cmd::Rehello).unwrap(); // marks the end
    let mut got = Vec::new();
    loop {
        let m = c.recv_input();
        if m["type"] == "hello" {
            return got;
        }
        got.push(m);
    }
}

#[test]
fn mixed_versions_degrade_the_stylus() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();

    // No welcome: a pv 1 sender gets touch only, no hover or proximity (§6.1, §6.2).
    let got = stylus(&rx, &mut c);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        (&got[0]["type"], &got[0]["phase"]),
        (&json!("touch"), &json!("began"))
    );

    // `min` is a required field: a welcome without it is malformed and ignored.
    welcome(&rx, &mut c, json!({"type": "welcome", "pv": 3}));
    assert_eq!(stylus(&rx, &mut c)[0]["type"], "touch", "still pv 1");

    welcome(&rx, &mut c, json!({"type": "welcome", "pv": 2, "min": 1}));
    assert_eq!(
        stylus(&rx, &mut c)[0]["type"],
        "touch",
        "pv 2 still gets touch"
    );

    welcome(&rx, &mut c, json!({"type": "welcome", "pv": 3, "min": 1}));
    let got: Vec<_> = stylus(&rx, &mut c)
        .iter()
        .map(|m| m["type"].clone())
        .collect();
    assert_eq!(got, [json!("proximity"), json!("pencil"), json!("pencil")]);
}

/// A new sender starts with its own numbers: the overlay and `stats` never show the health,
/// round trip or counters the previous sender left behind.
#[test]
fn a_new_sender_starts_with_clean_health() {
    let rx = start(false);
    let mut a = Client::connect(rx.port);
    a.recv().unwrap();
    a.send(json!({"type": "ping", "capFps": 47}));
    wait_for(|| rx.shared.link().health.cap_fps == Some(47.0));
    let mut b = Client::connect(rx.port);
    b.recv().unwrap();
    b.video(idr());
    assert_eq!(b.recv_input()["type"], "hello");
    thread::sleep(Duration::from_millis(330));
    assert_eq!(rx.shared.link().health.cap_fps, None, "A's health is gone");
    drop(b);
    thread::sleep(Duration::from_millis(330));
    let l = rx.shared.link();
    assert_eq!(
        (l.rtt, l.kf, l.skipped, l.drops),
        (None, 0, 0, 0),
        "idle shows nothing"
    );
}

#[test]
fn stats_carry_the_link() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    let s = od_windows_receiver::stats::Stats {
        fps: 60.0,
        ..Default::default()
    };
    rx.cmd.send(Cmd::Stats(rx.shared.generation(), s)).unwrap();
    let m = c.recv_input();
    assert_eq!(m["type"], "stats");
    assert_eq!(m["fps"], 60.0);
    assert_eq!(m["transport"], "wifi", "no cable path, loopback included");
    assert_eq!(m["offsetKnown"], false);
}

/// Keyframe requests: one host deadline while no picture is up, the session's limiter otherwise.
#[test]
fn keyframe_requests_are_paced() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    // A quiet sender: asked after 0.5 s, then every second until a picture is up.
    let kf: Vec<_> = c
        .types_for(Duration::from_millis(1800))
        .into_iter()
        .filter(|(t, _)| t == "kf")
        .map(|(_, at)| at)
        .collect();
    assert_eq!(kf.len(), 2, "{kf:?}");
    assert!(
        kf[0] > Duration::from_millis(400) && kf[0] < Duration::from_millis(800),
        "{kf:?}"
    );
    c.video(idr());
    rx.presented(&rx.frames(Duration::from_millis(150))[0]);
    let kf = c.types_for(Duration::from_millis(1300));
    assert!(!kf.iter().any(|(t, _)| t == "kf"), "picture up: {kf:?}");

    // The decoder lost the picture: asked at once, then P-frames ask at most every 300 ms.
    rx.cmd
        .send(Cmd::DecodeLost(rx.shared.generation()))
        .unwrap();
    let t0 = Instant::now();
    assert_eq!(c.recv_any()["type"], "kf");
    assert!(t0.elapsed() < Duration::from_millis(200));
    let t0 = Instant::now();
    let mut asked = 0;
    for i in 0..20 {
        c.video(p_frame(i));
        thread::sleep(Duration::from_millis(10));
    }
    asked += c
        .types_for(Duration::from_millis(400) - t0.elapsed().min(Duration::from_millis(390)))
        .iter()
        .filter(|(t, _)| t == "kf")
        .count();
    assert!(asked <= 1, "{asked} kf in {:?}", t0.elapsed());
}

/// Frames are flowing but no picture is up yet (a slow first decoder): no request, which would
/// make the session drop every P-frame until the IDR it asks for.
#[test]
fn no_keyframe_request_while_frames_flow() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    c.video(idr());
    let t0 = Instant::now();
    let mut i = 0;
    while t0.elapsed() < Duration::from_millis(1500) {
        c.video(p_frame(i % 20));
        i += 1;
        rx.frames(Duration::from_millis(50));
    }
    let got = c.types_for(Duration::from_millis(100));
    assert!(!got.iter().any(|(t, _)| t == "kf"), "{got:?}");
}

/// The decoder queue holds QUEUE frames. Past that, frames are dropped up to the next IDR
/// and one is asked for, so no P-frame ever decodes against a missing reference (§5.3).
#[test]
fn a_full_decoder_queue_waits_for_the_next_idr() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    assert!(matches!(rx.next(), Work::Session { peer: Some(_), .. }));
    // Nobody takes frames meanwhile: IDR and the first QUEUE - 1 P-frames fit, the next does not.
    let mut wire = encode_frame(idr());
    for i in 0..owner::QUEUE {
        wire.extend(encode_frame(p_frame(i)));
    }
    c.s.write_all(&wire).unwrap();
    assert_eq!(c.recv_any()["type"], "kf");
    wait_for(|| rx.shared.link().drops > 0);
    let got = rx.frames(Duration::from_millis(300));
    assert_eq!(got.len(), owner::QUEUE);
    assert!(got[0].is_idr && got[1].annexb == p_frame(0) && got[2].annexb == p_frame(1));
    // P-frames still waiting for the IDR are not handed on; the IDR and what follows are.
    c.video(p_frame(5));
    c.video(idr());
    c.video(p_frame(0));
    let got = rx.frames(Duration::from_millis(300));
    assert_eq!(got.len(), 2, "IDR and the P-frame after it");
    assert!(got[0].is_idr && got[1].annexb == p_frame(0));
}

/// A render thread that takes nothing meanwhile is owed at most a full queue and the newest
/// sprite behind one wake-up, however many sprites and stream restarts the sender sends.
#[test]
fn a_stalled_render_thread_is_owed_bounded_work() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    assert!(matches!(rx.next(), Work::Session { .. }));
    let png = "A".repeat(30_000);
    for i in 0..512 {
        c.send(
            json!({"type": "cursorImg", "nw": 0.1, "nh": 0.1, "ax": 0.0, "ay": 0.0,
                      "png": format!("{i:03}{png}")}),
        );
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../linux/testdata/clip-640x360-30.h264"
    );
    let bigger = &access_units(&std::fs::read(path).unwrap())[0];
    for _ in 0..50 {
        c.video(&bigger.annexb);
        c.video(idr());
    }
    c.send(json!({"type": "ping", "capFps": 44}));
    wait_for(|| rx.shared.link().health.cap_fps == Some(44.0));
    let work: Vec<Work> = rx.work.try_iter().collect();
    let frames = work.iter().filter(|w| matches!(w, Work::Frame(_))).count();
    let sprites = work.iter().filter(|w| matches!(w, Work::Sprite)).count();
    assert_eq!(
        (frames, sprites, work.len()),
        (owner::QUEUE, 1, owner::QUEUE + 1)
    );
    assert!(matches!(&*rx.shared.sprite.lock().unwrap(), Some((_, i)) if i.png.starts_with("511")));
}

/// The IDR sent for a full queue meets the still-full queue too, and then the sender is quiet (a
/// static screen). The receiver asks again on its own instead of keeping the stale picture, and
/// stops asking once a picture queued after the loss is up.
#[test]
fn a_dropped_keyframe_is_asked_for_again_while_the_sender_is_quiet() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    c.video(idr());
    let first = rx.frames(Duration::from_millis(150));
    assert_eq!(first.len(), 1);
    rx.presented(&first[0]);
    thread::sleep(Duration::from_millis(50));
    // The decoder stalls: the first QUEUE P-frames fit, the next does not.
    let mut wire = Vec::new();
    for i in 0..=owner::QUEUE {
        wire.extend(encode_frame(p_frame(i)));
    }
    c.s.write_all(&wire).unwrap();
    assert_eq!(c.recv_any()["type"], "kf");
    // The answer comes at once and is dropped as well; the stall ends without an IDR.
    c.video(idr());
    wait_for(|| rx.shared.link().drops >= 2);
    let got = rx.frames(Duration::from_millis(200));
    assert_eq!(got.len(), owner::QUEUE);
    assert!(got.iter().all(|f| !f.is_idr));
    let kf = |got: &[(String, Duration)]| got.iter().filter(|(t, _)| t == "kf").count();
    let quiet = c.types_for(Duration::from_millis(2500));
    assert!(kf(&quiet) >= 1, "no keyframe asked for: {quiet:?}");
    c.video(idr());
    let idr_frame = &rx.frames(Duration::from_millis(200))[0];
    assert!(idr_frame.is_idr);
    rx.presented(idr_frame);
    let after = c.types_for(Duration::from_millis(2500));
    assert_eq!(
        kf(&after),
        0,
        "still asking after the IDR was shown: {after:?}"
    );
}

/// A picture decoded before a loss can reach the screen after it, when the decoder queue was
/// full: it does not end the recovery from that loss. A picture queued after it does.
#[test]
fn an_older_picture_does_not_end_the_recovery() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    // IDR and the first QUEUE - 1 P-frames fill the queue; the next is dropped, and so is the
    // IDR sent for it.
    let mut wire = encode_frame(idr());
    for i in 0..=owner::QUEUE {
        wire.extend(encode_frame(p_frame(i)));
    }
    c.s.write_all(&wire).unwrap();
    assert_eq!(c.recv_any()["type"], "kf");
    c.video(idr());
    wait_for(|| rx.shared.link().drops >= 2);
    let frames = rx.frames(Duration::from_millis(25));
    assert_eq!(frames.len(), owner::QUEUE);
    assert!(frames[0].is_idr);
    rx.presented(&frames[0]);
    let kf = |got: &[(String, Duration)]| got.iter().filter(|(t, _)| t == "kf").count();
    let quiet = c.types_for(Duration::from_millis(2500));
    assert!(
        kf(&quiet) >= 1,
        "recovery ended by an older picture: {quiet:?}"
    );
    c.video(idr());
    let f = &rx.frames(Duration::from_millis(200))[0];
    rx.presented(f);
    let after = c.types_for(Duration::from_millis(1500));
    assert_eq!(kf(&after), 0, "{after:?}");
}

/// New parameter sets reset the decoder mid-stream (§5.2). A decoder that holds the new IDR back
/// while the sender's screen is quiet gets it asked for again; its first picture ends that.
#[test]
fn a_reset_decoder_is_asked_again_until_it_shows_a_picture() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    c.video(idr());
    let first = rx.frames(Duration::from_millis(150));
    rx.presented(&first[0]);
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../linux/testdata/clip-640x360-30.h264"
    );
    let bigger = &access_units(&std::fs::read(path).unwrap())[0];
    assert!(bigger.is_idr);
    c.video(&bigger.annexb);
    let f = loop {
        if let Work::Frame(f) = rx.next() {
            break f;
        }
    };
    assert!(f.reset && f.epoch > first[0].epoch);
    let kf = |got: &[(String, Duration)]| got.iter().filter(|(t, _)| t == "kf").count();
    let quiet = c.types_for(Duration::from_millis(1500));
    assert!(kf(&quiet) >= 1, "no keyframe asked for: {quiet:?}");
    rx.presented(&f);
    let after = c.types_for(Duration::from_millis(1300));
    assert_eq!(kf(&after), 0, "{after:?}");
}

/// §1: a newcomer greeted while a sender is live gets a provisional hello and waits. A probe
/// that reads hello and leaves, or one that never says a word, leaves the live sender alone.
#[test]
fn silent_and_closed_newcomers_leave_the_live_sender_alone() {
    let rx = start(true);
    let mut a = Client::connect(rx.port);
    let full = a.recv().unwrap();
    assert!(matches!(rx.next(), Work::Session { peer: Some(_), .. }));
    a.video(idr());

    let mut probe = Client::connect(rx.port);
    let hello = probe.recv().unwrap();
    assert_eq!(hello["type"], "hello");
    assert!(
        hello.get("cursorPort").is_none(),
        "no UDP flow before it owns the session"
    );
    assert_eq!(hello["id"], full["id"]);
    drop(probe);
    let mut lurker = Client::connect_to(&format!("[::1]:{}", rx.port));
    assert_eq!(lurker.recv().unwrap()["type"], "hello");

    // The live sender keeps streaming and getting input for the whole time.
    let t0 = Instant::now();
    let (mut sent, mut got) = (1, 0);
    while t0.elapsed() < Duration::from_millis(5500) {
        a.video(p_frame(sent % 20));
        a.send(json!({"type": "ping"}));
        sent += 1;
        got += rx.frames(Duration::from_millis(100)).len();
    }
    got += rx.frames(Duration::from_millis(300)).len();
    assert_eq!(got, sent, "every frame, and no new session");
    rx.input(touch());
    assert_eq!(a.recv_input()["type"], "touch");
    assert!(
        lurker.wait_closed() < Duration::from_secs(1),
        "silent newcomer dropped after 5 s"
    );
}

/// The first newcomer to send bytes replaces the live sender and its rivals; the bytes that
/// proved it reach the new session once, after the full hello. IPv4 and IPv6 mixed.
#[test]
fn first_bytes_win_and_are_delivered_once() {
    let rx = start(true);
    let mut a = Client::connect(rx.port);
    let udp = a.recv().unwrap().get("cursorPort").is_some();
    assert!(matches!(rx.next(), Work::Session { peer: Some(_), .. }));

    let mut b = Client::connect(rx.port);
    let mut c = Client::connect_to(&format!("[::1]:{}", rx.port));
    assert!(b.recv().unwrap().get("cursorPort").is_none());
    assert!(c.recv().unwrap().get("cursorPort").is_none());
    // One byte decides it; the rest of the frame follows later.
    let wire = encode_frame(idr());
    c.s.write_all(&wire[..1]).unwrap();
    let full = c.recv_input();
    assert_eq!(full["type"], "hello");
    assert_eq!(
        full.get("cursorPort").is_some(),
        udp,
        "the full hello: {full}"
    );
    assert!(
        a.wait_closed() < Duration::from_secs(1),
        "the old sender goes"
    );
    assert!(b.wait_closed() < Duration::from_secs(1), "and so do rivals");
    thread::sleep(Duration::from_millis(50));
    c.s.write_all(&wire[1..]).unwrap();

    assert!(matches!(rx.next(), Work::Session { peer: Some(ip), .. } if ip.is_loopback()));
    let got = rx.frames(Duration::from_millis(300));
    assert_eq!(got.len(), 1, "the proving bytes, once");
    assert_eq!(got[0].annexb, idr());
    let later = c.types_for(Duration::from_millis(300));
    assert!(
        !later.iter().any(|(t, _)| t == "hello"),
        "exactly one full hello: {later:?}"
    );
    rx.input(touch());
    assert_eq!(c.recv_input()["type"], "touch");
}

/// Parked newcomers are bounded; the oldest goes first.
#[test]
fn parked_newcomers_are_bounded() {
    let rx = start(false);
    let mut a = Client::connect(rx.port);
    a.recv().unwrap();
    let mut parked: Vec<_> = (0..owner::NEWCOMERS + 1)
        .map(|_| {
            let mut n = Client::connect(rx.port);
            n.recv().unwrap();
            n
        })
        .collect();
    assert!(parked[0].wait_closed() < Duration::from_secs(1));
    rx.input(touch());
    assert_eq!(
        a.recv_input()["type"],
        "touch",
        "the live sender is untouched"
    );
    parked.clear();
}

/// Each adoption and disconnect is a new generation. Everything posted for the render thread
/// carries the one it belongs to, and commands from an older one do nothing: no frame, sprite,
/// cursor, input, loss report or stats of sender A reaches sender B (or B's screen).
#[test]
fn nothing_of_one_sender_reaches_the_next() {
    let rx = start(false);
    let mut a = Client::connect(rx.port);
    a.recv().unwrap();
    let Work::Session { generation: ga, .. } = rx.next() else {
        panic!()
    };
    assert_eq!(ga, rx.shared.generation());
    a.video(idr());
    a.send(
        json!({"type": "cursorImg", "png": "AA==", "nw": 0.01, "nh": 0.02, "ax": 0.0, "ay": 0.0}),
    );
    a.send(json!({"type": "cursor", "x": 0.5, "y": 0.5, "v": 1}));
    let Work::Frame(f) = rx.next() else { panic!() };
    assert_eq!(f.generation, ga);
    assert!(matches!(rx.next(), Work::Sprite));
    assert!(matches!(*rx.shared.sprite.lock().unwrap(), Some((g, _)) if g == ga));
    wait_for(|| Cursor::unpack(rx.shared.cursor.raw()).is_some());
    // A frame of A still waiting in the queue when B takes over.
    a.video(p_frame(0));
    wait_for(|| rx.shared.queued.load(Ordering::Acquire) == 1);

    let mut b = Client::connect(rx.port);
    b.recv().unwrap();
    b.video(idr());
    assert_eq!(b.recv_input()["type"], "hello", "adopted");
    let gb = rx.shared.generation();
    assert!(gb > ga);
    assert_eq!(
        Cursor::unpack(rx.shared.cursor.raw()),
        None,
        "A's cursor is gone"
    );
    let Work::Frame(stale) = rx.next() else {
        panic!()
    };
    assert_eq!(
        stale.generation, ga,
        "queued before; the render thread drops it"
    );
    assert!(matches!(rx.next(), Work::Session { generation, peer: Some(_) } if generation == gb));
    let Work::Frame(f) = rx.next() else { panic!() };
    assert!(f.generation == gb && f.reset);

    // A's input, loss report and stats, still in flight, do nothing to B.
    rx.cmd
        .send(Cmd::Input(ga, Box::new(touch()), net::now_ms()))
        .unwrap();
    rx.cmd.send(Cmd::DecodeLost(ga)).unwrap();
    rx.cmd.send(Cmd::Stats(ga, Default::default())).unwrap();
    rx.input(touch());
    let m = b.recv_input();
    assert_eq!(m["type"], "touch", "B's own input only: {m}");
    let rest = b.types_for(Duration::from_millis(300));
    assert!(
        !rest
            .iter()
            .any(|(t, _)| t == "touch" || t == "stats" || t == "kf"),
        "{rest:?}"
    );
    // Nor does a picture of A end B's wait for its own.
    rx.cmd.send(Cmd::Presented(ga, stale.epoch)).unwrap();
    let kf = b.types_for(Duration::from_millis(1300));
    assert!(
        kf.iter().any(|(t, _)| t == "kf"),
        "B still has no picture: {kf:?}"
    );

    // B leaves: a new generation, idle, cursor hidden, at once.
    b.send(json!({"type": "cursor", "x": 0.5, "y": 0.5, "v": 1}));
    wait_for(|| Cursor::unpack(rx.shared.cursor.raw()).is_some());
    drop(b);
    assert!(matches!(rx.next(), Work::Session { generation, peer: None } if generation == gb + 1));
    assert_eq!(Cursor::unpack(rx.shared.cursor.raw()), None);
}

#[test]
fn silent_sender_is_dropped_after_5s() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    let took = c.wait_closed(); // we only read, never write
    assert!(
        took > Duration::from_millis(4500) && took < Duration::from_secs(7),
        "{took:?}"
    );
    assert!(matches!(rx.next(), Work::Session { peer: Some(_), .. }));
    assert!(
        matches!(rx.next(), Work::Session { peer: None, .. }),
        "back to idle"
    );
}

#[test]
fn chatty_sender_stays_connected() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    for _ in 0..4 {
        thread::sleep(Duration::from_secs(2));
        c.send(json!({"type": "ping"}));
    }
    rx.input(touch());
    assert_eq!(c.recv_input()["type"], "touch");
}

#[test]
fn oversize_frame_drops_connection() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    c.s.write_all(&u32::MAX.to_be_bytes()).unwrap();
    assert!(c.wait_closed() < Duration::from_secs(1));
}

/// A receiver with its UDP cursor port up and a first sender on it. Port + 1 of the picked TCP
/// port may be taken: start another receiver then, rather than skip the test.
fn start_udp() -> (Rx, Client, u16) {
    for _ in 0..20 {
        let rx = start(true);
        let mut c = Client::connect(rx.port);
        if let Some(port) = c.recv().unwrap()["cursorPort"].as_u64() {
            assert_eq!(port, rx.port as u64 + 1);
            return (rx, c, port as u16);
        }
    }
    panic!("no free UDP port next to a TCP one");
}

/// A cursor datagram with sequence `s` (§6.3).
fn udp_cursor(u: &UdpSocket, port: u16, s: u64, x: f64) {
    let v = json!({"type": "cursor", "x": x, "y": 0.5, "v": 1, "s": s});
    u.send_to(v.to_string().as_bytes(), ("127.0.0.1", port))
        .unwrap();
}

/// Whether the shared cursor is at `x`.
fn cursor_at(rx: &Rx, x: f32) -> bool {
    Cursor::unpack(rx.shared.cursor.raw()).is_some_and(|(cx, _)| (cx - x).abs() < 1e-6)
}

/// The UDP side channel (§6.3): only the live sender's host, `s` required, stale sequence
/// numbers dropped, one `cursorAck` per flow.
#[test]
fn udp_cursor_channel() {
    let (rx, mut c, port) = start_udp();
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let to = ("127.0.0.1", port);
    let send = |s: Option<u64>, x: f64| {
        let mut v = json!({"type": "cursor", "x": x, "y": 0.5, "v": 1});
        if let Some(s) = s {
            v["s"] = s.into();
        }
        udp.send_to(v.to_string().as_bytes(), to).unwrap();
    };
    send(None, 0.9);
    send(Some(5), 0.1);
    assert_eq!(c.recv_input()["type"], "cursorAck");
    wait_for(|| {
        Cursor::unpack(rx.shared.cursor.raw()).is_some_and(|(x, _)| (x - 0.1).abs() < 1e-6)
    });
    send(Some(4), 0.7); // reordered: dropped
    send(Some(6), 0.3);
    wait_for(|| {
        Cursor::unpack(rx.shared.cursor.raw()).is_some_and(|(x, _)| (x - 0.3).abs() < 1e-6)
    });
    rx.cmd.send(Cmd::Rehello).unwrap();
    assert_eq!(c.recv_input()["type"], "hello", "one cursorAck per flow");
}

/// A -> B -> late A on one IP (§6.3): once B's flow is live, a straggler from A's old flow is
/// dropped instead of taking the channel back.
#[test]
fn a_late_udp_flow_cannot_take_the_cursor_back() {
    let (rx, mut a, port) = start_udp();
    let cursor = |u: &UdpSocket, s: u64, x: f64| udp_cursor(u, port, s, x);
    let at = |x: f32| cursor_at(&rx, x);
    let ua = UdpSocket::bind("127.0.0.1:0").unwrap();
    cursor(&ua, 1, 0.1);
    assert_eq!(a.recv_input()["type"], "cursorAck");

    let mut b = Client::connect(rx.port);
    b.recv().unwrap();
    b.send(json!({"type": "ping"}));
    assert_eq!(b.recv_input()["type"], "hello", "adopted");
    let ub = UdpSocket::bind("127.0.0.1:0").unwrap();
    cursor(&ub, 1, 0.2);
    assert_eq!(b.recv_input()["type"], "cursorAck");
    wait_for(|| at(0.2));
    cursor(&ua, 100, 0.9); // A's straggler
    cursor(&ub, 2, 0.3);
    wait_for(|| at(0.3));
    let rest = b.types_for(Duration::from_millis(200));
    assert!(!rest.iter().any(|(t, _)| t == "cursorAck"), "{rest:?}");
}

/// A -> B -> late A, with A's straggler arriving before B sent any UDP (§6.3). It is not B's
/// flow: B gets no `cursorAck` for it, so B keeps mirroring its cursor over TCP, and the
/// straggler does not move B's cursor. B's own flow is then acknowledged.
#[test]
fn a_late_udp_flow_is_not_acknowledged_to_the_next_sender() {
    let (rx, mut a, port) = start_udp();
    let ua = UdpSocket::bind("127.0.0.1:0").unwrap();
    udp_cursor(&ua, port, 40, 0.2);
    assert_eq!(a.recv_input()["type"], "cursorAck");

    let mut b = Client::connect(rx.port);
    assert!(b.recv().unwrap().get("cursorPort").is_none(), "provisional");
    b.send(json!({"type": "welcome", "pv": 3, "min": 1}));
    assert_eq!(b.recv_input()["type"], "hello", "adopted");
    udp_cursor(&ua, port, 41, 0.9); // A's straggler
    b.send(json!({"type": "cursor", "s": 1, "x": 0.1, "y": 0.5, "v": 1}));
    wait_for(|| cursor_at(&rx, 0.1));
    let quiet = b.types_for(Duration::from_millis(300));
    assert!(!quiet.iter().any(|(t, _)| t == "cursorAck"), "{quiet:?}");
    assert!(cursor_at(&rx, 0.1), "the straggler moved B's cursor");

    let ub = UdpSocket::bind("127.0.0.1:0").unwrap();
    udp_cursor(&ub, port, 2, 0.3);
    assert_eq!(b.recv_input()["type"], "cursorAck", "B's own flow");
    wait_for(|| cursor_at(&rx, 0.3));
}

/// A sender offered the cursor port that sent nothing on it may still have a datagram on the
/// way when the next sender from its host takes over, and the wire has no session token to
/// tell the two apart. So the senders from that host are not offered UDP while the straggler
/// may still come, also after a brief reconnect: it earns them no `cursorAck` and cannot move
/// their cursor. After that, UDP is offered again.
#[test]
fn an_unseen_udp_flow_cannot_reach_the_next_sender_from_its_host() {
    let (rx, mut a, port) = start_udp();
    a.send(json!({"type": "cursor", "s": 1, "x": 0.8, "y": 0.5, "v": 1}));
    wait_for(|| cursor_at(&rx, 0.8));
    let mut b = Client::connect(rx.port);
    b.recv().unwrap();
    b.send(json!({"type": "ping"}));
    let hello = b.recv_input();
    let left = Instant::now();
    assert_eq!(hello["type"], "hello", "adopted");
    assert!(hello.get("cursorPort").is_none(), "{hello}");
    // A's first datagram, delayed until now.
    udp_cursor(&UdpSocket::bind("127.0.0.1:0").unwrap(), port, 1, 0.8);
    b.send(json!({"type": "cursor", "s": 1, "x": 0.1, "y": 0.5, "v": 1}));
    wait_for(|| cursor_at(&rx, 0.1));
    let quiet = b.types_for(Duration::from_millis(300));
    assert!(!quiet.iter().any(|(t, _)| t == "cursorAck"), "{quiet:?}");
    assert!(cursor_at(&rx, 0.1), "the straggler moved B's cursor");

    // B leaves at once and C follows: A's datagram may still be on its way.
    let g = rx.shared.generation();
    drop(b);
    wait_for(|| rx.shared.generation() > g);
    let mut c = Client::connect(rx.port);
    let hello = c.recv().unwrap();
    assert!(hello.get("cursorPort").is_none(), "{hello}");
    udp_cursor(&UdpSocket::bind("127.0.0.1:0").unwrap(), port, 1, 0.8);
    c.send(json!({"type": "cursor", "s": 1, "x": 0.2, "y": 0.5, "v": 1}));
    wait_for(|| cursor_at(&rx, 0.2));
    let quiet = c.types_for(Duration::from_millis(300));
    assert!(!quiet.iter().any(|(t, _)| t == "cursorAck"), "{quiet:?}");
    assert!(cursor_at(&rx, 0.2), "the straggler moved C's cursor");

    // Once a datagram of A can no longer arrive (5 s after it left), the port is offered again.
    thread::sleep(Duration::from_secs(5).saturating_sub(left.elapsed()));
    let g = rx.shared.generation();
    drop(c);
    wait_for(|| rx.shared.generation() > g);
    let mut d = Client::connect(rx.port);
    assert!(
        d.recv().unwrap().get("cursorPort").is_some(),
        "offered again"
    );
}

/// A is live, B waits parked, A leaves, and C connects to the idle receiver: C is adopted
/// directly and B, the loser of that race, goes (§1). A late word from B cannot evict C. With
/// no C, B still wins with its first bytes after A left.
#[test]
fn a_direct_adoption_drops_parked_rivals() {
    let rx = start(false);
    let mut a = Client::connect(rx.port);
    a.recv().unwrap();
    let mut b = Client::connect(rx.port);
    b.recv().unwrap();
    let g = rx.shared.generation();
    drop(a);
    wait_for(|| rx.shared.generation() > g);
    b.send(json!({"type": "ping"}));
    assert_eq!(b.recv_input()["type"], "hello", "B adopted");
    // Gone before the next A connects: one that arrives while B is still live is parked (§1),
    // and a silent newcomer leaving changes no generation.
    let g = rx.shared.generation();
    drop(b);
    wait_for(|| rx.shared.generation() > g);

    let mut a = Client::connect(rx.port);
    a.recv().unwrap();
    let mut b = Client::connect(rx.port);
    b.recv().unwrap();
    let g = rx.shared.generation();
    drop(a);
    wait_for(|| rx.shared.generation() > g);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    c.video(idr());
    assert_eq!(rx.frames(Duration::from_millis(150)).len(), 1);
    let gc = rx.shared.generation();
    let _ = b.s.write_all(&encode_frame(
        json!({"type": "ping"}).to_string().as_bytes(),
    ));
    assert!(b.recv().is_none(), "B was let go");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(rx.shared.generation(), gc, "C stays live");
    c.send(json!({"type": "ping"}));
    c.video(p_frame(0));
    assert_eq!(rx.frames(Duration::from_millis(150)).len(), 1);
}

/// A sender that streams until the receiver hangs up: a writer thread keeps sending P-frames
/// while the test reads. Returns every message type up to EOF, and whether the stream ended in
/// an orderly EOF rather than a reset (a reset would have discarded the goodbye).
fn streaming_until_closed(c: &mut Client) -> (Vec<String>, bool) {
    let mut w = c.s.try_clone().unwrap();
    let writer = thread::spawn(move || {
        let mut i = 0;
        while w.write_all(&encode_frame(p_frame(i % 20))).is_ok() {
            i += 1;
            thread::sleep(Duration::from_millis(5));
        }
    });
    let mut got = Vec::new();
    let mut buf = [0; 4096];
    // Pings keep arriving from a receiver that never hangs up: give up on the clock instead.
    let t = Instant::now();
    c.s.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let eof = loop {
        assert!(t.elapsed() < Duration::from_secs(5), "not closed: {got:?}");
        if let Some(p) = c.frames.next_frame().unwrap() {
            let v: Value = serde_json::from_slice(&p).unwrap();
            got.push(v["type"].as_str().unwrap().to_owned());
            continue;
        }
        match c.s.read(&mut buf) {
            Ok(0) => break true,
            Ok(n) => c.frames.push(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::TimedOut || e.kind() == ErrorKind::WouldBlock => {}
            Err(_) => break false,
        }
    };
    let _ = c.s.shutdown(std::net::Shutdown::Both);
    writer.join().unwrap();
    (got, eof)
}

/// What a sender heard besides pings and keyframe requests.
fn goodbyes(got: &[String]) -> Vec<&str> {
    got.iter()
        .map(String::as_str)
        .filter(|t| *t != "ping" && *t != "kf")
        .collect()
}

fn refused(port: u16) -> bool {
    matches!(
        TcpStream::connect(("127.0.0.1", port)),
        Err(e) if e.kind() == ErrorKind::ConnectionRefused
    )
}

/// Locking: Bonjour withdrawn, no accepts, no UDP port, and the live sender hears `sleeping`
/// once, intact even while it keeps streaming. Unlocking re-arms all of it (§6.1, §2.1).
#[test]
fn lock_stops_listening_and_says_sleeping_once() {
    let rx = start(true);
    wait_for(|| rx.adverts() == [true]);
    let mut a = Client::connect(rx.port);
    let port = a.recv().unwrap()["cursorPort"].as_u64();
    let udp = port.is_some();
    if let Some(p) = port {
        // A sender that uses the port, so the next one from this host is offered it too.
        udp_cursor(&UdpSocket::bind("127.0.0.1:0").unwrap(), p as u16, 1, 0.5);
        assert_eq!(a.recv_input()["type"], "cursorAck");
    }
    a.video(idr());
    rx.frames(Duration::from_millis(100));
    rx.cmd.send(Cmd::Lock(true)).unwrap();
    rx.cmd.send(Cmd::Lock(true)).unwrap(); // a repeat changes nothing
    let (got, eof) = streaming_until_closed(&mut a);
    assert_eq!(goodbyes(&got), ["sleeping"], "{got:?}");
    assert!(eof, "half-close and drain, not a reset");
    assert_eq!(rx.adverts(), [true, false]);
    assert!(refused(rx.port), "no accepts while locked");
    if udp {
        UdpSocket::bind(("::", rx.port + 1)).expect("UDP port released while locked");
    }

    rx.cmd.send(Cmd::Lock(false)).unwrap();
    wait_for(|| rx.adverts() == [true, false, true]);
    let mut b = Client::connect(rx.port);
    let hello = b.recv().unwrap();
    assert_eq!(hello["type"], "hello");
    assert_eq!(hello.get("cursorPort").is_some(), udp, "{hello}");
    rx.input(touch());
    assert_eq!(b.recv_input()["type"], "touch");
}

/// A sender that reads slowly while input piles up: a lock takes it off the network at once
/// instead of after the backlog, moves give way to newer ones, and the contact still ends before
/// `sleeping`.
#[test]
fn a_lock_does_not_wait_behind_input() {
    let rx = start(false);
    let s = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    s.set_recv_buffer_size(8192).unwrap();
    s.connect(&std::net::SocketAddr::from(([127, 0, 0, 1], rx.port)).into())
        .unwrap();
    let mut c = Client {
        s: s.into(),
        frames: Deframer::for_sender(),
    };
    c.s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    c.recv().unwrap();
    rx.input(touch());
    assert_eq!(c.recv_input()["phase"], "began");
    let moves = 10_000;
    for i in 0..moves {
        rx.input(ControlMessage::Touch(Touch {
            phase: TouchPhase::Moved,
            x: i as f64 / moves as f64,
            y: 0.6,
            t: None,
        }));
    }
    let at = Instant::now();
    rx.cmd.send(Cmd::Lock(true)).unwrap();
    wait_for(|| rx.adverts() == [true, false]);
    assert!(at.elapsed() < Duration::from_secs(1), "{:?}", at.elapsed());
    // Read at once: the goodbye waits GOODBYE_WITHIN for the sender, not for the port probe
    // below, which takes about 2 s on Windows (it retries a connect to a closed port).
    let mut got = Vec::new();
    while let Some(m) = c.recv() {
        got.push(m);
    }
    assert!(refused(rx.port));
    let phases: Vec<_> = got
        .iter()
        .filter(|m| m["type"] == "touch")
        .map(|m| m["phase"].as_str().unwrap())
        .collect();
    assert!(phases.len() < moves, "moves gave way: {}", phases.len());
    assert_eq!(phases.last(), Some(&"cancelled"));
    assert_eq!(got.last().unwrap()["type"], "sleeping");
}

/// A lock while a newcomer waits: it is dropped with the listener and never adopted, whatever
/// it sends next.
#[test]
fn lock_drops_a_waiting_newcomer() {
    let rx = start(false);
    let mut a = Client::connect(rx.port);
    a.recv().unwrap();
    assert!(matches!(rx.next(), Work::Session { peer: Some(_), .. }));
    let mut b = Client::connect(rx.port);
    b.recv().unwrap();
    rx.cmd.send(Cmd::Lock(true)).unwrap();
    assert_eq!(a.recv_input()["type"], "sleeping");
    assert!(b.wait_closed() < Duration::from_secs(1));
    let _ = b.s.write_all(&encode_frame(idr()));
    thread::sleep(Duration::from_millis(200));
    let mut sessions = Vec::new();
    while let Ok(w) = rx.work.try_recv() {
        if let Work::Session { peer, .. } = w {
            sessions.push(peer.is_some());
        }
    }
    assert_eq!(sessions, [false], "only A's end, no adoption");
}

/// Started while the session is locked: nothing listens or is advertised until unlock.
#[test]
fn starts_locked() {
    let rx = start_with(true, true);
    assert!(refused(rx.port));
    // An unknown state starts locked too; the window says so again once Windows knows.
    rx.cmd.send(Cmd::Lock(true)).unwrap();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(rx.adverts(), Vec::<bool>::new());
    assert!(refused(rx.port));
    rx.cmd.send(Cmd::Lock(false)).unwrap();
    wait_for(|| rx.adverts() == [true]);
    let mut c = Client::connect(rx.port);
    assert_eq!(c.recv().unwrap()["type"], "hello");
}

/// Quitting: Bonjour withdrawn, then one `closing` that a streaming sender actually reads.
#[test]
fn quit_says_closing_and_drains() {
    let mut rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    let quit = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        rx.quit();
        rx
    });
    let (got, eof) = streaming_until_closed(&mut c);
    let rx = quit.join().unwrap();
    assert_eq!(goodbyes(&got), ["closing"], "{got:?}");
    assert!(eof, "half-close and drain, not a reset");
    assert_eq!(rx.adverts(), [true, false]);
    assert!(refused(rx.port));
}

/// The next work item that is not a frame, sprite or cursor wake-up.
fn next_halt(rx: &Rx) -> (u64, String) {
    loop {
        match rx.next() {
            Work::Halt(g, why) => return (g, why),
            Work::Frame(_) | Work::Sprite | Work::Cursor => {}
            Work::Session { .. } => panic!("session changed"),
        }
    }
}

/// `updateRequired` blocks this connection (§6.2): the sender may keep streaming, but no frame
/// after it, in the same read or later, reaches the decoder, input stops, and nothing asks for a
/// keyframe. A drag in progress is cancelled. The text is ours, not the App Store directions
/// meant for an iPhone.
#[test]
fn update_required_blocks_video_and_input() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    rx.input(touch());
    assert_eq!(c.recv_input()["phase"], "began");
    let mut wire = encode_frame(idr());
    wire.extend(encode_frame(
        json!({"type": "updateRequired", "target": "ios", "store": "https://apps.apple.com/x",
               "message": "Update OpenDisplay from the App Store to reconnect."})
        .to_string()
        .as_bytes(),
    ));
    wire.extend(encode_frame(p_frame(0)));
    c.s.write_all(&wire).unwrap();
    let mut frames = 0;
    let why = loop {
        match rx.next() {
            Work::Frame(_) => frames += 1,
            Work::Halt(_, why) => break why,
            _ => {}
        }
    };
    assert_eq!(frames, 1, "only the IDR before it");
    assert!(
        why.contains("od-receiver") && !why.contains("App Store"),
        "{why}"
    );
    assert_eq!(rx.alerts.lock().unwrap().as_slice(), [why]);
    assert_eq!(c.recv_input()["phase"], "cancelled");
    for i in 1..5 {
        c.video(p_frame(i));
    }
    c.video(idr());
    rx.input(touch());
    rx.cmd
        .send(Cmd::DecodeLost(rx.shared.generation()))
        .unwrap();
    assert!(rx.frames(Duration::from_millis(300)).is_empty());
    let got = c.types_for(Duration::from_millis(1300));
    assert!(got.iter().all(|(t, _)| t == "ping"), "{got:?}");
}

/// A halted connection is asked for nothing: video that keeps coming after `updateRequired`,
/// later or in the same read, makes the session want a keyframe, and that request is dropped.
#[test]
fn a_halted_sender_is_not_asked_for_keyframes() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    assert!(matches!(rx.next(), Work::Session { .. }));
    let mut wire = encode_frame(
        json!({"type": "updateRequired", "target": "ios", "message": "update", "store": ""})
            .to_string()
            .as_bytes(),
    );
    wire.extend(encode_frame(p_frame(0)));
    c.s.write_all(&wire).unwrap();
    next_halt(&rx);
    thread::sleep(Duration::from_millis(400));
    c.video(p_frame(1));
    thread::sleep(Duration::from_millis(400));
    c.video(p_frame(2));
    let got = c.types_for(Duration::from_millis(450));
    assert!(got.iter().all(|(t, _)| t == "ping"), "{got:?}");
}

/// A frame dropped for a full queue just before `updateRequired`, in the same read, asks for no
/// keyframe either: the halt comes first, and no retry is armed.
#[test]
fn a_drop_before_a_halt_asks_for_no_keyframe() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    assert!(matches!(rx.next(), Work::Session { .. }));
    let mut wire = encode_frame(idr());
    for i in 0..owner::QUEUE - 1 {
        wire.extend(encode_frame(p_frame(i)));
    }
    c.s.write_all(&wire).unwrap();
    wait_for(|| rx.shared.queued.load(Ordering::Acquire) == owner::QUEUE);
    let mut wire = encode_frame(p_frame(owner::QUEUE - 1));
    wire.extend(encode_frame(
        json!({"type": "updateRequired", "target": "ios", "message": "update", "store": ""})
            .to_string()
            .as_bytes(),
    ));
    c.s.write_all(&wire).unwrap();
    wait_for(|| !rx.alerts.lock().unwrap().is_empty());
    next_halt(&rx);
    let got = c.types_for(Duration::from_millis(1350));
    assert!(got.iter().all(|(t, _)| t == "ping"), "{got:?}");
    assert_eq!(rx.shared.link().drops, 1);
}

/// Windows cancels a pen stroke (palm rejection, capture taken): the sender hears it ended
/// without a click in the form the stroke began in. Below pv 3 that is a cancelled touch;
/// `pencil` has no cancel, so it is lifted.
#[test]
fn a_cancelled_pen_stroke_ends_without_a_click() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    let down = ControlMessage::Pencil(Pencil {
        phase: PencilPhase::Down,
        x: 0.25,
        y: 0.5,
        pressure: 0.5,
        azimuth: 0.0,
        altitude: 1.0,
        rotation: 0.0,
        t: None,
    });
    let cancel = || {
        let g = rx.shared.generation();
        rx.cmd.send(Cmd::PenCancel(g, net::now_ms())).unwrap();
    };
    let kind = |m: Value| format!("{} {} {}", m["type"], m["phase"], m["x"]);

    rx.input(down.clone());
    assert_eq!(kind(c.recv_input()), r#""touch" "began" 0.25"#);
    cancel();
    assert_eq!(kind(c.recv_input()), r#""touch" "cancelled" 0.25"#);

    welcome(&rx, &mut c, json!({"type": "welcome", "pv": 3, "min": 1}));
    rx.input(down);
    assert_eq!(kind(c.recv_input()), r#""pencil" "down" 0.25"#);
    cancel();
    let up = c.recv_input();
    assert_eq!(kind(up.clone()), r#""pencil" "up" 0.25"#);
    assert_eq!(up["pressure"], 0.0);
    // Nothing is left to end.
    cancel();
    rx.cmd.send(Cmd::Rehello).unwrap();
    assert_eq!(c.recv_input()["type"], "hello");
}

/// No decoder path works for A's stream, in the middle of a drag: A hears its touch cancelled
/// and `closing`, then the connection ends, so it neither keeps the button down nor streams into
/// nothing. The idle screen keeps the reason; the next sender decodes again.
#[test]
fn a_failed_decoder_lets_its_sender_go_mid_drag() {
    let rx = start(false);
    let mut a = Client::connect(rx.port);
    a.recv().unwrap();
    a.video(idr());
    let f = rx.frames(Duration::from_millis(200));
    assert_eq!(f.len(), 1);
    let g = rx.shared.generation();
    rx.presented(&f[0]);
    rx.input(touch());
    assert_eq!(a.recv_input()["phase"], "began");
    rx.cmd.send(Cmd::Halt(g - 1, "stale".into())).unwrap();
    rx.cmd.send(Cmd::Halt(g, "decoder broke".into())).unwrap();
    // The physical release comes too late for A.
    rx.input(ControlMessage::Touch(Touch {
        phase: TouchPhase::Ended,
        x: 0.6,
        y: 0.7,
        t: None,
    }));
    let (got, eof) = streaming_until_closed(&mut a);
    assert_eq!(goodbyes(&got), ["touch", "closing"], "{got:?}");
    assert!(eof);
    let idle = loop {
        match rx.next() {
            Work::Halt(h, why) => break (h, why),
            Work::Session { peer, .. } => assert!(peer.is_none(), "A left"),
            _ => {}
        }
    };
    assert_eq!(idle, (rx.shared.generation(), "decoder broke".to_owned()));
    assert!(idle.0 > g, "shown on the idle screen, not A's");

    let mut b = Client::connect(rx.port);
    b.recv().unwrap();
    b.video(idr());
    let got = rx.frames(Duration::from_millis(300));
    assert_eq!(got.len(), 1, "a new connection decodes again");
    assert!(got[0].generation > idle.0);
}

/// Contacts in progress end before the sender goes, at their last position: on a takeover the
/// old sender hears its touch cancelled, and on lock the pen lifted and out of range before
/// `sleeping`. A touch that ended normally is not ended again.
#[test]
fn contacts_end_when_their_sender_goes() {
    let rx = start(false);
    let mut a = Client::connect(rx.port);
    a.recv().unwrap();
    rx.input(touch());
    assert_eq!(a.recv_input()["phase"], "began");
    let mut b = Client::connect(rx.port);
    b.recv().unwrap();
    b.send(json!({"type": "ping"}));
    assert_eq!(b.recv_input()["type"], "hello", "adopted");
    let m = a.recv_input();
    assert_eq!(
        (&m["type"], &m["phase"]),
        (&json!("touch"), &json!("cancelled"))
    );
    assert_eq!((m["x"].as_f64(), m["y"].as_f64()), (Some(0.5), Some(0.5)));

    welcome(&rx, &mut b, json!({"type": "welcome", "pv": 3, "min": 1}));
    rx.input(touch());
    rx.input(ControlMessage::Touch(Touch {
        phase: TouchPhase::Ended,
        x: 0.5,
        y: 0.5,
        t: None,
    }));
    rx.input(ControlMessage::Proximity(Proximity {
        entering: true,
        x: 0.2,
        y: 0.3,
    }));
    rx.input(ControlMessage::Pencil(Pencil {
        phase: PencilPhase::Down,
        x: 0.25,
        y: 0.35,
        pressure: 0.5,
        azimuth: 1.0,
        altitude: 0.5,
        rotation: 0.0,
        t: None,
    }));
    for _ in 0..4 {
        b.recv_input();
    }
    rx.cmd.send(Cmd::Lock(true)).unwrap();
    let mut ends = Vec::new();
    loop {
        let m = b.recv_input();
        let kind = m["type"].as_str().unwrap().to_owned();
        if kind == "sleeping" {
            break;
        }
        ends.push((
            kind,
            m["phase"].clone(),
            m["entering"].clone(),
            m["x"].as_f64(),
        ));
    }
    assert_eq!(
        ends,
        [
            ("pencil".into(), json!("up"), Value::Null, Some(0.25)),
            ("proximity".into(), Value::Null, json!(false), Some(0.2)),
        ]
    );
}

/// Only H.264 is offered, so a sender that announces another codec gets a clear message, not an
/// endless round of failed keyframes. An H.264 announcement changes nothing.
#[test]
fn an_unsupported_codec_halts() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    let config = |codec| {
        json!({"type": "streamConfig", "codec": codec, "width": 1920,
                                "height": 1080, "framesPerSecond": 60})
    };
    c.send(config("h264"));
    c.video(idr());
    assert_eq!(rx.frames(Duration::from_millis(200)).len(), 1);
    c.send(config("hevc"));
    let (_, why) = next_halt(&rx);
    assert!(why.contains("hevc"), "{why}");
}

/// The video worker died: the receiver goes away rather than staying up without a picture
/// (and, with no tray icon, without a way to quit). The sender hears `closing` (so it does not
/// redial), Bonjour is withdrawn, nothing accepts, and the owner stops with the reason.
#[test]
fn a_dead_video_worker_takes_the_receiver_off_the_network() {
    let mut rx = start(false);
    wait_for(|| rx.adverts() == [true]);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    rx.cmd.send(Cmd::Down("device removed".into())).unwrap();
    let (got, eof) = streaming_until_closed(&mut c);
    assert_eq!(goodbyes(&got), ["closing"], "{got:?}");
    assert!(eof);
    assert_eq!(rx.adverts(), [true, false]);
    assert!(refused(rx.port));
    // The owner stops by itself and hands the reason to the app, which shows it and exits.
    let (done, stopped) = mpsc::channel();
    let owner = rx.owner.take().unwrap();
    thread::spawn(move || done.send(owner.join()));
    let why = stopped
        .recv_timeout(Duration::from_secs(3))
        .expect("owner stopped");
    assert_eq!(why.as_deref(), Some("device removed"));
}

/// A stroke keeps the form it began with: a sender that turns out to speak pv 3 mid-stroke still
/// gets that stroke as `touch`, and the next stroke as `pencil` (§6.1 pencil fallback).
#[test]
fn a_stroke_keeps_its_form_when_welcome_arrives_late() {
    let rx = start(false);
    let mut c = Client::connect(rx.port);
    c.recv().unwrap();
    let pencil = |phase| {
        ControlMessage::Pencil(Pencil {
            phase,
            x: 0.25,
            y: 0.5,
            pressure: 0.5,
            azimuth: 0.0,
            altitude: 1.0,
            rotation: 0.0,
            t: None,
        })
    };
    let kind = |m: Value| {
        format!(
            "{} {}",
            m["type"].as_str().unwrap(),
            m["phase"].as_str().unwrap()
        )
    };
    rx.input(pencil(PencilPhase::Down));
    assert_eq!(kind(c.recv_input()), "touch began");
    welcome(&rx, &mut c, json!({"type": "welcome", "pv": 3, "min": 1}));
    rx.input(pencil(PencilPhase::Move));
    rx.input(pencil(PencilPhase::Up));
    assert_eq!(kind(c.recv_input()), "touch moved");
    assert_eq!(kind(c.recv_input()), "touch ended");
    rx.input(pencil(PencilPhase::Down));
    assert_eq!(kind(c.recv_input()), "pencil down");
}
