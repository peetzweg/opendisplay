import CoreGraphics

/// The receiving computer's own mouse (PROTOCOL.md 6.9), decided as values:
/// which mouse event a `pointer` message becomes on the virtual display and
/// which scroll a `trackpadScroll` becomes. `InputInjector` posts them.
/// Kept apart from it so the rules can be tested without posting anything.
struct PointerInjection {
    struct Mouse: Equatable {
        var type: CGEventType
        var button: CGMouseButton
        /// Global display coordinates, y down.
        var point: CGPoint
        var clickState: Int64
        /// Travel since the last event, for apps that read deltas.
        var delta: CGPoint
        var flags: UInt64
    }

    struct Wheel: Equatable {
        var dx: Int32
        var dy: Int32
        var flags: UInt64
    }

    /// Wire button (1 to 3) to the click count it went down with.
    private var held: [Int: Int] = [:]
    private var last: CGPoint?
    private var rest = CGPoint.zero

    var holdsButtons: Bool { !held.isEmpty }

    /// The event for one `pointer` message on the display at `bounds`; nil
    /// when it would contradict what is held (a second down, an up of a
    /// button that is not down).
    mutating func apply(_ input: ReceiverInput.Pointer, in bounds: CGRect) -> Mouse? {
        // x = 1 would be the first column of whatever display lies beyond.
        let point = CGPoint(x: min(bounds.minX + input.x * bounds.width, bounds.maxX - 1),
                            y: min(bounds.minY + input.y * bounds.height, bounds.maxY - 1))
        let button: Int
        let type: CGEventType
        var clickState = Int64(input.clicks)
        switch input.phase {
        case .began:
            guard held[input.button] == nil else { return nil }
            held[input.button] = input.clicks
            button = input.button
            type = Self.buttonType(button, down: true)
        case .ended, .cancelled:
            guard let clicks = held.removeValue(forKey: input.button) else { return nil }
            button = input.button
            type = Self.buttonType(button, down: false)
            // A cancel lets go without a click: no app should act on it.
            clickState = input.phase == .cancelled ? 0 : Int64(clicks)
        case .moved:
            if let lowest = held.keys.min() {
                button = lowest
                type = Self.dragType(lowest)
                clickState = Int64(held[lowest] ?? 1)
            } else {
                button = 1
                type = .mouseMoved
                clickState = 0
            }
        }
        let origin = last ?? point
        last = point
        return Mouse(type: type, button: Self.cgButton(button), point: point,
                     clickState: clickState,
                     delta: CGPoint(x: point.x - origin.x, y: point.y - origin.y),
                     flags: input.mod)
    }

    /// Ups for every button still held, where the pointer last was, with no
    /// click: the receiver or the connection went away mid-press.
    mutating func releaseAll() -> [Mouse] {
        guard let point = last else {
            held.removeAll()
            return []
        }
        let ups = held.keys.sorted().map { button in
            Mouse(type: Self.buttonType(button, down: false), button: Self.cgButton(button),
                  point: point, clickState: 0, delta: .zero, flags: 0)
        }
        held.removeAll()
        return ups
    }

    /// Whole points to scroll now; the fraction waits for the next message
    /// of the same scroll. Nil when there is nothing to post yet.
    mutating func apply(_ input: ReceiverInput.Scroll) -> Wheel? {
        switch input.phase {
        case .ended, .cancelled:
            rest = .zero
            return nil
        case .began:
            rest = .zero
        case .changed:
            break
        }
        rest.x += input.dx
        rest.y += input.dy
        let dx = rest.x.rounded(.towardZero), dy = rest.y.rounded(.towardZero)
        rest.x -= dx
        rest.y -= dy
        guard dx != 0 || dy != 0 else { return nil }
        return Wheel(dx: Int32(dx), dy: Int32(dy), flags: input.mod)
    }

    private static func buttonType(_ button: Int, down: Bool) -> CGEventType {
        switch button {
        case 1: return down ? .leftMouseDown : .leftMouseUp
        case 2: return down ? .rightMouseDown : .rightMouseUp
        default: return down ? .otherMouseDown : .otherMouseUp
        }
    }

    private static func dragType(_ button: Int) -> CGEventType {
        switch button {
        case 1: return .leftMouseDragged
        case 2: return .rightMouseDragged
        default: return .otherMouseDragged
        }
    }

    private static func cgButton(_ button: Int) -> CGMouseButton {
        switch button {
        case 1: return .left
        case 2: return .right
        default: return .center
        }
    }
}
