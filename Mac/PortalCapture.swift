// The sender's half of the input portal (PROTOCOL.md 6.8), the part that
// touches the system. PortalSender decides; this file feeds it events from
// its event taps and carries out its decisions.
//
// A Mac receiver's video window is a portal. While the pointer is on the
// virtual display nothing changes: this Mac owns the cursor. Push it past
// an outer edge of the virtual display and this Mac's mouse and keyboard
// are forwarded instead, so the receiving Mac's own cursor carries on from
// the window's edge across its desktop. When that cursor comes back into
// the video, the receiver hands control back.
//
// Taps sit in the system's input path, so they are kept as small as the
// job allows: none without an offer from a receiver on the direct cable,
// one that sees only pointer moves while the pointer is home, and the two
// that see buttons, scrolling and keys, and trackpad gestures, only while
// it is away.

import AppKit
import ApplicationServices
import Carbon.HIToolbox
import CoreGraphics
import Foundation
import Network

final class PortalCapture {
    private let lock = NSLock()
    private var session = PortalSender()
    private var displayID: CGDirectDisplayID = 0
    private var connection: NWConnection?
    private var ready = false
    private var stopped = false

    /// Sees pointer moves: finds the push out, and the travel while away.
    private var moveTap: CFMachPort?
    /// Sees everything else, only while away.
    private var inputTap: CFMachPort?
    /// Sees trackpad gestures, on and off with the input tap. Its own tap
    /// because it sits earlier: measured, the Dock still acts on a swipe
    /// that only a session tap swallowed. The portal works without it;
    /// gestures then stay on this Mac.
    private var gestureTap: CFMachPort?
    // What each tap was last switched to. A tap is only ever switched when
    // that changes: macOS answers every switch-off with a "disabled"
    // notice to the callback, and switching in reply would never end.
    private var moveTapOn = false
    private var inputTapOn = false
    private var runLoop: CFRunLoop?
    private var tapThreadRunning = false
    /// Not before this: a refused tap is not asked for twice a second.
    private var tapRetryAt: TimeInterval = 0
    /// The watchdog's next look. Read and written on its queue only.
    private var probeAt: TimeInterval = 0
    private var watchdog: DispatchSourceTimer?
    private let watchdogQueue = DispatchQueue(label: "sender.portal", qos: .userInteractive)

    /// The edge's answer to a push, drawn on the virtual display.
    private let lip = PortalPushLip()
    private var lipShown = false

    private var leftAt: TimeInterval = 0
    private var secureInputLogged = false
    private var tapsRefusedLogged = false

    // MARK: - Session state, from MacSender

    /// The virtual display the portal belongs to; 0 while there is none.
    func setDisplay(_ id: CGDirectDisplayID) {
        lock.lock(); defer { lock.unlock() }
        if id != displayID { session.forgetPointer() }
        displayID = id
        if id == 0 { applyLocked(session.close("virtual display gone")) }
        postLipLocked()
        syncTapsLocked()
    }

    /// The session's connection and whether it carries traffic. An offer
    /// belongs to the connection it arrived on: a new one starts closed.
    func setLink(_ connection: NWConnection?, ready: Bool) {
        lock.lock(); defer { lock.unlock() }
        let replaced = connection !== self.connection
        if replaced || !ready { applyLocked(session.close("connection lost")) }
        self.connection = connection
        self.ready = ready
        if replaced { setEdgesLocked([]) }
        syncTapsLocked()
    }

    /// The receiver's offer. Honored only on the direct cable, judged from
    /// this side: forwarded keystrokes must not cross a network in the clear.
    func setEdges(_ offered: Set<PortalWire.Edge>) {
        lock.lock(); defer { lock.unlock() }
        let direct = connection.map(DirectCable.carries) ?? false
        if !offered.isEmpty, !direct {
            Log.info("portal: offer ignored, the session is not on the direct cable")
        }
        setEdgesLocked(direct ? offered : [])
    }

