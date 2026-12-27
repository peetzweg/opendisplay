//! The session loop end to end: a real `ReceiverSession` on a loopback socket
//! against `session::run`, with Windows and the encoder played by `fake`.

// Mirrors the real modules' surface; not every test uses all of it.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use opendisplay_proto::ControlMessage;
use opendisplay_proto::control::{Hello, VideoCap};
use opendisplay_session::Now;
use opendisplay_session::receiver::{
    ReceiverAction, ReceiverConfig, ReceiverEvent, ReceiverSession,
};

use super::{Options, Status, identify, run};
use crate::desktop::{DesktopOptions, OutputMode, ScalePolicy};
use crate::discover::{Cable, Net, Target};
use crate::fake::{BLACK_MARK, SCRIPT, SERIAL};
use crate::monitor::{DisplayBackend, Monitor, Rect};

/// Counts what the session asks of the display.
#[derive(Default)]
pub struct Displays {
    pub ensures: AtomicUsize,
    pub releases: AtomicUsize,
    /// `available` says there is nothing to stream.
    pub unavailable: AtomicBool,
    /// `ensure` fails.
    pub ensure_fails: AtomicBool,
    /// How long `ensure` takes, in ms (attaching and resizing a monitor).
    pub ensure_ms: AtomicU64,
}

struct FakeDisplay(Arc<Displays>);

impl DisplayBackend for FakeDisplay {
    fn ensure(&mut self, mode: &OutputMode) -> anyhow::Result<Monitor> {
        self.0.ensures.fetch_add(1, SeqCst);
        std::thread::sleep(Duration::from_millis(self.0.ensure_ms.load(SeqCst)));
        if self.0.ensure_fails.load(SeqCst) {
            anyhow::bail!("the virtual monitor did not join the desktop");
        }
        Ok(Monitor {
            device_name: r"\\.\DISPLAY9".into(),
            rect: Rect {
                left: 1920,
                top: 0,
                right: 1920 + mode.width as i32,
                bottom: mode.height as i32,
            },
            primary: false,
            friendly: "Virtual".into(),
            device_path: String::new(),
            dpi: 192,
        })
    }
    fn release(&mut self) {
        self.0.releases.fetch_add(1, SeqCst);
    }
    fn name(&self) -> &'static str {
        "fake display"
    }
    fn available(&self) -> anyhow::Result<()> {
        if self.0.unavailable.load(SeqCst) {
            anyhow::bail!("no virtual monitor");
        }
        Ok(())
    }
}

/// An address the user typed.
pub fn at(addr: SocketAddr) -> Target {
    Target {
        net: Net::Addr(addr),
        cable: Cable::Off,
        id: None,
    }
}

/// A receiver's `hello`: a 320x180 panel, pv 3, H.264 up to 60 fps.
pub fn hello(id: &str) -> Hello {
    Hello {
        pixels_wide: 320,
        pixels_high: 180,
        scale: 1.0,
        device: Some("lab".into()),
        id: Some(id.into()),
        pv: Some(3),
        video_caps: Some(vec![VideoCap {
            codec: "h264".into(),
            max_frame_rate: Some(60),
            max_width: None,
            max_height: None,
            max_pixels_per_second: None,
        }]),
        ..Default::default()
    }
}

/// A running `session::run` and what it reported.
pub struct Sender {
    pub stop: Arc<AtomicBool>,
    pub displays: Arc<Displays>,
    pub statuses: Arc<std::sync::Mutex<Vec<Status>>>,
    handle: Option<JoinHandle<anyhow::Result<()>>>,
    _serial: std::sync::MutexGuard<'static, ()>,
}

impl Sender {
    pub fn start(target: Target) -> Self {
        Self::start_with(target, |_| {})
    }

    pub fn start_with_display(target: Target, set: impl FnOnce(&Displays)) -> Self {
        Self::launch(target, set, |_| {})
    }

    pub fn start_with(target: Target, tweak: impl FnOnce(&mut Options)) -> Self {
        Self::launch(target, |_| {}, tweak)
    }

