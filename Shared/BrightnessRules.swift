import Foundation

// Backlight control (PROTOCOL.md 6.9): the rules both ends follow, kept free
// of UIKit, AppKit and timers so they can be tested. The owners supply the
// clock and schedule the follow-up calls.

/// Newest-wins pacing for levels: at most one value per `interval`, and the
/// last value of a burst always goes out. A slider drag must not queue every
/// step behind video frames, which share the control stream (PROTOCOL.md 6.3).
struct BrightnessPacer {
    let interval: TimeInterval
    /// Skip a value equal to the last one sent. Right for reports (the level
    /// did not change), wrong for sets (the receiver may have moved since).
    let skipsRepeats: Bool
    private(set) var lastSent: Double?
    private var lastSentAt: TimeInterval?
    private(set) var pending: Double?

    init(interval: TimeInterval, skipsRepeats: Bool) {
        self.interval = interval
        self.skipsRepeats = skipsRepeats
    }

    /// A new value. Returns it when it may go out now; otherwise it waits as
    /// `pending`, replacing any older one, until `deadline`.
    mutating func offer(_ value: Double, now: TimeInterval) -> Double? {
        if let lastSentAt, now - lastSentAt < interval {
            pending = value
            return nil
        }
        pending = nil
        return send(value, now: now)
    }

    /// When the pending value is due; nil when nothing waits.
    var deadline: TimeInterval? {
        guard pending != nil, let lastSentAt else { return nil }
        return lastSentAt + interval
    }

    /// Called at `deadline`: the pending value, if one should still go out.
    mutating func fire(now: TimeInterval) -> Double? {
        guard let value = pending else { return nil }
        pending = nil
        return send(value, now: now)
    }

    /// A new connection: nothing has been sent on it.
    mutating func reset() {
        lastSent = nil
        lastSentAt = nil
        pending = nil
    }

    private mutating func send(_ value: Double, now: TimeInterval) -> Double? {
        if skipsRepeats, value == lastSent { return nil }
        lastSent = value
        lastSentAt = now
        return value
    }
}

/// The receiver's hold on its own backlight. The device's level belongs to
/// the person holding it: the sender's level applies only while its session
/// lasts and the app is in front, and the device's own level comes back
/// after. Every method that returns a level wants it applied to the screen
/// now; the shell reports what the screen then does.
struct BacklightHold {
    /// How long a lost or replaced connection has to come back with a level
    /// before the device's own level returns. Long enough for a WiFi redial,
    /// so a short drop does not flash the screen.
    static let reconnectGrace: TimeInterval = 5
    /// Screen levels this close to the last one applied are the hold's own
    /// doing, not a choice made on the device (the screen rounds).
    static let tolerance = 0.01

    /// The device's level from before the sender's first set.
    private(set) var ownLevel: Double?
    /// The sender's level while the hold lasts; nil when not holding.
    private(set) var senderLevel: Double?
    /// When a lost or replaced connection's grace runs out, if one is running.
    private(set) var restoreDeadline: TimeInterval?
    private(set) var foreground = true
    private var lastApplied: Double?

    var isHolding: Bool { senderLevel != nil }

    /// The sender asked for `level`; `screen` is the level now.
    mutating func senderSet(_ level: Double, screen: Double) -> Double? {
        restoreDeadline = nil
        if senderLevel == nil { ownLevel = screen }
        senderLevel = level
        return foreground ? applied(level) : nil
    }

    /// The sender asked for reports and sent no level: it has none for this
    /// device, so a hold left from the previous connection ends now.
    mutating func senderAskedForReports() -> Double? {
        restoreDeadline == nil ? nil : end()
    }

    /// The screen's level changed, by this hold or by someone else.
    mutating func screenChanged(to level: Double) {
        if let lastApplied, abs(level - lastApplied) <= Self.tolerance { return }
        guard senderLevel != nil else { return }
        if foreground {
            // Picked on the device (Control Center, auto-brightness): theirs
            // now. The next set from the sender starts a new hold.
            release()
        } else {
            // Changed in another app: that is the level to give back.
            ownLevel = level
        }
    }

    mutating func enteredBackground() -> Double? {
        foreground = false
        guard senderLevel != nil, let ownLevel else { return nil }
        return applied(ownLevel)
    }

    /// Back in front; `screen` is the level now. Back from the background,
    /// that is the device's own level: a suspended app hears of no change
    /// made in another app meanwhile.
    mutating func becameActive(screen: Double) -> Double? {
        if !foreground, senderLevel != nil { ownLevel = screen }
        foreground = true
        guard let senderLevel else { return nil }
        return applied(senderLevel)
    }

    /// The connection was lost or another one replaced it. Returns the
    /// deadline to call `graceExpired` at, if a grace started.
    mutating func connectionChanged(now: TimeInterval) -> TimeInterval? {
        guard senderLevel != nil, restoreDeadline == nil else { return nil }
        restoreDeadline = now + Self.reconnectGrace
        return restoreDeadline
    }

    /// The grace that ran out was started for `deadline`; a set since then
    /// cancelled it, and a newer one is not due yet.
    mutating func graceExpired(_ deadline: TimeInterval) -> Double? {
        guard restoreDeadline == deadline else { return nil }
        return end()
    }

    /// The session is over for good (locked, quit). The device's own level,
    /// unless it is already on screen.
    mutating func end() -> Double? {
        let restore = senderLevel != nil && foreground ? ownLevel : nil
        release()
        guard let restore else { return nil }
        return applied(restore)
    }

    private mutating func release() {
        senderLevel = nil
        ownLevel = nil
        restoreDeadline = nil
    }

    private mutating func applied(_ level: Double) -> Double {
        lastApplied = level
        return level
    }
}