    private func setEdgesLocked(_ edges: Set<PortalWire.Edge>) {
        guard edges != session.edges else { return }
        let wasOpen = !session.edges.isEmpty
        applyLocked(session.setEdges(edges))
        postLipLocked()
        Log.info(edges.isEmpty ? "portal: closed"
                 : "portal: open over edges \(edges.map(\.rawValue).sorted().joined())")
        syncTapsLocked()
        if wasOpen, edges.isEmpty {
            // No offer, nothing of ours in the input path.
            watchdog?.cancel()
            watchdog = nil
            removeTapsLocked()
        } else if !wasOpen, !stopped {
            // While an offer is open, look twice a second: for Accessibility
            // (taps cannot exist without it, and one that outlives it stalls
            // the whole system's input) and for a receiver that went quiet.
            // The first look creates the taps.
            let timer = DispatchSource.makeTimerSource(queue: watchdogQueue)
            timer.schedule(deadline: .now(), repeating: .milliseconds(500))
            timer.setEventHandler { [weak self] in self?.watch() }
            timer.resume()
            watchdog = timer
        }
    }

    /// The receiver's cursor came back into the video.
    func enter(at normalized: CGPoint) {
        lock.lock(); defer { lock.unlock() }
        let now = ProcessInfo.processInfo.systemUptime
        let outcome = session.enter(at: normalized, bounds: CGDisplayBounds(displayID), now: now,
                                    isDesktop: Self.isDesktop)
        applyLocked(outcome)
        if case .home(_, _?) = outcome.change, let push = session.push(at: now) {
            lip.post(push, display: displayID)
            lipShown = true
            lip.cameBack()
        }
    }

    func alive() {
        lock.lock(); defer { lock.unlock() }
        session.alive(now: ProcessInfo.processInfo.systemUptime)
    }

    func stop() {
        lock.lock(); defer { lock.unlock() }
        stopped = true
        applyLocked(session.close("session stopped"))
        lip.close()
        lipShown = false
        watchdog?.cancel()
        watchdog = nil
        removeTapsLocked()
    }

    // MARK: - Taps

    private func watch() {
        // Asked before taking the lock the tap callback waits on: none of
        // these calls promises to be quick.
        let now = ProcessInfo.processInfo.systemUptime
        // Once refused there are no taps left to protect: look again every
        // five seconds, which is only about noticing a new grant.
        guard now >= probeAt else { return }
        let trusted = Self.mayTap()
        let secureInput = IsSecureEventInputEnabled()
        lock.lock(); defer { lock.unlock() }
        guard !stopped, !session.edges.isEmpty else { return }
        guard trusted else {
            probeAt = now + 5
            applyLocked(session.close("Accessibility was revoked"))
            removeTapsLocked()
            logTapsRefusedLocked()
            return
        }
        if !tapThreadRunning, now >= tapRetryAt {
            tapThreadRunning = true
            let thread = Thread { self.runTaps() }
            thread.name = "portal.tap"
            thread.qualityOfService = .userInteractive
            thread.start()
        }
        reconcileTapsLocked()
        applyLocked(session.tick(now: now, secureInput: secureInput))
    }

    /// Whether the system would give this process an active tap right now.
    ///
    /// `AXIsProcessTrusted()` alone is not the answer: a running process
    /// keeps reading true after the permission is taken away (measured with
    /// `tccutil reset` on macOS 27.2.1; `CGEvent.tapIsEnabled` stays true as
    /// well), and a tap that outlives the permission stalls pointer moves
    /// for every app. Asking for a throwaway tap goes to the window server,
    /// which knows: it refuses within the same half second. The cheap check
    /// comes first so a Mac that never granted it is not asked.
    private static func mayTap() -> Bool {
        guard AXIsProcessTrusted(), let probe = CGEvent.tapCreate(
            tap: .cgSessionEventTap, place: .tailAppendEventTap, options: .defaultTap,
            eventsOfInterest: CGEventMask(1) << CGEventType.mouseMoved.rawValue,
            callback: { _, _, event, _ in Unmanaged.passUnretained(event) },
            userInfo: nil) else { return false }
        CGEvent.tapEnable(tap: probe, enable: false)
        CFMachPortInvalidate(probe)
        return true
    }

    /// A tap that should be on but is off was switched off by the system,
    /// not by this file. Events it should swallow reach this Mac again, so
    /// switch it back on and bring the pointer home.
    private func reconcileTapsLocked() {
        var lost = false
        if let moveTap, moveTapOn, !CGEvent.tapIsEnabled(tap: moveTap) {
            CGEvent.tapEnable(tap: moveTap, enable: true)
            lost = true
        }
        for tap in [inputTap, gestureTap] {
            if let tap, inputTapOn, !CGEvent.tapIsEnabled(tap: tap) {
                CGEvent.tapEnable(tap: tap, enable: true)
                lost = true
            }
        }
        if lost { applyLocked(session.close("the system disabled a tap")) }
    }