    fn launch(
        target: Target,
        set: impl FnOnce(&Displays),
        tweak: impl FnOnce(&mut Options),
    ) -> Self {
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        SCRIPT.reset();
        let stop = Arc::new(AtomicBool::new(false));
        let displays = Arc::new(Displays::default());
        set(&displays);
        let statuses = Arc::new(std::sync::Mutex::new(Vec::new()));
        let st = statuses.clone();
        let mut opts = Options {
            desktop: DesktopOptions {
                scale: ScalePolicy::Mac,
                max_fps: None,
            },
            bitrate: None,
            software_encoder: false,
            exit_on_close: false,
            status: Some(Arc::new(move |s| st.lock().unwrap().push(s))),
            power_saving: false,
            grace: Duration::from_millis(800),
            sizing: Default::default(),
        };
        tweak(&mut opts);
        let (s, d) = (stop.clone(), displays.clone());
        let handle = std::thread::spawn(move || run(target, Box::new(FakeDisplay(d)), opts, s));
        Self {
            stop,
            displays,
            statuses,
            handle: Some(handle),
            _serial: serial,
        }
    }

    /// Whether a status like this was reported, waiting up to 2 s for it.
    pub fn saw(&self, f: impl Fn(&Status) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if self.statuses.lock().unwrap().iter().any(&f) {
                return true;
            }
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn releases(&self) -> usize {
        self.displays.releases.load(SeqCst)
    }

    /// The run's result, if it ends by itself within `within`.
    pub fn wait(&mut self, within: Duration) -> Option<anyhow::Result<()>> {
        let deadline = Instant::now() + within;
        while !self.handle.as_ref()?.is_finished() {
            if Instant::now() > deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Some(self.handle.take()?.join().unwrap())
    }

    /// Stop and wait for the run to end.
    pub fn finish(mut self) -> anyhow::Result<()> {
        self.stop.store(true, SeqCst);
        self.handle.take().unwrap().join().unwrap()
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.stop.store(true, SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub fn listen() -> (TcpListener, SocketAddr) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap();
    (l, a)
}

/// The receiver end of one connection.
pub struct Rx {
    pub stream: TcpStream,
    pub session: ReceiverSession,
    /// Everything but `Send`, in order.
    pub actions: Vec<ReceiverAction>,
    begin: Instant,
    pub closed: bool,
    /// Bytes the sender wrote.
    pub received: usize,
}

impl Rx {
    /// Accept the sender's next dial within `within` and greet it.
    pub fn accept(l: &TcpListener, hello: Hello, within: Duration) -> Option<Rx> {
        l.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + within;
        let stream = loop {
            match l.accept() {
                Ok((s, _)) => break s,
                Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => return None,
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(10)))
            .unwrap();
        let mut rx = Rx {
            stream,
            session: ReceiverSession::new(ReceiverConfig::new(hello)),
            actions: Vec::new(),
            begin: Instant::now(),
            closed: false,
            received: 0,
        };
        let a = rx.session.handle(rx.now(), ReceiverEvent::Connected);
        rx.apply(a);
        Some(rx)
    }

    fn now(&self) -> Now {
        let e = self.begin.elapsed();
        Now::new(e, 1.7e12 + e.as_secs_f64() * 1000.0)
    }

    fn apply(&mut self, actions: Vec<ReceiverAction>) {
        for a in actions {
            match a {
                ReceiverAction::Send(b) => {
                    if self.stream.write_all(&b).is_err() {
                        self.closed = true;
                    }
                }
                other => self.actions.push(other),
            }
        }
    }

    /// Serve the connection for `ms`.
    pub fn pump(&mut self, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        let mut buf = vec![0u8; 1 << 16];
        while Instant::now() < until && !self.closed {
            match self.stream.read(&mut buf) {
                Ok(0) => self.closed = true,
                Ok(n) => {
                    self.received += n;
                    let a = self
                        .session
                        .handle(self.now(), ReceiverEvent::Bytes(&buf[..n]));
                    self.apply(a);
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => self.closed = true,
            }
            let a = self.session.handle(self.now(), ReceiverEvent::Tick);
            self.apply(a);
        }
    }

    pub fn send(&mut self, msg: &ControlMessage) {
        let a = self.session.control(msg);
        self.apply(vec![a]);
    }

    pub fn frames(&self) -> u64 {
        self.session.counters.video_frames
    }

    pub fn keyframes(&self) -> usize {
        self.actions
            .iter()
            .filter(|a| matches!(a, ReceiverAction::Video(v) if v.is_idr))
            .count()
    }

    /// The last frame received is the black frame that covers the lock.
    pub fn shows_black(&self) -> bool {
        self.actions.iter().rev().find_map(|a| match a {
            ReceiverAction::Video(v) => Some(v.annexb.ends_with(BLACK_MARK)),
            _ => None,
        }) == Some(true)
    }

    pub fn welcomed(&self) -> bool {
        self.actions
            .iter()
            .any(|a| matches!(a, ReceiverAction::Welcome(_)))
    }
}

#[test]
fn streams_a_keyframe_after_hello() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    assert!(rx.welcomed());
    let first_video = rx
        .actions
        .iter()
        .position(|a| matches!(a, ReceiverAction::Video(_)))
        .expect("video");
    let config = rx
        .actions
        .iter()
        .position(|a| matches!(a, ReceiverAction::StreamConfig(c) if c.frames_per_second == 60))
        .expect("streamConfig");
    assert!(config < first_video, "streamConfig before video");
    assert!(matches!(&rx.actions[first_video], ReceiverAction::Video(v) if v.is_idr));
    sender.finish().unwrap();
}

#[test]
fn a_receiver_says_who_it_is_and_its_session_is_left_alone() {
    let (l, addr) = listen();
    let stream = TcpStream::connect(addr).unwrap();
    let mut rx = Rx::accept(&l, hello("ID-A"), Duration::from_secs(3)).expect("a dial");
    assert_eq!(
        identify(stream, Duration::from_secs(3)).as_deref(),
        Some("ID-A")
    );
    // Hung up without a byte: a receiver keeps its live session.
    rx.pump(200);
    assert!(rx.closed && rx.received == 0 && !rx.welcomed());
    // No hello: no answer, within the time given.
    let (l, addr) = listen();
    let stream = TcpStream::connect(addr).unwrap();
    let _silent = l.accept().unwrap();
    let begin = Instant::now();
    assert_eq!(identify(stream, Duration::from_millis(300)), None);
    assert!(begin.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_missing_screen_is_never_dialed_and_never_replaced() {
    let (l, addr) = listen();
    let sender = Sender::start_with_display(at(addr), |d| {
        d.unavailable.store(true, SeqCst);
    });
    // No dial while there is nothing to stream; the user is told why.
    assert!(Rx::accept(&l, hello("A"), Duration::from_millis(1500)).is_none());
    assert!(sender.saw(|s| matches!(s, Status::NoScreen(_))));
    assert_eq!(sender.displays.ensures.load(SeqCst), 0);
    // Back: the session starts.
    sender.displays.unavailable.store(false, SeqCst);
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(4)).expect("a dial");
    rx.pump(300);
    assert!(rx.keyframes() >= 1);
    assert!(sender.saw(|s| matches!(s, Status::Streaming { source, .. } if source == "Virtual")));
    sender.finish().unwrap();
}

#[test]
fn a_screen_that_fails_to_come_up_ends_the_session_without_video() {
    let (l, addr) = listen();
    let sender = Sender::start_with_display(at(addr), |d| {
        d.ensure_fails.store(true, SeqCst);
    });
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(600);
    assert!(rx.closed, "the receiver is let go");
    assert_eq!(rx.frames(), 0);
    assert!(sender.saw(|s| matches!(s, Status::NoScreen(_))));
    sender.finish().unwrap();
}

#[test]
fn a_pinned_sender_says_nothing_to_another_receiver() {
    let (l, addr) = listen();
    let target = Target {
        id: Some("expected-A".into()),
        ..at(addr)
    };
    let sender = Sender::start(target);
    // DHCP gave A's old address to B.
    let mut rx = Rx::accept(&l, hello("different-B"), Duration::from_secs(3)).expect("a dial");
    rx.pump(500);
    assert_eq!(
        rx.received, 0,
        "not one byte, so B never adopts this sender (§1)"
    );
    assert!(rx.closed);
    // Nor without an id at all.
    let mut anonymous = hello("x");
    anonymous.id = None;
    let mut rx = Rx::accept(&l, anonymous, Duration::from_secs(8)).expect("a redial");
    rx.pump(500);
    assert_eq!(rx.received, 0);
    // A itself is served.
    let mut rx = Rx::accept(&l, hello("EXPECTED-a"), Duration::from_secs(8)).expect("a redial");
    rx.pump(400);
    assert!(rx.keyframes() >= 1);
    sender.finish().unwrap();
}

#[test]
fn a_typed_address_keeps_its_first_receiver() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    assert!(rx.keyframes() >= 1);
    drop(rx);
    // Later another receiver has that address.
    let mut rx = Rx::accept(&l, hello("B"), Duration::from_secs(8)).expect("a redial");
    rx.pump(500);
    assert_eq!(rx.received, 0);
    sender.finish().unwrap();
}

fn touch(rx: &mut Rx, phase: opendisplay_proto::control::TouchPhase) {
    let t = opendisplay_proto::control::Touch {
        phase,
        x: 0.5,
        y: 0.5,
        t: None,
    };
    rx.send(&ControlMessage::Touch(t));
}

#[test]
fn a_lock_blanks_the_receiver_and_stops_input() {
    use opendisplay_proto::control::TouchPhase::*;
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    touch(&mut rx, Began);
    rx.pump(100);
    let before = SCRIPT.input.load(SeqCst);
    assert!(before >= 1, "input works while unlocked");
    let kf = rx.keyframes();
    SCRIPT.locked.store(true, SeqCst);
    rx.pump(600);
    assert!(rx.keyframes() > kf, "a black keyframe replaces the desktop");
    assert!(
        SCRIPT.input_released.load(SeqCst) >= 1,
        "the held contact is lifted"
    );
    touch(&mut rx, Moved);
    touch(&mut rx, Ended);
    rx.pump(200);
    assert_eq!(
        SCRIPT.input.load(SeqCst),
        before,
        "nothing reaches a locked desktop"
    );
    let opens = SCRIPT.opens.load(SeqCst);
    let kf = rx.keyframes();
    SCRIPT.locked.store(false, SeqCst);
    rx.pump(600);
    assert!(SCRIPT.opens.load(SeqCst) > opens, "capture comes back");
    assert!(rx.keyframes() > kf, "with a fresh keyframe");
    touch(&mut rx, Began);
    rx.pump(100);
    assert!(SCRIPT.input.load(SeqCst) > before);
    sender.finish().unwrap();
}

#[test]
fn a_session_that_starts_locked_never_shows_the_desktop() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    SCRIPT.locked.store(true, SeqCst);
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(600);
    assert!(rx.keyframes() >= 1, "black");
    assert_eq!(
        SCRIPT.opens.load(SeqCst),
        0,
        "the desktop is never captured"
    );
    touch(&mut rx, opendisplay_proto::control::TouchPhase::Began);
    rx.pump(100);
    assert_eq!(SCRIPT.input.load(SeqCst), 0);
    sender.finish().unwrap();
}

#[test]
fn a_lock_that_cannot_be_covered_ends_the_session_until_unlock() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    SCRIPT.black_fails.store(true, SeqCst);
    SCRIPT.locked.store(true, SeqCst);
    rx.pump(3000);
    assert!(rx.closed, "the receiver must leave the last desktop image");
    assert!(SCRIPT.black_attempts.load(SeqCst) > 1, "retried first");
    assert!(
        Rx::accept(&l, hello("A"), Duration::from_millis(1500)).is_none(),
        "no redial while locked"
    );
    SCRIPT.locked.store(false, SeqCst);
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(4)).expect("a redial");
    rx.pump(400);
    assert!(rx.keyframes() >= 1);
    sender.finish().unwrap();
}

#[test]
fn a_capture_that_never_works_stops_the_run_with_the_reason() {
    let (l, addr) = listen();
    let mut sender = Sender::start(at(addr));
    SCRIPT.open_fails.store(true, SeqCst);
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(6000);
    assert!(rx.closed, "the receiver is let go");
    assert_eq!(rx.frames(), 0);
    assert!(SCRIPT.opens.load(SeqCst) >= 2, "retried first");
    assert!(sender.saw(|s| matches!(s, Status::NoScreen(why) if why.contains("DXGI"))));
    assert!(sender.releases() >= 1, "the display is let go");
    let streaming = sender
        .statuses
        .lock()
        .unwrap()
        .iter()
        .any(|s| matches!(s, Status::Streaming { .. }));
    assert!(!streaming, "never reported as streaming");
    // One more try, then the run ends instead of redialing forever.
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(6)).expect("a second try");
    rx.pump(3000);
    assert!(rx.closed);
    let end = sender.wait(Duration::from_secs(3)).expect("the run ends");
    assert!(format!("{:#}", end.unwrap_err()).contains("DXGI"));
    assert!(Rx::accept(&l, hello("A"), Duration::from_secs(3)).is_none());
}

