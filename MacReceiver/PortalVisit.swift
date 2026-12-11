// One visit of the sender's pointer to this Mac's desktop (PROTOCOL.md
// 6.8): where it is, what is held, which input events each message turns
// into, and when it goes back into the video. Pure: no system calls, so the
// rules are unit tested. PortalInjector posts what this decides.

import Carbon.HIToolbox
import CoreGraphics
import Foundation

struct PortalVisit {
    /// The portal on screen, in global display coordinates (y down).
    struct Geometry: Equatable {
        /// The video.
        var video: CGRect
        /// The screen the window is on.
        var screen: CGRect
        /// The window fills the screen: there is no desktop around the video.
        var fullscreen: Bool
    }

    /// An input event to post on this Mac.
    enum Injection: Equatable {
        /// `dragging` is the held button to report the move as a drag of.
        case move(to: CGPoint, step: CGPoint, dragging: Int?)
        case button(number: Int, down: Bool, clicks: Int, at: CGPoint)
        case scroll(dx: Int, dy: Int, pixels: Bool)
        case key(code: Int, down: Bool, repeated: Bool)
        case gesture(PortalWire.Gesture, phase: PortalWire.GesturePhase,
                     value: Double, velocity: Double, inverted: Bool)
    }

    /// Fullscreen, the pointer lands on the top row of the screen, where
    /// this Mac's menu bar and the window's title bar slide in, and stays
    /// out of the video while it is within this strip.
    static let fullscreenStrip: CGFloat = 12
    /// And it holds still there for this long first. macOS slides the menu
    /// bar in only once the pointer has rested on the top row for a moment
    /// (about 40 ms on macOS 13), every move in between puts that off, and
    /// a hand that has just pushed through the edge is still pushing.
    static let fullscreenSettle: TimeInterval = 0.1

    private(set) var position: CGPoint
    /// The sender's modifier flags, for the events posted next.
    private(set) var flags = CGEventFlags()
    private var travel = CGPoint.zero
    /// Until then the pointer stays where it landed.
    private var settledAt: TimeInterval = 0
    private var buttonsDown: Set<Int> = []
    private var keysDown: Set<Int> = []
    private var modifiersDown: Set<Int> = []
    /// Gestures under way, with what each last said, to end them with.
    private var gesturesOpen: [PortalWire.Gesture: (value: Double, inverted: Bool)] = [:]

    var dragging: Bool { !buttonsDown.isEmpty }

    /// The edges of the video with desktop beyond them.
    static func openEdges(of geometry: Geometry,
                          isDesktop: (CGPoint) -> Bool) -> Set<PortalWire.Edge> {
        if geometry.fullscreen { return [.top] }
        let video = geometry.video
        var edges = Set<PortalWire.Edge>()
        if isDesktop(CGPoint(x: video.minX - 2, y: video.midY)) { edges.insert(.left) }
        if isDesktop(CGPoint(x: video.maxX + 2, y: video.midY)) { edges.insert(.right) }
        if isDesktop(CGPoint(x: video.midX, y: video.minY - 2)) { edges.insert(.top) }
        if isDesktop(CGPoint(x: video.midX, y: video.maxY + 2)) { edges.insert(.bottom) }
        return edges
    }

    /// Starts where the pointer left the video: just outside the matching
    /// edge. Nil when there is no desktop at that spot.
    init?(leavingAt normalized: CGPoint, over edge: PortalWire.Edge, geometry: Geometry,
          now: TimeInterval, isDesktop: (CGPoint) -> Bool) {
        let video = geometry.video
        var point = CGPoint(x: video.minX + normalized.x * video.width,
                            y: video.minY + normalized.y * video.height)
        if geometry.fullscreen {
            guard edge == .top else { return nil }
            point.y = geometry.screen.minY
            settledAt = now + Self.fullscreenSettle
        } else {
            switch edge {
            case .left: point.x = video.minX - 2
            case .right: point.x = video.maxX + 1
            case .top: point.y = video.minY - 2
            case .bottom: point.y = video.maxY + 1
            }
        }
        guard isDesktop(point) else { return nil }
        position = point
    }