    private func logTapsRefusedLocked() {
        guard !tapsRefusedLogged else { return }
        tapsRefusedLogged = true
        Log.info("portal: no event tap without this Mac's Accessibility permission, the pointer stays here")
    }

    /// On its own thread: a tap must never wait behind the video or main
    /// queues.
    private func runTaps() {
        func tap(_ types: [UInt32], at location: CGEventTapLocation = .cgSessionEventTap) -> CFMachPort? {
            CGEvent.tapCreate(
                tap: location, place: .headInsertEventTap, options: .defaultTap,
                eventsOfInterest: types.reduce(CGEventMask(0)) { $0 | (CGEventMask(1) << $1) },
                callback: portalTapCallback, userInfo: Unmanaged.passUnretained(self).toOpaque())
        }
        let moves = tap([CGEventType.mouseMoved.rawValue])
        let inputTypes: [CGEventType] = [
            .leftMouseDown, .leftMouseUp, .leftMouseDragged,
            .rightMouseDown, .rightMouseUp, .rightMouseDragged,
            .otherMouseDown, .otherMouseUp, .otherMouseDragged,
            .scrollWheel, .keyDown, .keyUp, .flagsChanged]
        let input = tap(inputTypes.map(\.rawValue))
        let gestures = tap([Self.gestureType, Self.dockGestureType], at: .cghidEventTap)
        lock.lock()
        // The offer may have closed, or the session stopped, meanwhile.
        guard let moves, let input, !stopped, !session.edges.isEmpty else {
            if moves == nil || input == nil {
                logTapsRefusedLocked()
                tapRetryAt = ProcessInfo.processInfo.systemUptime + 5
            }
            tapThreadRunning = false
            lock.unlock()
            [moves, input, gestures].compactMap { $0 }.forEach(CFMachPortInvalidate)
            return
        }
        if tapsRefusedLogged { Log.info("portal: Accessibility is back, event taps ready") }
        tapsRefusedLogged = false
        if gestures == nil {
            Log.info("portal: no gesture tap, trackpad gestures stay on this Mac")
        }
        for port in [moves, input, gestures].compactMap({ $0 }) {
            CGEvent.tapEnable(tap: port, enable: false)
            CFRunLoopAddSource(CFRunLoopGetCurrent(),
                               CFMachPortCreateRunLoopSource(nil, port, 0), .commonModes)
        }
        moveTap = moves
        inputTap = input
        gestureTap = gestures
        moveTapOn = false
        inputTapOn = false
        let current = CFRunLoopGetCurrent()
        runLoop = current
        syncTapsLocked()
        lock.unlock()
        // Until removeTapsLocked drops the run loop. Looked at twice a
        // second as well, so a stop that arrives before the loop runs
        // cannot leave this thread parked.
        var mine = true
        while mine {
            let result = CFRunLoopRunInMode(.defaultMode, 0.5, false)
            lock.lock()
            // A loop with nothing left to wait on returns at once: the taps
            // are gone, whoever took them. Never spin on that.
            if result == .finished, runLoop === current { removeTapsLocked() }
            mine = runLoop === current
            lock.unlock()
        }
        lock.lock()
        tapThreadRunning = false
        lock.unlock()
    }

    /// The move tap while there is somewhere to go, the input tap only
    /// while the pointer is away.
    private func syncTapsLocked() {
        let open = !session.edges.isEmpty && displayID != 0 && ready && !stopped
        let wantMoves = open || session.away
        if let moveTap, moveTapOn != wantMoves {
            moveTapOn = wantMoves
            CGEvent.tapEnable(tap: moveTap, enable: wantMoves)
        }
        if let inputTap, inputTapOn != session.away {
            inputTapOn = session.away
            CGEvent.tapEnable(tap: inputTap, enable: session.away)
            if let gestureTap { CGEvent.tapEnable(tap: gestureTap, enable: session.away) }
        }
    }