#[test]
fn a_capture_without_any_image_ends_the_session() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    SCRIPT.no_image.store(true, SeqCst);
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(1000);
    touch(&mut rx, opendisplay_proto::control::TouchPhase::Began);
    rx.pump(8000);
    assert_eq!(
        SCRIPT.input.load(SeqCst),
        0,
        "no input onto an unseen desktop"
    );
    assert!(rx.closed, "not left connected with no picture");
    assert_eq!(rx.frames(), 0);
    assert!(sender.saw(|s| matches!(s, Status::NoScreen(why) if why.contains("no image"))));
}

#[test]
fn no_input_before_the_first_picture() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    SCRIPT.open_fails.store(true, SeqCst);
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(240);
    touch(&mut rx, opendisplay_proto::control::TouchPhase::Began);
    rx.pump(150);
    assert_eq!(rx.frames(), 0);
    assert_eq!(SCRIPT.input.load(SeqCst), 0);
    sender.finish().unwrap();
}

#[test]
fn a_lost_capture_finds_the_display_again() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    assert_eq!(sender.displays.ensures.load(SeqCst), 1);
    let kf = rx.keyframes();
    SCRIPT.grab_fails.store(true, SeqCst);
    let deadline = Instant::now() + Duration::from_secs(3);
    while sender.displays.ensures.load(SeqCst) < 2 && Instant::now() < deadline {
        rx.pump(50);
    }
    assert!(
        sender.displays.ensures.load(SeqCst) >= 2,
        "the monitor is looked up again"
    );
    SCRIPT.grab_fails.store(false, SeqCst);
    rx.pump(1500);
    assert!(!rx.closed);
    assert!(rx.keyframes() > kf, "streaming again");
    sender.finish().unwrap();
}