    /// The events a message from the sender turns into. `bounds` gives the
    /// display under a point; off every display, the pointer stops at the
    /// edge of the one it is on.
    mutating func apply(_ message: PortalWire.InputMessage, now: TimeInterval,
                        bounds: (CGPoint) -> CGRect?) -> [Injection] {
        flags = CGEventFlags(rawValue: message.flags)
        var injections: [Injection] = []
        let step = CGPoint(x: message.travel.x - travel.x, y: message.travel.y - travel.y)
        travel = message.travel
        if step != .zero, now >= settledAt {
            var next = CGPoint(x: position.x + step.x, y: position.y + step.y)
            if bounds(next) == nil, let home = bounds(position) {
                next.x = min(max(next.x, home.minX), home.maxX - 1)
                next.y = min(max(next.y, home.minY), home.maxY - 1)
            }
            position = next
            injections.append(.move(to: next, step: step, dragging: buttonsDown.min()))
        }
        switch message.input {
        case .leave, .move, .cancel:
            break
        case let .button(number, down, clicks):
            if down { buttonsDown.insert(number) } else { buttonsDown.remove(number) }
            injections.append(.button(number: number, down: down, clicks: clicks, at: position))
        case let .scroll(dx, dy, pixels):
            injections.append(.scroll(dx: dx, dy: dy, pixels: pixels))
        case let .key(code, down, modifier, repeated):
            if modifier {
                if let down = modifierChange(code) {
                    injections.append(.key(code: code, down: down, repeated: false))
                }
            } else {
                if down { keysDown.insert(code) } else { keysDown.remove(code) }
                injections.append(.key(code: code, down: down, repeated: repeated))
            }
        case let .gesture(gesture, phase, value, velocity, inverted):
            switch phase {
            case .began:
                gesturesOpen[gesture] = (value, inverted)
            case .changed:
                // Without its beginning it is nothing this Mac can follow.
                guard gesturesOpen[gesture] != nil else { return injections }
                gesturesOpen[gesture] = (value, inverted)
            case .ended, .cancelled:
                guard gesturesOpen.removeValue(forKey: gesture) != nil else { return injections }
            }
            injections.append(.gesture(gesture, phase: phase, value: value, velocity: velocity,
                                       inverted: inverted))
        }
        return injections
    }

    /// Whether a modifier key went down or up, or nil when it is nothing to
    /// post. The sender only says a modifier changed. Its flags name the
    /// kind (Shift), not the key, so with both Shift keys in play the flag
    /// stays set while one of them is released: a key this visit pressed
    /// that changes again was released.
    private mutating func modifierChange(_ code: Int) -> Bool? {
        guard let mask = Self.modifierMasks[code] else { return nil }
        if code == kVK_CapsLock { return flags.contains(mask) }   // a toggle, not a hold
        if modifiersDown.remove(code) != nil { return false }
        guard flags.contains(mask) else { return nil }   // released, and never pressed here
        modifiersDown.insert(code)
        return true
    }

    /// Lets go of everything the sender still holds: its key-up and
    /// button-up go to its own apps from here on.
    mutating func releaseAll() -> [Injection] {
        var injections = buttonsDown.sorted().map {
            Injection.button(number: $0, down: false, clicks: 1, at: position)
        }
        injections += (keysDown.sorted() + modifiersDown.sorted()).map {
            Injection.key(code: $0, down: false, repeated: false)
        }
        // A swipe left half done would keep Mission Control half open. It
        // ends where it last was; a zoom or rotation says steps, and its
        // end adds none.
        injections += gesturesOpen.sorted { $0.key.rawValue < $1.key.rawValue }.map {
            let step = $0.key == .zoom || $0.key == .rotate
            return Injection.gesture($0.key, phase: .cancelled, value: step ? 0 : $0.value.value,
                                     velocity: 0, inverted: $0.value.inverted)
        }
        buttonsDown = []
        keysDown = []
        modifiersDown = []
        gesturesOpen = [:]
        flags = []
        return injections
    }

    /// The normalized point at which the pointer is back in the video, if
    /// it is: over the video, with our window the topmost thing there, and
    /// no drag under way (a drag belongs to the desktop it started on).
    func reentry(into geometry: Geometry, videoIsTopmost: (CGPoint) -> Bool) -> CGPoint? {
        let video = geometry.video
        guard !dragging, video.width > 0, video.height > 0, video.contains(position) else { return nil }
        if geometry.fullscreen, position.y < geometry.screen.minY + Self.fullscreenStrip { return nil }
        guard videoIsTopmost(position) else { return nil }
        return CGPoint(x: (position.x - video.minX) / video.width,
                       y: (position.y - video.minY) / video.height)
    }

    /// Where this Mac's own, now hidden, cursor should come to rest once
    /// the pointer is back in the video, or nil to leave it where it is.
    /// Fullscreen, it re-entered just below the menu bar, and resting there
    /// it holds the menu bar and title bar open over the picture. A move
    /// well into the screen is what lets them slide away again.
    func resting(in geometry: Geometry) -> CGPoint? {
        guard geometry.fullscreen else { return nil }
        return CGPoint(x: position.x, y: geometry.screen.midY)
    }

    /// Virtual key codes of the modifier keys and the flag each one sets.
    private static let modifierMasks: [Int: CGEventFlags] = [
        kVK_Command: .maskCommand, kVK_RightCommand: .maskCommand,
        kVK_Shift: .maskShift, kVK_RightShift: .maskShift,
        kVK_Option: .maskAlternate, kVK_RightOption: .maskAlternate,
        kVK_Control: .maskControl, kVK_RightControl: .maskControl,
        kVK_CapsLock: .maskAlphaShift, kVK_Function: .maskSecondaryFn,
    ]
}
