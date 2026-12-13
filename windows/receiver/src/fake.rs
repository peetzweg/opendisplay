//! Stand-ins for the Win32 modules the render loop uses (`mf`, `monitor`, `present`, `window`),
//! so the real loop in [`crate::video`] runs in tests on any OS. A test describes the decoder and
//! the swap chain in a [`Script`], drives the loop with [`Work`] like the session owner does, and
//! reads the [`Cmd`]s it sends back and what it drew. The Windows CI job runs none of this; the
//! native modules there are only type-checked by these tests' callers.

use crate::owner::{self, Cmd, Shared, Work};
use crate::video;
use std::io;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU32, Ordering};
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
    /// The next this many presents find the swap chain busy (`u32::MAX`: for good).
    pub busy: AtomicU32,
    /// The next this many presents fail (`u32::MAX`: for good).
    pub failing: AtomicU32,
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

    pub struct Frame;

    impl Frame {
        pub fn size(&self) -> (u32, u32) {
            (320, 180)
        }
    }

    pub struct Decoder {
        script: Arc<Script>,
        taken: u32,
    }

    impl Decoder {
        pub fn new(gpu: &Gpu, _software: bool) -> Result<Self, String> {
            Ok(Self {
                script: gpu.0.clone(),
                taken: 0,
            })
        }

        pub fn decode(&mut self, _annexb: &[u8]) -> Result<Option<Frame>, String> {
            use std::sync::atomic::Ordering::Acquire;
            self.taken = self.taken.saturating_add(1);
            let every = self.script.error_every.load(Acquire);
            if every > 0 && self.taken.is_multiple_of(every) {
                return Err("decode failed".into());
            }
            Ok((self.taken > self.script.buffered.load(Acquire)).then_some(Frame))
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
                Some(_) => "video".into(),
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
            Ok(true)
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
        Ok(Arc::default())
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
        self.post(Work::Frame(owner::Frame {
            generation: self.shared.generation(),
            annexb: vec![0, 0, 0, 1, if is_idr { 0x65 } else { 0x41 }],
            is_idr,
            epoch,
            cap: None,
            net_ms: None,
        }));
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

/// The first picture of each loss epoch is reported, also after a decoder reset with no loss
/// in between, so the owner can tell a picture of the current epoch from a late older one.
#[test]
fn reports_the_first_picture_of_each_epoch() {
    let mut r = render(Script::default()).unwrap();
    let g = r.session(Some(LOCAL));
    r.frame(true, 3);
    assert!(matches!(r.cmd(SOON), Some(Cmd::Presented(p, 3)) if p == g));
    r.frame(false, 3);
    r.post(Work::ResetDecoder(g));
    r.frame(true, 4);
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
