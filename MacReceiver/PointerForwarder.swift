import CoreGraphics

/// This Mac's own mouse over the video, as messages for the sender (issue
/// #147, PROTOCOL.md 6.9). Pure: the video view describes each AppKit event
/// and sends what comes back. To a sender that takes `pointer` it sends
/// hover, every button and the scroll with its phases; to one that predates
/// it, the primary button as `touch` and the scroll as `scroll`, as an iPad
/// finger would.
struct PointerForwarder {
    enum Mode: Equatable {
        /// The sender's `welcome` lists `pointer`.
        case pointer
        /// Any other sender: what an iPhone or iPad sends.
        case touch
    }

    enum Outgoing: Equatable {
        case pointer(ReceiverInput.Pointer)
        case scroll(ReceiverInput.Scroll)
        case touch(phase: String, x: Double, y: Double)
        /// Video pixels, as the legacy `scroll` carries them.
        case legacyScroll(dx: Double, dy: Double)
    }

    /// One AppKit mouse event over the video.
    struct Mouse {
        enum Kind { case move, down, drag, up }
        var kind: Kind
        /// `NSEvent.buttonNumber`: 0 left, 1 right, 2 middle.
        var buttonNumber: Int
        /// Normalized in the video; outside 0...1 beside it or past its edge.
        var at: CGPoint
        var clicks: Int
        /// `NSEvent.modifierFlags.rawValue`.
        var flags: UInt64
    }

    /// `NSEvent.Phase`, one value at a time.
    enum Phase { case none, mayBegin, began, stationary, changed, ended, cancelled }

    /// One AppKit scroll-wheel event over the video.
    struct Wheel {
        /// `scrollingDeltaX/Y`: points when precise, else lines.
        var dx: Double
        var dy: Double
        var precise: Bool
        var phase: Phase
        var momentum: Phase
        var flags: UInt64
    }

    /// A legacy sender divides `scroll` by the pixels per point of its
    /// display, which is 2 for the HiDPI desktop it builds for a Mac.
    static let legacyPixelsPerPoint = 2.0

    /// Wire button to the click count it went down with.
    private var held: [Int: Int] = [:]
    private var last: CGPoint?
    private var lastHover: CGPoint?

    var holdsButtons: Bool { !held.isEmpty }

    mutating func mouse(_ event: Mouse, mode: Mode) -> [Outgoing] {
        guard let button = Self.wireButton(event.buttonNumber) else { return [] }
        let point = CGPoint(x: min(max(event.at.x, 0), 1), y: min(max(event.at.y, 0), 1))
        let mod = event.flags & ReceiverInput.modifierMask
        let phase: ReceiverInput.Phase
        var clicks = min(max(event.clicks, 1), 3)
        switch event.kind {
        case .down:
            guard held[button] == nil else { return [] }
            if mode == .touch, button != 1 { return [] }
            held[button] = clicks
            phase = .began
        case .up:
            guard let downClicks = held.removeValue(forKey: button) else { return [] }
            clicks = downClicks
            phase = .ended
        case .drag, .move:
            if let lowest = held.keys.min() {
                clicks = held[lowest] ?? 1
            } else {
                // A hover: only a pointer sender has one, and the same spot
                // twice moves nothing.
                guard mode == .pointer, point != lastHover else { return [] }
                clicks = 1
            }
            phase = .moved
        }
        last = point
        lastHover = held.isEmpty ? point : nil
        switch mode {
        case .pointer:
            let wireButton = phase == .moved ? (held.keys.min() ?? 1) : button
            return [.pointer(ReceiverInput.Pointer(phase: phase, x: point.x, y: point.y,
                                                  button: wireButton, clicks: clicks,
                                                  mod: mod, t: nil))]
        case .touch:
            return [.touch(phase: phase.rawValue, x: point.x, y: point.y)]
        }
    }

    mutating func wheel(_ event: Wheel, mode: Mode, pixelsPerLine: Double) -> [Outgoing] {
        let phase: ReceiverInput.Scroll.Phase
        switch (event.phase, event.momentum) {
        case (.began, _): phase = .began
        case (.changed, _): phase = .changed
        case (.ended, _): phase = .ended
        case (.cancelled, _): phase = .cancelled
        case (.mayBegin, _), (.stationary, _): return []
        // Momentum is more of the same scroll; its end ends it.
        case (.none, .began), (.none, .changed): phase = .changed
        case (.none, .ended), (.none, .cancelled): phase = .ended
        case (.none, .mayBegin), (.none, .stationary): return []
        // A wheel without phases: each notch on its own.
        case (.none, .none): phase = .changed
        }
        let mod = event.flags & ReceiverInput.modifierMask
        guard phase == .began || phase == .changed else {
            return mode == .pointer
                ? [.scroll(ReceiverInput.Scroll(phase: phase, dx: 0, dy: 0, mod: mod))] : []
        }
        let scale = event.precise ? 1 : pixelsPerLine
        let limit = ReceiverInput.maxScroll
        let dx = min(max(event.dx * scale, -limit), limit)
        let dy = min(max(event.dy * scale, -limit), limit)
        guard dx != 0 || dy != 0 || phase == .began else { return [] }
        switch mode {
        case .pointer:
            return [.scroll(ReceiverInput.Scroll(phase: phase, dx: dx, dy: dy, mod: mod))]
        case .touch:
            guard dx != 0 || dy != 0 else { return [] }
            return [.legacyScroll(dx: dx * Self.legacyPixelsPerPoint,
                                  dy: dy * Self.legacyPixelsPerPoint)]
        }
    }

    /// Lets go of whatever is held: the window closed or lost the press,
    /// or the sender changed.
    mutating func releaseAll(mode: Mode) -> [Outgoing] {
        let point = last ?? CGPoint(x: 0.5, y: 0.5)
        let buttons = held.keys.sorted()
        held.removeAll()
        lastHover = nil
        return buttons.compactMap { button in
            switch mode {
            case .pointer:
                return .pointer(ReceiverInput.Pointer(phase: .cancelled, x: point.x, y: point.y,
                                                     button: button, clicks: 1, mod: 0, t: nil))
            case .touch:
                return button == 1 ? .touch(phase: "cancelled", x: point.x, y: point.y) : nil
            }
        }
    }

    private static func wireButton(_ buttonNumber: Int) -> Int? {
        (0...2).contains(buttonNumber) ? buttonNumber + 1 : nil
    }
}