#[test]
fn an_unlock_reads_the_display_again() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    SCRIPT.locked.store(true, SeqCst);
    rx.pump(500);
    // The unlock screen switched the display to 30 Hz.
    SCRIPT.hz.store(30, SeqCst);
    SCRIPT.locked.store(false, SeqCst);
    rx.pump(800);
    let thirty = rx
        .actions
        .iter()
        .any(|a| matches!(a, ReceiverAction::StreamConfig(c) if c.frames_per_second == 30));
    assert!(thirty, "the new refresh rate is announced");
    sender.finish().unwrap();
}

#[test]
fn a_pulled_cable_releases_the_display_after_the_grace_period() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    assert!(rx.keyframes() >= 1);
    // Pulled: the link ends and every redial fails.
    drop(rx);
    drop(l);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(sender.releases(), 0, "kept for a quick comeback");
    let deadline = Instant::now() + Duration::from_secs(4);
    while sender.releases() == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        sender.releases() >= 1,
        "windows go back to the other screens"
    );
    sender.finish().unwrap();
}

#[test]
fn the_grace_period_ends_on_time_whatever_the_redials_do() {
    let (l, addr) = listen();
    let grace = Duration::from_millis(3500);
    let sender = Sender::start_with(at(addr), |o| o.grace = grace);
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(300);
    drop(rx);
    drop(l);
    // Every third failed dial browses Bonjour for 3 s meanwhile.
    let lost = Instant::now();
    while sender.releases() == 0 && lost.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let after = lost.elapsed();
    assert!(after >= grace - Duration::from_millis(100), "{after:?}");
    assert!(after < grace + Duration::from_millis(700), "{after:?}");
    sender.finish().unwrap();
}