    private func removeTapsLocked() {
        for tap in [moveTap, inputTap, gestureTap].compactMap({ $0 }) {
            CGEvent.tapEnable(tap: tap, enable: false)
            CFMachPortInvalidate(tap)
        }
        moveTap = nil
        inputTap = nil
        gestureTap = nil
        moveTapOn = false
        inputTapOn = false
        if let runLoop { CFRunLoopStop(runLoop) }
        runLoop = nil
    }

    fileprivate func handle(type: CGEventType, event: CGEvent) -> Unmanaged<CGEvent>? {
        let pass = Unmanaged.passUnretained(event)
        lock.lock(); defer { lock.unlock() }
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            // Usually the notice for one of our own switch-offs, and then
            // there is nothing to do. If a tap that should be on is off,
            // the system did it and events reach this Mac again: come home
            // rather than leave it with a frozen, hidden cursor.
            reconcileTapsLocked()
            return pass
        }
        // What this app injects itself (touch from an iPad, InputInjector)
        // is meant for this Mac.
        // An event that was already waiting when the taps were taken out is
        // this Mac's too.
        guard !stopped, moveTap != nil,
              event.getIntegerValueField(.eventSourceUnixProcessID) != Int64(getpid()),
              let portalEvent = Self.portalEvent(type, event) else { return pass }
        let outcome = session.handle(
            portalEvent, flags: event.flags, now: ProcessInfo.processInfo.systemUptime,
            bounds: displayID == 0 || !ready ? .zero : CGDisplayBounds(displayID),
            secureInput: { IsSecureEventInputEnabled() }, isDesktop: Self.isDesktop)
        applyLocked(outcome)
        if case .move = portalEvent { postLipLocked() }
        return outcome.deliver ? pass : nil
    }

    /// The pointer at an open edge, or gone from it, to the lip.
    private func postLipLocked() {
        let push = stopped || displayID == 0 || session.edges.isEmpty
            ? nil : session.push(at: ProcessInfo.processInfo.systemUptime)
        guard push != nil || lipShown else { return }
        lip.post(push, display: displayID)
        lipShown = push != nil
    }

    private static func portalEvent(_ type: CGEventType, _ event: CGEvent) -> PortalSender.Event? {
        func delta() -> (Double, Double) {
            (Double(event.getIntegerValueField(.mouseEventDeltaX)),
             Double(event.getIntegerValueField(.mouseEventDeltaY)))
        }
        switch type {
        case .mouseMoved:
            let (dx, dy) = delta()
            return .move(location: event.location, dx: dx, dy: dy)
        case .leftMouseDragged, .rightMouseDragged, .otherMouseDragged:
            let (dx, dy) = delta()
            return .drag(dx: dx, dy: dy)
        case .leftMouseDown, .rightMouseDown, .otherMouseDown,
             .leftMouseUp, .rightMouseUp, .otherMouseUp:
            let down = type == .leftMouseDown || type == .rightMouseDown || type == .otherMouseDown
            return .button(number: Int(event.getIntegerValueField(.mouseEventButtonNumber)),
                           down: down,
                           clicks: Int(event.getIntegerValueField(.mouseEventClickState)))
        case .scrollWheel:
            let pixels = event.getIntegerValueField(.scrollWheelEventIsContinuous) != 0
            return .scroll(
                dx: Int(event.getIntegerValueField(
                    pixels ? .scrollWheelEventPointDeltaAxis2 : .scrollWheelEventDeltaAxis2)),
                dy: Int(event.getIntegerValueField(
                    pixels ? .scrollWheelEventPointDeltaAxis1 : .scrollWheelEventDeltaAxis1)),
                pixels: pixels)
        case .keyDown, .keyUp:
            return .key(code: Int(event.getIntegerValueField(.keyboardEventKeycode)),
                        down: type == .keyDown,
                        repeated: event.getIntegerValueField(.keyboardEventAutorepeat) != 0)
        case .flagsChanged:
            return .modifier(code: Int(event.getIntegerValueField(.keyboardEventKeycode)))
        default:
            guard type.rawValue == gestureType || type.rawValue == dockGestureType else { return nil }
            return gestureEvent(event)
        }
    }

    // Trackpad gestures have no public CGEvent types or fields. These are
    // the numbers macOS uses, read from real events on macOS 27; the
    // receiver builds its events from the same ones (PortalInjector).
    static let gestureType: UInt32 = 29
    static let dockGestureType: UInt32 = 30

    private static func gestureEvent(_ event: CGEvent) -> PortalSender.Event {
        func field(_ number: UInt32) -> Double {
            CGEventField(rawValue: number).map(event.getDoubleValueField) ?? 0
        }
        // A small whole number, or -1 for anything else these fields hold.
        func code(_ number: UInt32) -> Int {
            let value = field(number)
            return value.isFinite && abs(value) < 1000 ? Int(value) : -1
        }
        // Kept inside what the receiver accepts: a gesture's end must
        // never be the message that gets dropped.
        func amount(_ number: UInt32) -> Double {
            let value = field(number)
            return value.isFinite ? min(max(value, -PortalWire.gestureLimit), PortalWire.gestureLimit) : 0
        }
        guard let phase = PortalWire.GesturePhase(rawValue: code(132)) else { return .touch }
        switch code(110) {
        case 23:    // a swipe the Dock acts on
            let swipes: [Int: PortalWire.Gesture] = [1: .swipeHorizontal, 2: .swipeVertical, 3: .swipePinch]
            guard let swipe = swipes[code(123)] else { return .touch }
            return .gesture(swipe, phase: phase, value: amount(124), velocity: amount(129),
                            inverted: field(136) != 0)
        case 8:
            return .gesture(.zoom, phase: phase, value: amount(113), velocity: 0, inverted: false)
        case 5:
            return .gesture(.rotate, phase: phase, value: amount(114), velocity: 0, inverted: false)
        default:
            return .touch
        }
    }

    private static func isDesktop(_ point: CGPoint) -> Bool {
        var count: UInt32 = 0
        CGGetDisplaysWithPoint(point, 0, nil, &count)
        return count > 0
    }

    // MARK: - Carrying out what the session decided

    private func applyLocked(_ outcome: PortalSender.Outcome) {
        outcome.messages.forEach(send)
        switch outcome.change {
        case let .left(edge):
            leftAt = ProcessInfo.processInfo.systemUptime
            lip.wentThrough()
            lipShown = false
            secureInputLogged = false
            // Freeze this Mac's cursor where it left; the mouse keeps
            // reporting its travel, which is all that is forwarded.
            CGAssociateMouseAndMouseCursorPosition(0)
            BackgroundCursor.hide()
            syncTapsLocked()
            Log.info("portal: pointer left over edge \(edge.rawValue)")
        case let .home(reason, landing):
            if let landing { CGWarpMouseCursorPosition(landing) }
            // Re-associating right after a warp also cancels the 250 ms the
            // system otherwise ignores the mouse for.
            CGAssociateMouseAndMouseCursorPosition(1)
            BackgroundCursor.show()
            syncTapsLocked()
            let seconds = ProcessInfo.processInfo.systemUptime - leftAt
            Log.info("portal: pointer back on this Mac after \(String(format: "%.1f", seconds)) s (\(reason))")
        case .heldBySecureInput:
            // Once per stay at home: the push repeats at the mouse's rate.
            if !secureInputLogged {
                secureInputLogged = true
                Log.info("portal: the pointer stays here, secure input holds the keyboard on this Mac")
            }
        case nil:
            break
        }
    }

    /// Straight onto the socket from the calling thread. The session's own
    /// queue is where frames are encoded (27 ms each at 5K), and input that
    /// waited its turn there arrived up to a frame late. NWConnection orders
    /// whole sends, so a frame written here cannot split a video frame.
    private func send(_ message: PortalWire.InputMessage) {
        guard ready, let connection, let payload = PortalWire.encode(message) else { return }
        var header = UInt32(payload.count).bigEndian
        var frame = Data(bytes: &header, count: 4)
        frame.append(payload)
        connection.send(content: frame, completion: .contentProcessed { _ in })
    }
}

private func portalTapCallback(proxy: CGEventTapProxy, type: CGEventType, event: CGEvent,
                               userInfo: UnsafeMutableRawPointer?) -> Unmanaged<CGEvent>? {
    guard let userInfo else { return Unmanaged.passUnretained(event) }
    return Unmanaged<PortalCapture>.fromOpaque(userInfo).takeUnretainedValue()
        .handle(type: type, event: event)
}
