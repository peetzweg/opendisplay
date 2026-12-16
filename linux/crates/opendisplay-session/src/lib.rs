//! Sans-I/O session state machines for both OpenDisplay roles.
//!
//! Neither [`receiver::ReceiverSession`] nor [`sender::SenderSession`] owns a
//! socket, a timer, a decoder or an encoder. The host feeds them events
//! (bytes arrived, time passed, decoder lost sync, an encoded frame is ready)
//! and executes the actions they return (write these bytes, reset the decoder,
//! decode this access unit, make the next frame an IDR, close). That keeps the
//! protocol logic testable on any machine and shared between the Linux
//! binaries and any future receiver or sender.
//!
//! Section references are to `PROTOCOL.md`.

pub mod clock;
pub mod cursor;
pub mod desktop;
pub mod receiver;
pub mod sender;

use std::collections::HashSet;
use std::time::Duration;

/// The host's view of time at the moment an event is handled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Now {
    /// Monotonic time since an arbitrary origin (e.g. process start).
    pub mono: Duration,
    /// Milliseconds since the Unix epoch on this machine's wall clock, as the
    /// protocol's `t`/`mt`/`cap`/`snd` fields want it (§6, §8.1).
    pub wall_ms: f64,
}

impl Now {
    pub fn new(mono: Duration, wall_ms: f64) -> Self {
        Self { mono, wall_ms }
    }
}

/// Warnings already given on this connection, each given once. Bounded: a warning can quote what
/// the peer sent (an unknown `type`, a parse error), so endless distinct junk must grow neither
/// memory nor the host's log. Past [`Warned::MAX`] distinct warnings the rest are dropped.
#[derive(Debug, Default)]
pub(crate) struct Warned(HashSet<String>);

impl Warned {
    pub(crate) const MAX: usize = 64;
    /// Longest warning kept, in bytes; longer ones are cut and marked.
    pub(crate) const LEN: usize = 200;

    /// `msg`, cut to [`Warned::LEN`], unless it was already given or the budget is spent.
    pub(crate) fn first(&mut self, mut msg: String) -> Option<String> {
        if msg.len() > Self::LEN {
            let mut end = Self::LEN;
            while !msg.is_char_boundary(end) {
                end -= 1;
            }
            msg.truncate(end);
            msg.push_str("...");
        }
        (self.0.len() < Self::MAX && self.0.insert(msg.clone())).then_some(msg)
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

/// Why a session decided the connection is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseReason {
    /// No bytes from the peer for longer than the liveness window (§8.2).
    Timeout,
    /// The byte stream is unrecoverable (§3).
    Framing(opendisplay_proto::FramingError),
    /// The peer said goodbye (`closing`, or the sender declared the pairing unsupported).
    Peer(String),
}

/// Both official apps send theirs every 2 s (§8.2).
pub const PING_INTERVAL: Duration = Duration::from_secs(2);
/// Both official apps treat > 5 s of silence as death (§8.2).
pub const LIVENESS_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(test)]
mod tests {
    use super::Warned;

    #[test]
    fn warnings_are_given_once_and_bounded() {
        let mut w = Warned::default();
        assert_eq!(w.first("a".into()).as_deref(), Some("a"));
        assert_eq!(w.first("a".into()), None, "once");
        let long = format!("unknown control type `{}`", "\u{e9}".repeat(1000));
        let cut = w.first(long.clone()).unwrap();
        assert!(
            cut.len() <= Warned::LEN + 3 && cut.ends_with("..."),
            "{cut}"
        );
        assert_eq!(w.first(long), None, "a long one is still given once");
        for i in 0..1000 {
            w.first(format!("unknown control type `x{i}`"));
        }
        assert_eq!(w.0.len(), Warned::MAX, "no more than the budget is kept");
        assert_eq!(w.first("b".into()), None, "nothing new past it");
        w.clear();
        assert_eq!(
            w.first("b".into()).as_deref(),
            Some("b"),
            "a new connection starts over"
        );
    }
}