#[test]
fn a_redial_that_never_says_hello_does_not_hold_the_display() {
    let (l, addr) = listen();
    let sender = Sender::start_with(at(addr), |o| o.grace = Duration::from_secs(2));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(250);
    drop(rx);
    // The redial is answered with pings only.
    l.set_nonblocking(false).unwrap();
    let (mut s, _) = l.accept().unwrap();
    let ping = opendisplay_proto::encode_frame(br#"{"type":"ping","t":1}"#);
    for _ in 0..12 {
        s.write_all(&ping).unwrap();
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(sender.releases() >= 1);
    sender.finish().unwrap();
}

#[test]
fn closing_ends_dialing_until_the_receiver_is_back() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    rx.send(&ControlMessage::Closing);
    rx.pump(200);
    // Not even an empty dial to look: each one is a new session to the
    // receiver. It is back once Bonjour or the cable says so, which an
    // address listening again does not.
    assert!(Rx::accept(&l, hello("A"), Duration::from_secs(7)).is_none());
    assert!(sender.saw(|s| matches!(s, Status::AppClosed)));
    sender.finish().unwrap();
}

#[test]
fn a_late_first_keyframe_still_comes_out_on_a_still_desktop() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    // The encoder holds its first outputs back; nothing on screen changes.
    SCRIPT.withhold.store(3, SeqCst);
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(800);
    assert!(rx.keyframes() >= 1);
    sender.finish().unwrap();
}

#[test]
fn an_ignored_keyframe_request_rebuilds_the_encoder() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    let kf = rx.keyframes();
    SCRIPT.ignore_force.store(true, SeqCst);
    SCRIPT.withhold.store(1, SeqCst);
    for _ in 0..4 {
        rx.send(&ControlMessage::Kf);
        rx.pump(100);
    }
    rx.pump(3500);
    assert!(rx.keyframes() > kf, "a keyframe after all");
    assert!(
        sender.displays.ensures.load(SeqCst) >= 2,
        "from a new encoder"
    );
    assert!(!rx.closed);
    sender.finish().unwrap();
}

