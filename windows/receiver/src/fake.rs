//! Stand-ins for the Win32 modules the render loop uses (`mf`, `monitor`, `present`, `window`),
//! so the real loop in [`crate::video`] runs in tests on any OS. A test describes the decoder and
//! the swap chain in a [`Script`], drives the loop with [`Work`] like the session owner does, and
//! reads the [`Cmd`]s it sends back and what it drew. The Windows CI job runs none of this; the
//! native modules there are only type-checked by these tests' callers.

use crate::owner::{self, Cmd, Shared, Work};
use crate::video;
use std::io;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

/// What the decoder and the swap chain do, and what was drawn.
#[derive(Default)]
pub struct Script {
    /// Access units each new decoder takes before its first picture (a decoder that buffers);
    /// `u32::MAX`: never one.
    pub buffered: AtomicU32,
    /// Every this many access units, a decoder fails one (0: never).
    pub error_every: AtomicU32,
    /// Each decoder gives the picture of the access unit before the one it was just given.
    pub delayed: AtomicBool,
    /// How long each access unit takes to decode, ms.
    pub decode_ms: AtomicU32,
    /// Access units given to any decoder; each picture is numbered by its access unit (from 1).
    pub fed: AtomicU32,
    /// The pictures presented, by number.
    pub pictures: Mutex<Vec<u32>>,
    /// The next this many presents find the swap chain busy (`u32::MAX`: for good).
    pub busy: AtomicU32,
    /// The next this many presents fail (`u32::MAX`: for good).
    pub failing: AtomicU32,
    /// Cursor sprites the swap chain took.
    pub sprites: AtomicU32,
    /// The window has no client area: the swap chain cannot be resized to it.
    pub minimized: AtomicBool,
    /// The render thread's window.
    pub ui: Mutex<Option<Arc<window::Ui>>>,
    /// Each present: `video`, the idle screen's status, or `error`.
    pub drawn: Mutex<Vec<String>>,
}

impl Script {
    pub fn drawn(&self) -> Vec<String> {
        self.drawn.lock().unwrap().clone()
    }
}

/// Counts one off `n`, if any is left.
fn take(n: &AtomicU32) -> bool {
    let mut v = n.load(Ordering::Acquire);
    while v > 0 {
        match n.compare_exchange_weak(v, v - 1, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return true,
            Err(now) => v = now,
        }
    }
    false
}

/// The script for the render thread being started ([`mf::Runtime::start`] takes it).
static NEXT: Mutex<Option<Arc<Script>>> = Mutex::new(None);
/// One render thread starts at a time, so each takes its own test's script.
static STARTING: Mutex<()> = Mutex::new(());

pub mod mf {
    use super::{NEXT, Script};
    use std::sync::Arc;

    pub struct Runtime(Arc<Script>);

    impl Runtime {
        pub fn start() -> Result<Self, String> {
            Ok(Self(NEXT.lock().unwrap().clone().expect("a script")))
        }
    }

    pub struct Adapter {
        pub name: String,
        pub luid: String,
    }

    pub fn adapters(_monitor: Option<&[u16; 32]>) -> Vec<Adapter> {
        vec![Adapter {
            name: "Test GPU".into(),
            luid: "0:1".into(),
        }]
    }

    pub struct Gpu(pub(super) Arc<Script>);

    impl Gpu {
        pub fn new(rt: &Runtime, _adapter: Option<&Adapter>) -> Result<Self, String> {
            Ok(Self(rt.0.clone()))
        }

        pub fn removed(&self) -> Option<String> {
            None
        }
    }

    pub struct Frame(pub(super) u32);

    impl Frame {
        pub fn size(&self) -> (u32, u32) {
            (320, 180)
        }
    }

    pub struct Decoder {
        script: Arc<Script>,
        taken: u32,
        /// Held back by a delayed decoder.
        held: Option<Frame>,
    }

