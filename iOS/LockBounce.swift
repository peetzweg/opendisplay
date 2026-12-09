import Foundation

/// Tells the scene-activation bounce of a lock apart from a real return.
///
/// On iOS 27 (iPhone 11 Pro Max), locking with the side button reports the
/// scene `.inactive` → `.active` → `.background` within ~0.15 s of
/// `protectedDataWillBecomeUnavailable`. Treated as a return, that `.active`
/// re-arms the listener the lock just took down, the Mac's wake redial gets
/// in and rebuilds its display for a locked phone. A real wake and unlock
/// takes well over `window`; one that is faster is caught by `recheckAfter`.
///
/// Times are monotonic seconds (`systemUptime`), so a wall-clock change
/// while locked cannot stretch or invert the window.
struct LockBounce {
    static let window: TimeInterval = 1.5

    static func now() -> TimeInterval { ProcessInfo.processInfo.systemUptime }

    private(set) var lockedAt: TimeInterval?

    mutating func deviceWillLock(at now: TimeInterval = LockBounce.now()) {
        lockedAt = now
    }

    /// A real return (an unlock notification, or a scene activation outside
    /// the window) ends the lock.
    mutating func didReturn() {
        lockedAt = nil
    }

    /// True for a scene activation inside the window after a lock.
    func isBounce(at now: TimeInterval = LockBounce.now()) -> Bool {
        guard let lockedAt else { return false }
        let elapsed = now - lockedAt
        return elapsed >= 0 && elapsed < Self.window
    }

    /// When an ignored activation should be checked again: a very quick
    /// real unlock is still active once the window has passed.
    func recheckAfter(at now: TimeInterval = LockBounce.now()) -> TimeInterval {
        guard let lockedAt else { return 0 }
        return min(Self.window, max(0, Self.window - (now - lockedAt)))
    }
}