fn caps(codec: &str, w: Option<u32>, h: Option<u32>) -> Option<Vec<VideoCap>> {
    Some(vec![VideoCap {
        codec: codec.into(),
        max_frame_rate: Some(60),
        max_width: w,
        max_height: h,
        max_pixels_per_second: None,
    }])
}

#[test]
fn lower_capabilities_stop_the_old_stream_at_once() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    assert!(rx.keyframes() >= 1);
    // The receiver falls back to a smaller decoder.
    let mut small = hello("A");
    small.video_caps = caps("h264", Some(160), Some(90));
    let mark = rx.actions.len();
    let a = rx.session.update_hello(small);
    rx.apply(a);
    rx.pump(1200);
    let after = &rx.actions[mark..];
    let video = after
        .iter()
        .position(|a| matches!(a, ReceiverAction::Video(_)))
        .expect("video again");
    let config = after
        .iter()
        .position(|a| matches!(a, ReceiverAction::StreamConfig(c) if c.width <= 160))
        .expect("the smaller stream announced");
    assert!(
        config < video,
        "no video of the old size after the new hello"
    );
    sender.finish().unwrap();
}

#[test]
fn a_plan_change_taken_back_at_once_restarts_the_video() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(300);
    let before = rx.frames();
    // Smaller limits, restored within the debounce.
    let mut small = hello("A");
    small.video_caps = caps("h264", Some(160), Some(90));
    let a = rx.session.update_hello(small);
    rx.apply(a);
    rx.pump(165);
    let a = rx.session.update_hello(hello("A"));
    rx.apply(a);
    rx.pump(1000);
    assert!(rx.frames() > before, "streaming again");
    // And input stops at the lock as ever.
    SCRIPT.locked.store(true, SeqCst);
    rx.pump(700);
    let input = SCRIPT.input.load(SeqCst);
    touch(&mut rx, opendisplay_proto::control::TouchPhase::Began);
    rx.pump(300);
    assert_eq!(SCRIPT.input.load(SeqCst), input);
    sender.finish().unwrap();
}

#[test]
fn a_receiver_it_cannot_serve_is_let_go() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    let mut odd = hello("A");
    odd.video_caps = caps("vp9", None, None);
    let a = rx.session.update_hello(odd);
    rx.apply(a);
    rx.pump(1500);
    assert!(rx.closed);
    assert!(sender.saw(|s| matches!(s, Status::NoScreen(_))));
    sender.finish().unwrap();
}

/// The stream configurations and keyframes the receiver got, in order.
fn stream_events(rx: &Rx) -> Vec<String> {
    rx.actions
        .iter()
        .filter_map(|a| match a {
            ReceiverAction::StreamConfig(c) => Some(format!("{}x{}", c.width, c.height)),
            ReceiverAction::Video(v) if v.is_idr => Some("IDR".into()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_lower_decoder_limit_during_display_setup_is_honored() {
    let (l, addr) = listen();
    let sender = Sender::start_with_display(at(addr), |d| d.ensure_ms.store(220, SeqCst));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).unwrap();
    rx.pump(70);
    // While the display for 320x180 is set up, the decoder limit drops.
    let mut h = hello("A");
    h.video_caps.as_mut().unwrap()[0].max_width = Some(160);
    h.video_caps.as_mut().unwrap()[0].max_height = Some(90);
    let a = rx.session.update_hello(h);
    rx.apply(a);
    rx.pump(1200);
    let events = stream_events(&rx);
    assert!(!events.iter().any(|e| e.starts_with("320x")), "{events:?}");
    assert!(events.iter().any(|e| e.starts_with("160x")), "{events:?}");
    sender.finish().unwrap();
}

#[test]
fn no_input_or_streaming_status_until_the_first_keyframe_is_written() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    SCRIPT.frame_bytes.store(4 << 20, SeqCst);
    // The receiver reads nothing more: the 4 MiB keyframe cannot be written.
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).unwrap();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        touch(&mut rx, opendisplay_proto::control::TouchPhase::Began);
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(SCRIPT.encodes.load(SeqCst) > 0);
    assert_eq!(SCRIPT.input.load(SeqCst), 0);
    let streaming = |s: &Status| matches!(s, Status::Streaming { .. });
    assert!(!sender.statuses.lock().unwrap().iter().any(streaming));
    sender.finish().unwrap();
}

#[test]
fn a_lock_while_the_display_is_prepared_disconnects_at_once() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).unwrap();
    rx.pump(300);
    assert!(rx.frames() > 0);
    // A new plan: the video stops while its display takes 2 s to prepare.
    sender.displays.ensure_ms.store(2000, SeqCst);
    let mut h = hello("A");
    h.video_caps.as_mut().unwrap()[0].max_width = Some(160);
    let a = rx.session.update_hello(h);
    rx.apply(a);
    rx.pump(500);
    let frames = rx.frames();
    SCRIPT.locked.store(true, SeqCst);
    let locked = Instant::now();
    while !rx.closed && locked.elapsed() < Duration::from_secs(3) {
        rx.pump(20);
    }
    assert!(rx.closed, "the receiver kept the last desktop image");
    assert!(
        locked.elapsed() < Duration::from_millis(800),
        "{:?}",
        locked.elapsed()
    );
    assert_eq!(rx.frames(), frames);
    sender.finish().unwrap();
}