    impl Decoder {
        pub fn new(gpu: &Gpu, _software: bool) -> Result<Self, String> {
            Ok(Self {
                script: gpu.0.clone(),
                taken: 0,
                held: None,
            })
        }

        pub fn decode(&mut self, _annexb: &[u8]) -> Result<Option<Frame>, String> {
            use std::sync::atomic::Ordering::{AcqRel, Acquire};
            let s = &self.script;
            std::thread::sleep(std::time::Duration::from_millis(
                s.decode_ms.load(Acquire).into(),
            ));
            let picture = Frame(s.fed.fetch_add(1, AcqRel) + 1);
            self.taken = self.taken.saturating_add(1);
            let every = s.error_every.load(Acquire);
            if every > 0 && self.taken.is_multiple_of(every) {
                return Err("decode failed".into());
            }
            if s.delayed.load(Acquire) {
                return Ok(self.held.replace(picture));
            }
            Ok((self.taken > s.buffered.load(Acquire)).then_some(picture))
        }
    }
}

pub mod monitor {
    pub struct MonitorInfo {
        pub device: [u16; 32],
    }

    pub fn current() -> Result<MonitorInfo, String> {
        Err("no monitor in tests".into())
    }
}

pub mod present {
    use super::mf::{Frame, Gpu};
    use super::{Script, take};
    use opendisplay_proto::control::CursorImg;
    use std::net::IpAddr;
    use std::sync::Arc;

    pub enum Status<'a> {
        Waiting,
        Connected(IpAddr),
        Failed(&'a str),
    }

    pub struct Presenter {
        script: Arc<Script>,
        status: String,
        pub video_rect: (u32, u32, u32, u32),
    }

    impl Presenter {
        pub fn new(
            gpu: &Gpu,
            _hwnd: super::window::Hwnd,
            _name: &str,
            _decoding: &str,
        ) -> Result<Self, String> {
            Ok(Self {
                script: gpu.0.clone(),
                status: "waiting".into(),
                video_rect: (0, 0, 320, 180),
            })
        }

        pub fn present(
            &mut self,
            frame: Option<&Frame>,
            _cursor: Option<(f32, f32)>,
            _overlay: Option<&[u16]>,
        ) -> Result<bool, String> {
            if take(&self.script.busy) {
                return Ok(false);
            }
            let mut drawn = self.script.drawn.lock().unwrap();
            if take(&self.script.failing) {
                drawn.push("error".into());
                return Err("present failed".into());
            }
            drawn.push(match frame {
                Some(f) => {
                    self.script.pictures.lock().unwrap().push(f.0);
                    "video".into()
                }
                None => self.status.clone(),
            });
            Ok(true)
        }

        pub fn wait(&mut self, _ms: u32) -> Result<(), String> {
            std::thread::sleep(std::time::Duration::from_millis(1));
            Ok(())
        }

        pub fn bound(&self) -> bool {
            true
        }

        pub fn resize(&mut self) -> Result<bool, String> {
            Ok(!self
                .script
                .minimized
                .load(std::sync::atomic::Ordering::Acquire))
        }

        pub fn set_status(&mut self, status: Status) {
            self.status = match status {
                Status::Waiting => "waiting".into(),
                Status::Connected(ip) => format!("connected {ip}"),
                Status::Failed(why) => format!("failed: {why}"),
            };
        }

        pub fn clear_cursor(&mut self) {}

        pub fn set_cursor(&mut self, _sprite: &CursorImg) -> Result<(), String> {
            self.script
                .sprites
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            Ok(())
        }

        pub fn forget(&mut self) {}
    }
}

pub mod window {
    use opendisplay_proto::control::ControlMessage;
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    // The window posts these; the stand-in window never does.
    #[allow(dead_code)]
    pub enum Event {
        DisplayChanged,
        Input(u64, Box<ControlMessage>),
        PenCancel(u64),
        Locked(bool),
        Quit,
    }

    pub struct Hwnd;

    #[derive(Default)]
    pub struct Ui {
        pub resized: AtomicBool,
        pub overlay: AtomicBool,
        pub hidden: AtomicBool,
    }

