// The sender's side of the input portal as a state machine (PROTOCOL.md
// 6.8): is the pointer home or away on the receiving Mac's desktop, what
// happens to each mouse and keyboard event, and when control comes back.
// Pure: no system calls, so every way home is unit tested. PortalCapture
// feeds it events from the tap and carries out what it decides.

import CoreGraphics
import Foundation

struct PortalSender {
    /// A mouse or keyboard event, reduced to what the portal needs.
    enum Event {
        /// The pointer moved with no button held.
        case move(location: CGPoint, dx: Double, dy: Double)
        case drag(dx: Double, dy: Double)
        case button(number: Int, down: Bool, clicks: Int)
        case scroll(dx: Int, dy: Int, pixels: Bool)
        case key(code: Int, down: Bool, repeated: Bool)
        /// A modifier key went down or up; the flags say which way.
        case modifier(code: Int)
        case gesture(PortalWire.Gesture, phase: PortalWire.GesturePhase,
                     value: Double, velocity: Double, inverted: Bool)
        /// Fingers on the trackpad that are no gesture the portal carries.
        case touch
    }

    enum Change: Equatable {
        /// The pointer went out to the receiver's desktop.
        case left(over: PortalWire.Edge)
        /// It is back; `landing` is where to put it, when the receiver said.
        case home(reason: String, landing: CGPoint?)
        /// It would have left, but secure input holds the keyboard here.
        case heldBySecureInput
    }

    struct Outcome: Equatable {
        /// Let this Mac's apps have the event.
        var deliver = true
        var messages: [PortalWire.InputMessage] = []
        var change: Change?
    }

    /// The receiver beats every 0.5 s while it is being driven. Three missed
    /// beats and the pointer comes home: the receiver may be hung with its
    /// socket still open.
    static let heartbeatTimeout: TimeInterval = 1.5
    /// The first beat is the receiver's answer to `portalLeave` and comes
    /// at once; without it nobody is driving the pointer over there.
    static let answerTimeout: TimeInterval = 0.5
    /// After a visit the receiver turned away (nothing beyond the edge at
    /// that spot), that long before the next try: pushing on would hide and
    /// show the cursor at the mouse's rate.
    static let bounceBackoff: TimeInterval = 1
    /// Control-Option-Command-Escape: the way home that needs nothing from
    /// the receiver.
    static let escapeKey = 53
    static let escapeFlags: CGEventFlags = [.maskControl, .maskAlternate, .maskCommand]

    private static let modifiers: CGEventFlags =
        [.maskShift, .maskControl, .maskAlternate, .maskCommand, .maskSecondaryFn]

    private var detector = PortalEdgeDetector()
    private(set) var away = false
    private var travel = CGPoint.zero
    private var sequence: UInt64 = 0
    private var lastAlive: TimeInterval = 0
    private var answered = false
    private var bouncedUntil: TimeInterval = 0
    /// Keys that went down while away. The release of any other key belongs
    /// to this Mac: it went down here before the pointer left.
    private var keysDown: Set<Int> = []
    /// Modifiers already held when the pointer left. They stay this Mac's
    /// until released.
    private var heldAtLeave = CGEventFlags()

    var edges: Set<PortalWire.Edge> { detector.edges }
    /// The pointer at an open edge while it is home and may push out.
    func push(at now: TimeInterval) -> PortalEdgeDetector.PushState? {
        away || now < bouncedUntil ? nil : detector.push
    }

    // MARK: - Events from the tap