#[test]
fn the_grace_period_runs_from_the_disconnect_not_from_the_display_work() {
    let (l, addr) = listen();
    let grace = Duration::from_secs(2);
    let sender = Sender::start_with(at(addr), |o| o.grace = grace);
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).unwrap();
    rx.pump(300);
    // A new plan whose display takes 2.3 s; the receiver leaves meanwhile.
    sender.displays.ensure_ms.store(2300, SeqCst);
    let mut h = hello("A");
    h.video_caps.as_mut().unwrap()[0].max_width = Some(160);
    let a = rx.session.update_hello(h);
    rx.apply(a);
    while sender.displays.ensures.load(SeqCst) < 2 {
        rx.pump(10);
    }
    drop(rx);
    drop(l);
    let lost = Instant::now();
    while sender.releases() == 0 && lost.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let after = lost.elapsed();
    assert!(after < grace + Duration::from_millis(700), "{after:?}");
    sender.finish().unwrap();
}

#[test]
fn a_receiver_that_only_pings_is_hung_up_on() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    l.set_nonblocking(false).unwrap();
    let (mut s, _) = l.accept().unwrap();
    s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let ping = opendisplay_proto::encode_frame(br#"{"type":"ping","t":1}"#);
    let start = Instant::now();
    let mut buf = [0u8; 256];
    let hung_up = loop {
        if s.write_all(&ping).is_err() || matches!(s.read(&mut buf), Ok(0)) {
            break Some(start.elapsed());
        }
        if start.elapsed() > Duration::from_secs(8) {
            break None;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let hung_up = hung_up.expect("still connected after 8 s of pings");
    assert!(hung_up < Duration::from_millis(6000), "{hung_up:?}");
    sender.finish().unwrap();
}

fn limit(rx: &mut Rx, width: Option<u32>) {
    let mut h = hello("A");
    if let Some(w) = width {
        h.video_caps = caps("h264", Some(w), Some(w * 9 / 16));
    }
    let a = rx.session.update_hello(h);
    rx.apply(a);
}

/// Keep asking for keyframes so a stalled stream cannot pass as an idle one.
fn pump_asking(rx: &mut Rx, ms: u64) {
    for _ in 0..ms / 250 {
        rx.pump(250);
        rx.send(&ControlMessage::Kf);
    }
}

#[test]
fn reverting_to_a_plan_discarded_while_preparing_streams_it() {
    let (l, addr) = listen();
    let sender = Sender::start_with_display(at(addr), |d| d.ensure_ms.store(220, SeqCst));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).unwrap();
    // 320 is being prepared; 160 at 70 ms discards it; 320 again at 285 ms.
    rx.pump(70);
    limit(&mut rx, Some(160));
    rx.pump(215);
    limit(&mut rx, None);
    pump_asking(&mut rx, 2000);
    assert!(rx.frames() > 0, "{:?}", stream_events(&rx));
    sender.finish().unwrap();
}

#[test]
fn reverting_during_a_rotation_keeps_the_video_going() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).unwrap();
    rx.pump(350);
    sender.displays.ensure_ms.store(220, SeqCst);
    limit(&mut rx, Some(160));
    let wait = Instant::now();
    while sender.displays.ensures.load(SeqCst) < 2 {
        rx.pump(10);
        assert!(wait.elapsed() < Duration::from_secs(2));
    }
    // 70 ms into preparing 160, back to 320, then 160 again.
    rx.pump(70);
    limit(&mut rx, None);
    rx.pump(210);
    limit(&mut rx, Some(160));
    let before = rx.frames();
    pump_asking(&mut rx, 2000);
    assert!(rx.frames() > before, "{:?}", stream_events(&rx));
    sender.finish().unwrap();
}