    impl Ui {
        pub fn hwnd(&self) -> Hwnd {
            Hwnd
        }

        pub fn set_video(&self, _rect: (u32, u32, u32, u32), _size: Option<(u32, u32)>, _g: u64) {}

        pub fn hide(&self) {
            self.hidden
                .store(true, std::sync::atomic::Ordering::Release);
        }
    }

    pub fn spawn(_on_event: impl FnMut(Event) + Send + 'static) -> io::Result<Arc<Ui>> {
        let ui = Arc::<Ui>::default();
        if let Some(s) = super::NEXT.lock().unwrap().as_ref() {
            *s.ui.lock().unwrap() = Some(ui.clone());
        }
        Ok(ui)
    }
}

/// A render thread under test, driven the way the session owner drives it.
pub struct Render {
    pub script: Arc<Script>,
    pub shared: Arc<Shared>,
    work: mpsc::Sender<Work>,
    cmds: UnboundedReceiver<Cmd>,
}

/// Starts the real render loop on `script`.
pub fn render(script: Script) -> io::Result<Render> {
    let _one = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let script = Arc::new(script);
    *NEXT.lock().unwrap() = Some(script.clone());
    let shared = Arc::new(Shared::default());
    let (cmd, cmds) = owner::channel();
    let (work, rx) = mpsc::channel();
    video::spawn("test".into(), None, cmd, shared.clone(), rx)?;
    Ok(Render {
        script,
        shared,
        work,
        cmds,
    })
}

impl Render {
    /// A new generation, as the owner starts one: a sender adopted (`Some`) or gone (`None`).
    pub fn session(&self, peer: Option<IpAddr>) -> u64 {
        let g = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.post(Work::Session {
            generation: g,
            peer,
        });
        g
    }

    pub fn post(&self, w: Work) {
        if let Work::Frame(_) = w {
            self.shared.queued.fetch_add(1, Ordering::AcqRel);
        }
        self.work.send(w).unwrap();
    }

    /// An access unit of the live generation, queued at the owner's loss `epoch`.
    pub fn frame(&self, is_idr: bool, epoch: u64) {
        self.post(Work::Frame(self.au(is_idr, epoch)));
    }

    pub fn au(&self, is_idr: bool, epoch: u64) -> owner::Frame {
        owner::Frame {
            generation: self.shared.generation(),
            annexb: vec![0, 0, 0, 1, if is_idr { 0x65 } else { 0x41 }],
            is_idr,
            epoch,
            reset: false,
            cap: None,
            net_ms: None,
        }
    }

