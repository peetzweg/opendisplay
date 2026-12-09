import Foundation

/// Tells the scene-activation bounce of a lock apart from a real return.
///
/// On iOS 27 (iPhone 11 Pro Max), locking with the side button reports the
/// scene `.inactive` → `.active` → `.background` within ~0.15 s of
/// `protectedDataWillBecomeUnavailable`. Treated as a return, that `.active`
/// re-arms the listener the lock just took down, the Mac's wake redial gets
/// in and rebuilds its display for a locked phone. A real wake and unlock
/// takes well over `window`; one that is faster is caught by `recheckAfter`.
struct LockBounce {
    static let window: TimeInterval = 1.5

    private(set) var lockedAt: Date?

    mutating func deviceWillLock(at now: Date = Date()) {
        lockedAt = now
    }

    /// A real return (an unlock notification, or a scene activation outside
    /// the window) ends the lock.
    mutating func didReturn() {
        lockedAt = nil
    }

    /// True for a scene activation inside the window after a lock.
    func isBounce(at now: Date = Date()) -> Bool {
        guard let lockedAt else { return false }
        return now.timeIntervalSince(lockedAt) < Self.window
    }

    /// When an ignored activation should be checked again: a very quick
    /// real unlock is still active once the window has passed.
    func recheckAfter(at now: Date = Date()) -> TimeInterval {
        guard let lockedAt else { return 0 }
        return max(0, Self.window - now.timeIntervalSince(lockedAt))
    }
}
