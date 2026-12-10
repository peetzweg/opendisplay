// The receiving Mac's half of the input portal (PROTOCOL.md 6.8), the part
// that touches the system. PortalVisit decides; this file tells the sender
// which edges are open, posts the input events, and answers with a
// heartbeat so a stuck receiver never keeps the sender's input.
//
// With "Shared mouse and keyboard" on, a sender on the direct cable can
// push its pointer out of the video window: this Mac's own cursor carries
// on from the window's edge and the sender's mouse and keyboard drive this
// Mac's desktop, until the pointer goes back into the video.
//
// StreamReceiver enforces the cable gate before anything arrives here.
// Posting events needs Accessibility.

import AppKit
import ApplicationServices
import Combine

@MainActor
final class PortalInjector {
    static let enabledKey = "sharedInput"

    private let receiver: StreamReceiver
    /// The portal's place on screen right now; nil without a video window.
    private let geometry: @MainActor () -> PortalVisit.Geometry?
    /// The window the video is in, to tell whether it is topmost at a point.
    private let windowNumber: @MainActor () -> Int?
    /// The pointer went out to this Mac's desktop, or came back.
    private let onAway: @MainActor (Bool) -> Void
    /// The switch is on but Accessibility is not granted.
    private let onNeedsPermission: @MainActor (Bool) -> Void

    private let source = CGEventSource(stateID: .hidSystemState)
    private var visit: PortalVisit?
    /// The sender's counter only grows while a connection lasts (PROTOCOL.md 6.8).
    private var lastSequence: UInt64 = 0

    private var offered: Set<PortalWire.Edge>?
    private var trusted = false
    private var stateTimer: DispatchSourceTimer?
    private var heartbeat: DispatchSourceTimer?
    private var localMoveMonitors: [Any] = []
    private var connectedObserver: AnyCancellable?
    // The window frame, looked up once per frame's worth of pointer moves
    // rather than for each of up to a thousand a second.
    private var cachedGeometry: (value: PortalVisit.Geometry?, at: TimeInterval)?

    init(receiver: StreamReceiver,
         geometry: @escaping @MainActor () -> PortalVisit.Geometry?,
         windowNumber: @escaping @MainActor () -> Int?,
         onAway: @escaping @MainActor (Bool) -> Void,
         onNeedsPermission: @escaping @MainActor (Bool) -> Void) {
        self.receiver = receiver
        self.geometry = geometry
        self.windowNumber = windowNumber
        self.onAway = onAway
        self.onNeedsPermission = onNeedsPermission
        receiver.onPortalInput = { [weak self] obj in
            MainActor.assumeIsolated { self?.handle(obj) }
        }
        // Another connection took the session over: whatever the previous
        // one was doing here is finished, and counting starts again.
        receiver.onPortalSessionReplaced = { [weak self] in
            MainActor.assumeIsolated { self?.sessionEnded("session replaced") }
        }
        connectedObserver = receiver.$connected
            .removeDuplicates()
            .receive(on: DispatchQueue.main)
            .sink { [weak self] connected in
                if !connected { self?.sessionEnded("sender disconnected") }
            }
        applySetting()
    }

    /// Tear down for good (receiver mode off, app quitting).
    func stop() {
        end(reason: "receiver stopped")
        stateTimer?.cancel()
        stateTimer = nil
        connectedObserver = nil
        receiver.onPortalInput = nil
        receiver.onPortalSessionReplaced = nil
        receiver.setPortalOffer(nil)
        revealLocalCursor()
    }

    private func sessionEnded(_ reason: String) {
        end(reason: reason)
        lastSequence = 0
    }

    // MARK: - The switch and the offer

    private var enabled: Bool { UserDefaults.standard.bool(forKey: Self.enabledKey) }

    /// The sender's pointer is on this Mac's desktop right now.
    var visiting: Bool { visit != nil }