    /// - Parameters:
    ///   - flags: the keyboard's modifier flags with the event.
    ///   - bounds: the virtual display, in global display coordinates.
    ///   - secureInput: whether a password field (or Terminal's Secure
    ///     Keyboard Entry) holds the keyboard. Keystrokes then reach no tap,
    ///     so the keyboard could not follow the pointer and the escape
    ///     shortcut would be dead: the pointer stays home. Asked only at the
    ///     push out; `tick` watches it while away.
    ///   - isDesktop: whether the sender has a display at a point.
    mutating func handle(_ event: Event, flags: CGEventFlags, now: TimeInterval, bounds: CGRect,
                         secureInput: () -> Bool, isDesktop: (CGPoint) -> Bool) -> Outcome {
        guard away else {
            guard case let .move(location, dx, dy) = event, now >= bouncedUntil,
                  let edge = detector.crossing(at: location, dx: dx, dy: dy, in: bounds,
                                               now: now, isDesktop: isDesktop) else { return Outcome() }
            guard !secureInput() else { return Outcome(change: .heldBySecureInput) }
            away = true
            travel = .zero
            lastAlive = now
            answered = false
            keysDown = []
            heldAtLeave = flags.intersection(Self.modifiers)
            let leave = message(.leave(at: PortalEdgeDetector.normalized(location, in: bounds),
                                       edge: edge), flags: flags)
            return Outcome(deliver: false, messages: [leave], change: .left(over: edge))
        }
        if let lost = check(now: now) { return lost }
        switch event {
        case let .move(_, dx, dy), let .drag(dx, dy):
            travel.x += dx
            travel.y += dy
            return forward(.move, flags)
        case let .button(number, down, clicks):
            return forward(.button(number: number, down: down, clicks: clicks), flags)
        case let .scroll(dx, dy, pixels):
            guard dx != 0 || dy != 0 else { return Outcome(deliver: false) }
            return forward(.scroll(dx: dx, dy: dy, pixels: pixels), flags)
        case let .key(code, down, repeated):
            if code == Self.escapeKey, flags.isSuperset(of: Self.escapeFlags) {
                guard down else { return Outcome(deliver: false) }
                var outcome = comeHome("escape shortcut")
                outcome.deliver = false
                return outcome
            }
            // A key that went down on this Mac stays this Mac's: its
            // auto-repeat and its release are not the receiver's.
            if down, !repeated {
                keysDown.insert(code)
            } else if down ? !keysDown.contains(code) : keysDown.remove(code) == nil {
                return Outcome()
            }
            return forward(.key(code: code, down: down, modifier: false, repeated: repeated), flags)
        case let .modifier(code):
            let released = heldAtLeave.subtracting(flags)
            if !released.isEmpty {
                heldAtLeave.subtract(released)
                return Outcome()
            }
            return forward(.key(code: code, down: true, modifier: true, repeated: false), flags)
        case let .gesture(gesture, phase, value, velocity, inverted):
            return forward(.gesture(gesture, phase: phase, value: value, velocity: velocity,
                                    inverted: inverted), flags)
        case .touch:
            // The fingers are busy on the other Mac: this Mac's Dock and
            // apps must not act on them as well.
            return Outcome(deliver: false)
        }
    }

    /// Between events: a hung receiver must not keep the pointer until the
    /// user happens to move the mouse, and secure input turning on while
    /// away takes the keyboard (and the escape shortcut) with it.
    mutating func tick(now: TimeInterval, secureInput: Bool) -> Outcome {
        guard away else { return Outcome() }
        if let lost = check(now: now) { return lost }
        return secureInput ? comeHome("secure input holds the keyboard on this Mac") : Outcome()
    }

    private mutating func check(now: TimeInterval) -> Outcome? {
        guard now - lastAlive > (answered ? Self.heartbeatTimeout : Self.answerTimeout) else {
            return nil
        }
        return comeHome(answered ? "no heartbeat from the receiver" : "no answer from the receiver")
    }

    // MARK: - From the receiver and the session

    mutating func setEdges(_ edges: Set<PortalWire.Edge>) -> Outcome {
        detector.edges = edges
        return edges.isEmpty ? close("receiver closed the portal") : Outcome()
    }

    /// The virtual display changed: where the pointer was on the old one
    /// says nothing about the new one.
    mutating func forgetPointer() {
        detector.forgetPointer()
    }

    mutating func alive(now: TimeInterval) {
        lastAlive = now
        answered = true
    }

    /// The receiver's cursor is back in the video at a normalized point, or
    /// the receiver turned the visit away. `isDesktop` as in `handle`.
    mutating func enter(at normalized: CGPoint, bounds: CGRect, now: TimeInterval,
                        isDesktop: (CGPoint) -> Bool = { _ in false }) -> Outcome {
        guard away else { return Outcome() }
        if !answered { bouncedUntil = now + Self.bounceBackoff }
        let landing = PortalEdgeDetector.landing(normalized, in: bounds)
        // Where it lands is near the edge it came through: `push` says
        // which, before the first move.
        if answered, let landing {
            _ = detector.crossing(at: landing, dx: 0, dy: 0, in: bounds, now: now, isDesktop: isDesktop)
        }
        return comeHome(answered ? "re-entered the display" : "nothing beyond that edge",
                        landing: landing, tell: false)
    }

    /// The connection, the virtual display or the tap is gone.
    mutating func close(_ reason: String) -> Outcome {
        away ? comeHome(reason) : Outcome()
    }

    // MARK: -

    private mutating func comeHome(_ reason: String, landing: CGPoint? = nil,
                                   tell: Bool = true) -> Outcome {
        away = false
        keysDown = []
        heldAtLeave = []
        return Outcome(messages: tell ? [message(.cancel, flags: [])] : [],
                       change: .home(reason: reason, landing: landing))
    }

    private mutating func forward(_ input: PortalWire.Input, _ flags: CGEventFlags) -> Outcome {
        Outcome(deliver: false, messages: [message(input, flags: flags)])
    }

    private mutating func message(_ input: PortalWire.Input,
                                  flags: CGEventFlags) -> PortalWire.InputMessage {
        sequence += 1
        return PortalWire.InputMessage(input: input, sequence: sequence, travel: travel,
                                       flags: flags.subtracting(heldAtLeave).rawValue)
    }
}