/// Lock with the first black frame failing, then let it succeed; returns
/// the frame count by then.
fn lock_with_a_failed_black_frame(rx: &mut Rx) -> u64 {
    SCRIPT.black_fails.store(true, SeqCst);
    SCRIPT.locked.store(true, SeqCst);
    let t = Instant::now();
    while SCRIPT.black_attempts.load(SeqCst) == 0 {
        rx.pump(5);
        assert!(t.elapsed() < Duration::from_secs(2));
    }
    std::thread::sleep(Duration::from_millis(10));
    SCRIPT.black_fails.store(false, SeqCst);
    rx.frames()
}

#[test]
fn a_resize_while_the_black_frame_is_retried_never_leaves_the_desktop() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).unwrap();
    rx.pump(350);
    assert!(rx.frames() > 0);
    sender.displays.ensure_ms.store(3200, SeqCst);
    lock_with_a_failed_black_frame(&mut rx);
    limit(&mut rx, Some(160));
    rx.pump(2400);
    assert!(rx.closed || rx.shows_black(), "{:?}", stream_events(&rx));
    sender.finish().unwrap();
}

#[test]
fn hellos_while_the_black_frame_is_retried_never_leave_the_desktop() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).unwrap();
    rx.pump(350);
    assert!(rx.frames() > 0);
    lock_with_a_failed_black_frame(&mut rx);
    for n in 0..24 {
        if rx.closed {
            break;
        }
        limit(&mut rx, Some(if n % 2 == 0 { 160 } else { 192 }));
        rx.pump(155);
    }
    assert!(rx.closed || rx.shows_black(), "{:?}", stream_events(&rx));
    sender.finish().unwrap();
}

#[test]
fn a_closed_receiver_stays_closed_while_the_display_comes_and_goes() {
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("A"), Duration::from_secs(3)).unwrap();
    rx.pump(350);
    sender.displays.unavailable.store(true, SeqCst);
    rx.send(&ControlMessage::Closing);
    rx.pump(200);
    assert!(sender.saw(|s| matches!(s, Status::AppClosed)));
    std::thread::sleep(Duration::from_millis(1400));
    sender.displays.unavailable.store(false, SeqCst);
    std::thread::sleep(Duration::from_millis(2500));
    let last = sender.statuses.lock().unwrap().last().cloned();
    assert!(matches!(last, Some(Status::AppClosed)), "{last:?}");
    sender.finish().unwrap();
}

/// The sender wrote a `brightness` message: the stand-in receiver does not
/// know the type, and says so once.
fn got_brightness(rx: &Rx) -> bool {
    rx.actions
        .iter()
        .any(|a| matches!(a, ReceiverAction::Warn(w) if w.contains("brightness")))
}

#[test]
fn the_backlight_is_touched_only_where_it_is_offered() {
    use crate::brightness::desk;
    use opendisplay_proto::control::Brightness;
    use opendisplay_proto::encode_frame;

    // No offer in the hello: no slider, and nothing about it is sent.
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, hello("BACKLIGHT-NONE"), Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    assert!(rx.welcomed() && !got_brightness(&rx));
    assert_eq!(desk().shown("BACKLIGHT-NONE"), None);
    sender.finish().unwrap();

    // Offered, and a level was picked for this receiver in an earlier run.
    let id = "BACKLIGHT-DESK";
    desk().remember(id, 0.3);
    let offering = Hello {
        brightness: Some(Brightness { level: 0.62 }),
        ..hello(id)
    };
    let (l, addr) = listen();
    let sender = Sender::start(at(addr));
    let mut rx = Rx::accept(&l, offering, Duration::from_secs(3)).expect("a dial");
    rx.pump(400);
    assert!(rx.welcomed() && got_brightness(&rx));
    // The slider shows the receiver's own level until it reports another.
    assert_eq!(desk().shown(id), Some(0.62));
    rx.stream
        .write_all(&encode_frame(br#"{"type":"brightness","level":0.3}"#))
        .unwrap();
    rx.pump(300);
    assert_eq!(desk().shown(id), Some(0.3));
    // A report never becomes the desk level.
    rx.stream
        .write_all(&encode_frame(br#"{"type":"brightness","level":0.9}"#))
        .unwrap();
    rx.pump(300);
    assert_eq!(desk().shown(id), Some(0.9));
    assert_eq!(desk().desk_level(id), Some((0.3, 0)));
    // The session ends: no slider for a receiver that is not there.
    sender.finish().unwrap();
    assert_eq!(desk().shown(id), None);
}
