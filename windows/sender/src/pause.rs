//! What the pipeline does while Windows is locked or shows a secure prompt
//! (UAC, Ctrl+Alt+Del). Desktop Duplication cannot see that desktop and the
//! receiver would keep showing the last desktop image, so the stream pauses
//! on a black keyframe while the link stays up. No Windows API, so it
//! unit-tests anywhere.

/// The pipeline's next step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Capture and encode the desktop.
    Stream,
    /// Stop capturing and send one black keyframe at the stream size.
    Blank,
    /// Paused, nothing to send: wait and look again.
    Wait,
    /// Back from a pause: rebuild capture and start with a keyframe.
    Resume,
}

#[derive(Debug, Default)]
pub struct Pause {
    paused: bool,
}

impl Pause {
    /// `locked`: whether Windows shows the lock screen or a secure prompt.
    /// `keyframe_wanted`: the receiver asked for one (`kf`), or a new stream
    /// starts; while paused it gets the black one again.
    pub fn step(&mut self, locked: bool, keyframe_wanted: bool) -> Step {
        match (self.paused, locked) {
            (false, false) => Step::Stream,
            (false, true) => {
                self.paused = true;
                Step::Blank
            }
            (true, true) if keyframe_wanted => Step::Blank,
            (true, true) => Step::Wait,
            (true, false) => {
                self.paused = false;
                Step::Resume
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Pause, Step};

    #[test]
    fn streams_while_unlocked() {
        let mut p = Pause::default();
        assert_eq!(p.step(false, true), Step::Stream);
        assert_eq!(p.step(false, false), Step::Stream);
    }

    #[test]
    fn one_black_keyframe_on_lock_then_waits() {
        let mut p = Pause::default();
        p.step(false, false);
        assert_eq!(p.step(true, false), Step::Blank);
        assert_eq!(p.step(true, false), Step::Wait);
        assert_eq!(p.step(true, false), Step::Wait);
    }

    #[test]
    fn a_keyframe_request_while_locked_gets_black_again() {
        let mut p = Pause::default();
        p.step(true, false);
        assert_eq!(p.step(true, true), Step::Blank);
        assert_eq!(p.step(true, false), Step::Wait);
    }

    #[test]
    fn a_stream_that_starts_locked_is_black_first() {
        let mut p = Pause::default();
        assert_eq!(p.step(true, true), Step::Blank);
    }

    #[test]
    fn unlock_resumes_once() {
        let mut p = Pause::default();
        p.step(true, false);
        assert_eq!(p.step(false, false), Step::Resume);
        assert_eq!(p.step(false, false), Step::Stream);
        // Locked again: black again.
        assert_eq!(p.step(true, false), Step::Blank);
    }
}