    /// Whether this app posted the event: the other Mac's mouse or keyboard,
    /// not a hand on this Mac's own.
    nonisolated static func posted(_ event: NSEvent) -> Bool {
        event.cgEvent?.getIntegerValueField(.eventSourceUnixProcessID) == Int64(getpid())
    }

    /// The switch changed. On: watch permission and the window, and keep
    /// the sender told. Off: close the portal and stop watching.
    func applySetting() {
        stateTimer?.cancel()
        stateTimer = nil
        guard enabled else {
            end(reason: "switched off")
            if offered != nil {
                // Say so once, then forget the offer: later sessions hear
                // nothing about a feature that is off.
                receiver.setPortalOffer(PortalWire.offer([]))
                receiver.setPortalOffer(nil)
                offered = nil
            }
            trusted = false
            onNeedsPermission(false)
            return
        }
        trusted = AXIsProcessTrusted()
        onNeedsPermission(!trusted)
        // The window moves, goes fullscreen and closes; permission is
        // granted in System Settings. All of it is cheap to look at twice a
        // second, and only while the switch is on.
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now(), repeating: .milliseconds(500))
        timer.setEventHandler { [weak self] in
            MainActor.assumeIsolated { self?.refreshOffer() }
        }
        timer.resume()
        stateTimer = timer
    }

    /// Ask macOS for Accessibility (shows its prompt, adds the app's row).
    func requestPermission() {
        let options = [kAXTrustedCheckOptionPrompt.takeUnretainedValue(): true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(options)
    }

    private func refreshOffer() {
        trusted = AXIsProcessTrusted()
        onNeedsPermission(!trusted)
        var edges = Set<PortalWire.Edge>()
        if trusted, let geometry = geometry() {
            edges = PortalVisit.openEdges(of: geometry) { Self.display(at: $0) != nil }
        }
        guard edges != offered else { return }
        offered = edges
        receiver.setPortalOffer(PortalWire.offer(edges))
        Log.info("portal: offering edges [\(edges.map(\.rawValue).sorted().joined())]")
        if edges.isEmpty { end(reason: "portal closed") }
    }

    // MARK: - Messages from the sender

    private func handle(_ obj: [String: Any]) {
        guard enabled, trusted, let message = PortalWire.decodeInput(obj),
              message.sequence > lastSequence else { return }
        lastSequence = message.sequence
        switch message.input {
        case let .leave(point, edge):
            begin(at: point, over: edge)
        case .cancel:
            end(reason: "sender took control back")
        default:
            guard let injections = visit?.apply(
                message, bounds: { Self.display(at: $0).map(CGDisplayBounds) }) else { return }
            post(injections)
            checkReentry()
        }
    }

    // MARK: - Out to the desktop and back

    private func begin(at normalized: CGPoint, over edge: PortalWire.Edge) {
        end(reason: "new visit")
        guard offered?.contains(edge) == true, let geometry = geometry(),
              let visit = PortalVisit(leavingAt: normalized, over: edge, geometry: geometry,
                                      isDesktop: { Self.display(at: $0) != nil }) else {
            // Nothing beyond the edge at that spot: send the pointer back.
            receiver.sendPortal(PortalWire.enter(at: normalized))
            return
        }
        self.visit = visit
        cachedGeometry = nil
        revealLocalCursor()
        CGWarpMouseCursorPosition(visit.position)
        CGAssociateMouseAndMouseCursorPosition(1)
        post([.move(to: visit.position, step: .zero, dragging: nil)])
        // The sender takes its input back when these stop, so they come
        // from the same thread that injects: a hung app goes quiet.
        receiver.sendPortal(PortalWire.alive)
        let beat = DispatchSource.makeTimerSource(queue: .main)
        beat.schedule(deadline: .now() + 0.5, repeating: .milliseconds(500))
        beat.setEventHandler { [weak self] in
            MainActor.assumeIsolated { self?.receiver.sendPortal(PortalWire.alive) }
        }
        beat.resume()
        heartbeat = beat
        onAway(true)
        Log.info("portal: sender pointer on this desktop, over edge \(edge.rawValue)")
    }

    private func end(reason: String, backInVideo: Bool = false, restAt: CGPoint? = nil) {
        guard var visit else { return }
        self.visit = nil
        heartbeat?.cancel()
        heartbeat = nil
        post(visit.releaseAll(), flags: [])
        if backInVideo {
            // The pointer lives in the video again, as the streamed sprite;
            // this Mac's own cursor would sit there as a dead second one.
            // Hide it until someone touches this Mac's own mouse.
            BackgroundCursor.hide()
            if let restAt { post([.move(to: restAt, step: .zero, dragging: nil)], flags: []) }
            let reveal: (NSEvent) -> Void = { [weak self] event in
                // Not for the tail of what was just posted here.
                guard !Self.posted(event) else { return }
                MainActor.assumeIsolated { self?.revealLocalCursor() }
            }
            if let global = NSEvent.addGlobalMonitorForEvents(matching: .mouseMoved, handler: reveal) {
                localMoveMonitors.append(global)
            }
            if let local = NSEvent.addLocalMonitorForEvents(matching: .mouseMoved, handler: { event in
                reveal(event)
                return event
            }) {
                localMoveMonitors.append(local)
            }
        }
        onAway(false)
        Log.info("portal: sender pointer left this desktop (\(reason))")
    }

    private func revealLocalCursor() {
        localMoveMonitors.forEach { NSEvent.removeMonitor($0) }
        localMoveMonitors = []
        BackgroundCursor.show()
    }

    private func checkReentry() {
        guard let visit, !visit.dragging else { return }
        let now = ProcessInfo.processInfo.systemUptime
        if cachedGeometry == nil || now - cachedGeometry!.at > 0.016 {
            cachedGeometry = (geometry(), now)
        }
        guard let geometry = cachedGeometry?.value, let window = windowNumber() else { return }
        let primaryHeight = NSScreen.screens.first?.frame.height ?? 0
        let back = visit.reentry(into: geometry) { point in
            let cocoa = NSPoint(x: point.x, y: primaryHeight - point.y)
            return NSWindow.windowNumber(at: cocoa, belowWindowWithWindowNumber: 0) == window
        }
        guard let back else { return }
        receiver.sendPortal(PortalWire.enter(at: back))
        end(reason: "re-entered the video", backInVideo: true, restAt: visit.resting(in: geometry))
    }

    // MARK: - Injection

    private func post(_ injections: [PortalVisit.Injection], flags: CGEventFlags? = nil) {
        let flags = flags ?? visit?.flags ?? []
        for injection in injections {
            let event: CGEvent?
            switch injection {
            case let .move(position, step, dragging):
                let (type, button) = Self.moveType(dragging)
                event = CGEvent(mouseEventSource: source, mouseType: type,
                                mouseCursorPosition: position, mouseButton: button)
                event?.setIntegerValueField(.mouseEventDeltaX, value: Int64(step.x.rounded()))
                event?.setIntegerValueField(.mouseEventDeltaY, value: Int64(step.y.rounded()))
            case let .button(number, down, clicks, position):
                let (type, button) = Self.buttonType(number, down: down)
                event = CGEvent(mouseEventSource: source, mouseType: type,
                                mouseCursorPosition: position, mouseButton: button)
                // A real click count: menu tracking treats zero as malformed
                // (see InputInjector on the sender).
                event?.setIntegerValueField(.mouseEventClickState, value: Int64(clicks))
                event?.setIntegerValueField(.mouseEventButtonNumber, value: Int64(number))
            case let .scroll(dx, dy, pixels):
                event = CGEvent(scrollWheelEvent2Source: source, units: pixels ? .pixel : .line,
                                wheelCount: 2, wheel1: Int32(dy), wheel2: Int32(dx), wheel3: 0)
            case let .key(code, down, repeated):
                // A key event for a modifier's key code is how macOS takes
                // a modifier going down or up.
                event = CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(code),
                                keyDown: down)
                if repeated { event?.setIntegerValueField(.keyboardEventAutorepeat, value: 1) }
            case let .gesture(gesture, phase, value, velocity, inverted):
                Self.gestureEvents(gesture, phase: phase, value: value, velocity: velocity,
                                   inverted: inverted).forEach { $0.post(tap: .cgSessionEventTap) }
                continue
            }
            event?.flags = flags
            event?.post(tap: .cghidEventTap)
        }
    }

    /// A trackpad gesture as the events macOS itself makes for one. There
    /// is no public way to build them: the type and field numbers are the
    /// ones read from real events on the sender (PortalCapture), and a
    /// swipe goes out the way the Dock takes it from a trackpad, as a
    /// pair.
    private static func gestureEvents(_ gesture: PortalWire.Gesture, phase: PortalWire.GesturePhase,
                                      value: Double, velocity: Double, inverted: Bool) -> [CGEvent] {
        func event(type: Double, _ fields: [(UInt32, Double)]) -> CGEvent? {
            guard let event = CGEvent(source: nil) else { return nil }
            for (number, value) in [(55, type)] + fields {
                if let field = CGEventField(rawValue: number) {
                    event.setDoubleValueField(field, value: value)
                }
            }
            return event
        }
        let phaseValue = Double(phase.rawValue)
        let swipeKind: Double
        switch gesture {
        case .zoom:
            return [event(type: 29, [(110, 8), (132, phaseValue), (113, value)])].compactMap { $0 }
        case .rotate:
            return [event(type: 29, [(110, 5), (132, phaseValue), (114, value)])].compactMap { $0 }
        case .swipeHorizontal: swipeKind = 1
        case .swipeVertical: swipeKind = 2
        case .swipePinch: swipeKind = 3
        }
        // The sender's numbers are macOS 27's, where a swipe up counts up.
        // The Dock of macOS 13 opens Mission Control on the opposite sign
        // (measured on both), so a swipe is turned round here. See
        // PROTOCOL.md 6.8 for what is not measured yet.
        let value = -value, velocity = -velocity
        // The kind and the offset each travel twice: once as a number and
        // once as the bits of a 32-bit one.
        let kindBits = Double(Float(bitPattern: UInt32(swipeKind)))
        var fields: [(UInt32, Double)] = [
            (110, 23), (132, phaseValue), (134, phaseValue), (124, value),
            (119, kindBits), (139, kindBits), (123, swipeKind), (165, swipeKind),
            (136, inverted ? 1 : 0),
        ]
        if phase == .ended || phase == .cancelled {
            fields += [(129, velocity), (130, velocity)]
        }
        let swipe = event(type: 30, fields)
        if let field = CGEventField(rawValue: 135) {
            swipe?.setIntegerValueField(field, value: Int64(Float(value).bitPattern))
        }
        return [swipe, event(type: 29, [])].compactMap { $0 }
    }

    private static func moveType(_ dragging: Int?) -> (CGEventType, CGMouseButton) {
        switch dragging {
        case nil: return (.mouseMoved, .left)
        case 0: return (.leftMouseDragged, .left)
        case 1: return (.rightMouseDragged, .right)
        case let other?: return (.otherMouseDragged, CGMouseButton(rawValue: UInt32(other)) ?? .center)
        }
    }

    private static func buttonType(_ number: Int, down: Bool) -> (CGEventType, CGMouseButton) {
        switch number {
        case 0: return (down ? .leftMouseDown : .leftMouseUp, .left)
        case 1: return (down ? .rightMouseDown : .rightMouseUp, .right)
        default: return (down ? .otherMouseDown : .otherMouseUp,
                         CGMouseButton(rawValue: UInt32(number)) ?? .center)
        }
    }

    private static func display(at point: CGPoint) -> CGDirectDisplayID? {
        var id = CGDirectDisplayID(0)
        var count: UInt32 = 0
        CGGetDisplaysWithPoint(point, 1, &id, &count)
        return count > 0 ? id : nil
    }
}