    /// The next command within `within`, skipping `stats`.
    pub fn cmd(&mut self, within: Duration) -> Option<Cmd> {
        let t = Instant::now();
        while t.elapsed() < within {
            match self.cmds.try_recv() {
                Ok(Cmd::Stats(..)) => {}
                Ok(c) => return Some(c),
                Err(_) => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        None
    }

    /// Waits until `cond` holds on what was drawn.
    pub fn drawn_until(&self, cond: impl Fn(&[String]) -> bool) -> Vec<String> {
        let t = Instant::now();
        loop {
            let d = self.script.drawn();
            if cond(&d) {
                return d;
            }
            assert!(t.elapsed() < Duration::from_secs(3), "not drawn: {d:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// How long a test waits for the loop to answer.
const SOON: Duration = Duration::from_secs(1);
const LOCAL: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

/// The first picture of a sender is shown and reported once; the idle screen follows when the
/// sender leaves.
#[test]
fn shows_and_reports_the_first_picture() {
    let mut r = render(Script::default()).unwrap();
    let g = r.session(Some(LOCAL));
    r.frame(true, 0);
    assert!(matches!(r.cmd(SOON), Some(Cmd::Presented(p, 0)) if p == g));
    r.frame(false, 0);
    r.drawn_until(|d| d.iter().filter(|x| *x == "video").count() == 2);
    assert!(r.cmd(Duration::from_millis(100)).is_none(), "reported once");
    r.session(None);
    r.drawn_until(|d| d.last().is_some_and(|x| x == "waiting"));
}

/// Waits until the last thing drawn is `what`.
fn last_is(what: &str) -> impl Fn(&[String]) -> bool + '_ {
    move |d| d.last().is_some_and(|x| x == what)
}

/// A failed present is tried again until it works: the idle screen after a sender left or was
/// halted, and a decoded picture. Otherwise the previous sender's desktop stays up, since
/// nothing else may ever ask for a redraw.
#[test]
fn a_failed_present_is_tried_again() {
    let mut r = render(Script::default()).unwrap();
    let g = r.session(Some(LOCAL));
    r.frame(true, 0);
    assert!(matches!(r.cmd(SOON), Some(Cmd::Presented(p, 0)) if p == g));
    r.script.failing.store(1, Ordering::Release);
    r.session(None);
    let d = r.drawn_until(last_is("waiting"));
    assert!(d.ends_with(&["error".into(), "waiting".into()]), "{d:?}");

    let g = r.session(Some(LOCAL));
    r.script.failing.store(1, Ordering::Release);
    r.frame(true, 0);
    let d = r.drawn_until(last_is("video"));
    assert!(d.ends_with(&["error".into(), "video".into()]), "{d:?}");
    assert!(matches!(r.cmd(SOON), Some(Cmd::Presented(p, 0)) if p == g));

    r.script.failing.store(1, Ordering::Release);
    r.post(Work::Halt(g, "no decoder".into()));
    r.drawn_until(last_is("failed: no decoder"));
}

/// A present that keeps failing is retried at the idle pace, not in a spin, and then ends video
/// visibly: the window hides and the owner takes the receiver off the network.
#[test]
fn a_present_that_keeps_failing_ends_video() {
    let mut r = render(Script::default()).unwrap();
    let g = r.session(Some(LOCAL));
    r.frame(true, 0);
    assert!(matches!(r.cmd(SOON), Some(Cmd::Presented(p, 0)) if p == g));
    let t = Instant::now();
    r.script.failing.store(u32::MAX, Ordering::Release);
    r.session(None);
    match r.cmd(SOON) {
        Some(Cmd::Down(why)) => assert!(why.contains("presenting"), "{why}"),
        _ => panic!("video did not end"),
    }
    assert!(
        t.elapsed() >= Duration::from_millis(150),
        "{:?}",
        t.elapsed()
    );
    let errors = r.script.drawn().iter().filter(|d| *d == "error").count();
    assert_eq!(errors, 3);
}

/// A swap chain that stops taking frames while a sender is connected ends video, so the
/// receiver goes offline instead of freezing on the last picture. Without a sender (the PC may
/// be locked) it is left alone.
#[test]
fn a_swap_chain_that_takes_no_frame_ends_video() {
    let mut r = render(Script::default()).unwrap();
    let g = r.session(Some(LOCAL));
    r.frame(true, 0);
    assert!(matches!(r.cmd(SOON), Some(Cmd::Presented(p, 0)) if p == g));
    r.script.busy.store(u32::MAX, Ordering::Release);
    r.session(None);
    assert!(r.cmd(Duration::from_millis(3500)).is_none(), "no sender");
    r.session(Some(LOCAL));
    let t = Instant::now();
    match r.cmd(Duration::from_secs(5)) {
        Some(Cmd::Down(why)) => assert!(why.contains("took no frame"), "{why}"),
        _ => panic!("video did not end"),
    }
    assert!(
        t.elapsed() >= Duration::from_millis(2900),
        "{:?}",
        t.elapsed()
    );
}

/// A slow decode is not time the swap chain kept a frame waiting: one that is busy right after
/// it, and once more, is not stuck.
#[test]
fn a_slow_decode_does_not_count_as_a_stuck_swap_chain() {
    let mut r = render(Script::default()).unwrap();
    let g = r.session(Some(LOCAL));
    r.frame(true, 0);
    assert!(matches!(r.cmd(SOON), Some(Cmd::Presented(p, 0)) if p == g));
    r.script.decode_ms.store(3100, Ordering::Release);
    r.script.busy.store(2, Ordering::Release);
    r.frame(false, 0);
    assert!(
        !matches!(r.cmd(Duration::from_millis(4000)), Some(Cmd::Down(_))),
        "video ended"
    );
    assert_eq!(r.script.pictures.lock().unwrap().len(), 2);
}

/// While the window has no size (minimized), a swap chain that takes nothing is resting; the
/// count starts once it has a size again.
#[test]
fn a_minimized_window_does_not_count_as_a_stuck_swap_chain() {
    let mut r = render(Script::default()).unwrap();
    let g = r.session(Some(LOCAL));
    r.frame(true, 0);
    assert!(matches!(r.cmd(SOON), Some(Cmd::Presented(p, 0)) if p == g));
    let ui = r.script.ui.lock().unwrap().clone().unwrap();
    r.script.minimized.store(true, Ordering::Release);
    ui.resized.store(true, Ordering::Release);
    r.script.busy.store(u32::MAX, Ordering::Release);
    r.frame(false, 0);
    assert!(r.cmd(Duration::from_millis(3500)).is_none(), "minimized");
    r.script.minimized.store(false, Ordering::Release);
    match r.cmd(Duration::from_secs(5)) {
        Some(Cmd::Down(why)) => assert!(why.contains("took no frame"), "{why}"),
        _ => panic!("video did not end"),
    }
}

/// B takes over from A while A's sprite waits: B's sprite replaces it in the slot without a
/// wake-up of its own, so A's wake-up must find it and show it.
#[test]
fn a_sprite_that_replaces_the_last_senders_is_shown() {
    let r = render(Script::default()).unwrap();
    let a = r.session(Some(LOCAL));
    let img = || opendisplay_proto::control::CursorImg {
        nw: 0.1,
        nh: 0.1,
        ax: 0.0,
        ay: 0.0,
        png: String::new(),
    };
    let mut slot = r.shared.sprite.lock().unwrap();
    *slot = Some((a, img()));
    r.post(Work::Sprite);
    // The render thread has A's wake-up and waits for the slot.
    std::thread::sleep(Duration::from_millis(50));
    let b = r.session(Some(LOCAL));
    *slot = Some((b, img()));
    drop(slot);
    let t = Instant::now();
    while r.script.sprites.load(Ordering::Acquire) == 0 {
        assert!(t.elapsed() < SOON, "B's sprite was dropped");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The first picture of each loss epoch is reported, also after a decoder reset with no loss
/// in between, so the owner can tell a picture of the current epoch from a late older one.
#[test]
fn reports_the_first_picture_of_each_epoch() {
    let mut r = render(Script::default()).unwrap();
    let g = r.session(Some(LOCAL));
    r.frame(true, 3);
    assert!(matches!(r.cmd(SOON), Some(Cmd::Presented(p, 3)) if p == g));
    r.frame(false, 3);
    r.post(Work::Frame(owner::Frame {
        reset: true,
        ..r.au(true, 4)
    }));
    assert!(matches!(r.cmd(SOON), Some(Cmd::Presented(p, 4)) if p == g));
    r.frame(false, 4);
    r.drawn_until(|d| d.iter().filter(|x| *x == "video").count() == 4);
    assert!(
        r.cmd(Duration::from_millis(100)).is_none(),
        "once per epoch"
    );
}

/// Starting up waits a bounded time for the swap chain to take the idle screen: a busy moment is
/// fine, a swap chain that never takes a frame is not a working path.
#[test]
fn starting_needs_a_splash_on_screen() {
    let r = render(Script {
        busy: AtomicU32::new(20),
        ..Script::default()
    })
    .unwrap();
    assert_eq!(r.script.drawn()[0], "waiting", "on screen before ready");
    let failed = render(Script {
        busy: AtomicU32::new(u32::MAX),
        ..Script::default()
    });
    let why = failed.err().expect("started without a picture").to_string();
    assert!(why.contains("took no frame"), "{why}");
}

/// The commands until none follows for a while.
fn cmds(r: &mut Render) -> Vec<Cmd> {
    std::iter::from_fn(|| r.cmd(Duration::from_millis(300))).collect()
}

/// A decoder that takes frames but never gives a picture is left for the next path, and once no
/// path is left the sender is let go (Halt). Frames held back for a while are normal.
#[test]
fn a_decoder_without_pictures_is_left() {
    let mut r = render(Script {
        buffered: AtomicU32::new(10),
        ..Script::default()
    })
    .unwrap();
    let g = r.session(Some(LOCAL));
    for i in 0..30 {
        r.frame(i == 0, 0);
    }
    let got = cmds(&mut r);
    assert!(
        matches!(got[..], [Cmd::Presented(p, 0)] if p == g),
        "buffering is fine"
    );

    r.script.buffered.store(u32::MAX, Ordering::Release);
    let g = r.session(Some(LOCAL));
    for i in 0..200 {
        r.frame(i % 100 == 0, 0);
    }
    let got = cmds(&mut r);
    assert!(
        matches!(got[..2], [Cmd::Rehello, Cmd::DecodeLost(p)] if p == g),
        "next path"
    );
    assert!(r.shared.software_decode.load(Ordering::Acquire));
    match &got[2..] {
        [Cmd::Halt(p, why)] if *p == g => assert!(why.contains("no picture"), "{why}"),
        _ => panic!("no path left, yet no halt"),
    }
}

/// Keyframes that decode while every later frame fails make a broken path too: frames accepted
/// without a picture do not count as decoding.
#[test]
fn frames_that_fail_after_each_keyframe_leave_the_path() {
    let mut r = render(Script {
        buffered: AtomicU32::new(u32::MAX),
        error_every: AtomicU32::new(3),
        ..Script::default()
    })
    .unwrap();
    let g = r.session(Some(LOCAL));
    for _ in 0..3 {
        r.frame(true, 0);
        r.frame(false, 0);
        r.frame(false, 0);
    }
    let got = cmds(&mut r);
    let lost = got
        .iter()
        .filter(|c| matches!(c, Cmd::DecodeLost(p) if *p == g))
        .count();
    assert_eq!(lost, 3, "two losses, then the next path asks for an IDR");
    assert!(got.iter().any(|c| matches!(c, Cmd::Rehello)), "next path");
}

/// The session owner and the real render loop together, as the app runs them, with a sender
/// connected over loopback.
struct Live {
    script: Arc<Script>,
    shared: Arc<Shared>,
    cmd: tokio::sync::mpsc::UnboundedSender<Cmd>,
    owner: Option<owner::Owner>,
    sender: std::net::TcpStream,
    frames: opendisplay_proto::Deframer,
}

fn live(script: Script) -> Live {
    let _one = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let script = Arc::new(script);
    *NEXT.lock().unwrap() = Some(script.clone());
    let shared = Arc::new(Shared::default());
    let (cmd, cmds) = owner::channel();
    let (work, rx) = mpsc::channel();
    video::spawn("test".into(), None, cmd.clone(), shared.clone(), rx).unwrap();
    let hooks = owner::Hooks {
        hello: Box::new(|| crate::net::hello("test", (1920, 1080, 1.0), 60, (1920, 1080), 0)),
        alert: Box::new(|_| {}),
        advertise: Box::new(|_| {}),
    };
    let cfg = owner::Config {
        port: 0,
        cursor_udp: false,
        locked: false,
    };
    let owner = owner::spawn(cfg, hooks, cmds, shared.clone(), work).unwrap();
    let sender = std::net::TcpStream::connect((LOCAL, owner.addr.port())).unwrap();
    Live {
        script,
        shared,
        cmd,
        owner: Some(owner),
        sender,
        frames: opendisplay_proto::Deframer::for_sender(),
    }
}

impl Live {
    fn send(&mut self, aus: &[&[u8]]) {
        use std::io::Write;
        let wire: Vec<u8> = aus
            .iter()
            .flat_map(|au| opendisplay_proto::encode_frame(au))
            .collect();
        self.sender.write_all(&wire).unwrap();
    }

    /// The types of the messages the sender reads within `within`.
    fn types(&mut self, within: Duration) -> Vec<String> {
        use std::io::Read;
        let (t, mut got, mut buf) = (Instant::now(), Vec::new(), [0; 4096]);
        while let Some(left) = within.checked_sub(t.elapsed()) {
            while let Some(p) = self.frames.next_frame().unwrap() {
                let v: serde_json::Value = serde_json::from_slice(&p).unwrap();
                got.push(v["type"].as_str().unwrap_or_default().to_owned());
            }
            let wait = left.max(Duration::from_millis(1));
            self.sender.set_read_timeout(Some(wait)).unwrap();
            match self.sender.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => self.frames.push(&buf[..n]),
                Err(_) => {}
            }
        }
        got
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.cmd.send(Cmd::Quit(None));
        if let Some(o) = self.owner.take() {
            o.join();
        }
    }
}

/// The access units of the Linux receiver's test clip: an IDR, then P-frames.
fn clip() -> Vec<opendisplay_proto::video::AccessUnit> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../linux/testdata/clip-320x180-30.h264"
    );
    opendisplay_proto::video::access_units(&std::fs::read(path).unwrap())
}

/// A decoder that holds one picture back still has one from before a full queue when the IDR
/// asked for arrives. That picture must not pass for the IDR's: the IDR starts on a fresh
/// decoder, so the receiver keeps asking until a picture from after the loss is up.
#[test]
fn a_picture_from_before_a_full_queue_does_not_end_the_recovery() {
    let mut l = live(Script {
        delayed: AtomicBool::new(true),
        decode_ms: AtomicU32::new(150),
        ..Script::default()
    });
    let clip = clip();
    let (idr, p) = (&clip[0].annexb[..], |i: usize| &clip[1 + i].annexb[..]);
    assert!(clip[0].is_idr);
    // The decoder takes the IDR and is slow: the queue fills and the next frame does not fit.
    let mut slow = vec![idr];
    slow.extend((0..=owner::QUEUE).map(p));
    l.send(&slow);
    let t = Instant::now();
    while l.shared.link().drops == 0 {
        assert!(t.elapsed() < SOON, "nothing dropped");
        std::thread::sleep(Duration::from_millis(5));
    }
    l.script.decode_ms.store(0, Ordering::Release);
    while l.shared.queued.load(Ordering::Acquire) > 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(l.types(Duration::from_millis(300)).contains(&"kf".into()));
    let before = l.script.fed.load(Ordering::Acquire);
    l.send(&[idr]);
    let quiet = l.types(Duration::from_millis(2300));
    assert!(quiet.contains(&"kf".into()), "recovery ended: {quiet:?}");
    l.send(&[idr]);
    let recovered = before + 1;
    let t = Instant::now();
    while l.script.pictures.lock().unwrap().last() != Some(&recovered) {
        assert!(
            t.elapsed() < SOON,
            "{:?}",
            l.script.pictures.lock().unwrap()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A slow first frame after decoder creation is a one-off stall, not a reason to drop a 60 fps
/// stream, ask for a keyframe, and rebuild the decoder into the same stall again (#629).
#[test]
fn a_slow_first_frame_fits_in_the_queue() {
    let mut l = live(Script {
        decode_ms: AtomicU32::new(150),
        ..Script::default()
    });
    let clip = clip();
    let (idr, p) = (&clip[0].annexb[..], |i: usize| &clip[1 + i].annexb[..]);
    l.send(&[idr]);
    // 60 fps frames arrive every 16 ms while the first decode takes 150 ms; with the old
    // three-frame queue the fourth P-frame would be dropped.
    for i in 0..4 {
        std::thread::sleep(Duration::from_millis(16));
        l.send(&[p(i)]);
    }
    let t = Instant::now();
    while l.shared.link().drops == 0 && l.script.fed.load(Ordering::Acquire) < 1 {
        assert!(t.elapsed() < SOON, "first frame did not decode");
        std::thread::sleep(Duration::from_millis(5));
    }
    l.script.decode_ms.store(0, Ordering::Release);
    let t = Instant::now();
    while l.script.fed.load(Ordering::Acquire) < 5 && l.shared.link().drops == 0 {
        assert!(t.elapsed() < SOON, "queued frames did not decode");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        l.shared.link().drops,
        0,
        "slow first frame overflowed the queue"
    );
    assert_eq!(l.script.fed.load(Ordering::Acquire), 5);
    let quiet = l.types(Duration::from_millis(200));
    assert!(!quiet.contains(&"kf".into()), "rebuild asked: {quiet:?}");
}

/// A frame dropped and the IDR after it in one read, with room for the IDR by then: no request
/// went out for the drop, and a decoder that holds the IDR's picture back shows nothing of the
/// new epoch. The receiver still asks again while the sender is quiet.
#[test]
fn an_idr_that_fits_after_a_drop_in_the_same_read_is_still_followed_up() {
    let mut l = live(Script {
        delayed: AtomicBool::new(true),
        ..Script::default()
    });
    let clip = clip();
    let (idr, p) = (&clip[0].annexb[..], |i: usize| &clip[1 + i].annexb[..]);
    let wait = |what: &str, cond: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !cond() {
            assert!(t.elapsed() < SOON, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    // A picture of the first epoch is up: no request is due.
    l.send(&[idr, p(0)]);
    wait("first picture", &|| {
        !l.script.pictures.lock().unwrap().is_empty()
    });
    std::thread::sleep(Duration::from_millis(50));
    // One P-frame in the slow decoder, then a full queue waiting behind it.
    l.script.decode_ms.store(300, Ordering::Release);
    l.send(&[p(1)]);
    std::thread::sleep(Duration::from_millis(50));
    let waiting: Vec<&[u8]> = (2..2 + owner::QUEUE).map(p).collect();
    l.send(&waiting);
    wait("queue full", &|| {
        l.shared.queued.load(Ordering::Acquire) == owner::QUEUE
    });
    // The owner drops the next P-frame, then stops at the cursor image until the decoder took the
    // next frame.
    let held = l.shared.sprite.lock().unwrap();
    let img = br#"{"type":"cursorImg","nw":0.1,"nh":0.1,"ax":0.0,"ay":0.0,"png":"iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAYAAABzenr0AAAAYElEQVR42u3XMQrAQAwDQf3/0wopDw5CEuzVgRfcD+osSRZcBMADIBGmERmAOwqRA6AQC4BA5AG6EVtAJyIX0IXIBnQgHgHViDMAlYgvACOAqhVeASoQ/nE4AP8ppun8LqWZ+xMAOnehAAAAAElFTkSuQmCC"}"#;
    let mut burst = opendisplay_proto::encode_frame(p(2 + owner::QUEUE));
    burst.extend(opendisplay_proto::encode_frame(img));
    burst.extend(opendisplay_proto::encode_frame(idr));
    std::io::Write::write_all(&mut l.sender, &burst).unwrap();
    wait("room", &|| {
        l.shared.queued.load(Ordering::Acquire) < owner::QUEUE
    });
    drop(held);
    l.script.decode_ms.store(0, Ordering::Release);
    let quiet = l.types(Duration::from_millis(2300));
    assert_eq!(l.shared.link().drops, 1, "the IDR fitted");
    assert!(quiet.contains(&"kf".into()), "recovery stalled: {quiet:?}");
}
