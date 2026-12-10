// Compiled into the Mac sender and the Mac receiver.
//
// Wire messages of the input portal (PROTOCOL.md 6.8): the sender's mouse
// and keyboard driving the receiving Mac's own desktop. One place builds
// and parses them so the two apps cannot drift apart. The type names live
// in WireMessage (Shared/Protocol.swift).

import CoreGraphics
import Foundation

enum PortalWire {
    /// An edge of the video, as seen on the receiver's screen.
    enum Edge: String, CaseIterable {
        case left = "l", right = "r", top = "t", bottom = "b"
    }

    // MARK: Receiver -> sender

    /// The edges of the video with this Mac's desktop beyond them. Empty
    /// closes the portal.
    static func offer(_ edges: Set<Edge>) -> [String: Any] {
        ["type": WireMessage.portal, "edges": edges.map(\.rawValue).sorted()]
    }

    static func decodeOffer(_ obj: [String: Any]) -> Set<Edge>? {
        guard let raw = obj["edges"] as? [String] else { return nil }
        return Set(raw.compactMap(Edge.init(rawValue:)))
    }

    /// The pointer came back into the video at a normalized position.
    static func enter(at point: CGPoint) -> [String: Any] {
        ["type": WireMessage.portalEnter, "x": Double(point.x), "y": Double(point.y)]
    }

    static func decodeEnter(_ obj: [String: Any]) -> CGPoint? {
        unitPoint(obj)
    }

    static let alive: [String: Any] = ["type": WireMessage.portalAlive]

    // MARK: Sender -> receiver

    /// A trackpad gesture the sender's macOS has already recognized.
    enum Gesture: String, CaseIterable {
        /// Three or four fingers sideways: between desktops.
        case swipeHorizontal = "h"
        /// Up and down: Mission Control and App Exposé.
        case swipeVertical = "v"
        /// Thumb and three fingers: Launchpad and Show Desktop.
        case swipePinch = "p"
        /// Two fingers apart or together.
        case zoom = "z"
        case rotate = "r"
    }

    /// Where a gesture is in its life. The numbers are macOS's own.
    enum GesturePhase: Int {
        case began = 1, changed = 2, ended = 4, cancelled = 8
    }

    enum Input: Equatable {
        /// The pointer left the virtual display at a normalized position.
        case leave(at: CGPoint, edge: Edge)
        case move
        case button(number: Int, down: Bool, clicks: Int)
        /// `pixels` false means lines (a notched wheel).
        case scroll(dx: Int, dy: Int, pixels: Bool)
        /// With `modifier`, a modifier key changed; the flags say which way.
        case key(code: Int, down: Bool, modifier: Bool, repeated: Bool)
        /// `value` is how far a swipe has come (about 1 for a full one), or
        /// the step of a zoom or a rotation. `velocity` is the speed a swipe
        /// ended with; `inverted` whether natural scrolling turned it round.
        case gesture(Gesture, phase: GesturePhase, value: Double, velocity: Double, inverted: Bool)
        /// The sender took its input back on its own.
        case cancel
    }

    struct InputMessage: Equatable {
        var input: Input
        /// A counter over every input message that only grows.
        var sequence: UInt64
        /// Pointer travel since `leave`, in points. A running total rather
        /// than a step, so a message that never arrives costs nothing.
        var travel = CGPoint.zero
        /// CGEventFlags of the sender's keyboard at that moment.
        var flags: UInt64 = 0
    }

    static func encode(_ message: InputMessage) -> Data? {
        var obj: [String: Any] = [
            "s": message.sequence,
            "cx": Double(message.travel.x), "cy": Double(message.travel.y),
            "f": message.flags,
        ]
        switch message.input {
        case let .leave(point, edge):
            obj["type"] = WireMessage.portalLeave
            obj["x"] = Double(point.x)
            obj["y"] = Double(point.y)
            obj["edge"] = edge.rawValue
        case .move:
            obj["type"] = WireMessage.portalMove
        case let .button(number, down, clicks):
            obj["type"] = WireMessage.portalButton
            obj["b"] = number
            obj["down"] = down
            obj["clicks"] = clicks
        case let .scroll(dx, dy, pixels):
            obj["type"] = WireMessage.portalScroll
            obj["dx"] = dx
            obj["dy"] = dy
            obj["px"] = pixels
        case let .key(code, down, modifier, repeated):
            obj["type"] = WireMessage.portalKey
            obj["k"] = code
            obj["down"] = down
            obj["mod"] = modifier
            obj["rep"] = repeated
        case let .gesture(gesture, phase, value, velocity, inverted):
            guard value.isFinite, velocity.isFinite else { return nil }
            obj["type"] = WireMessage.portalGesture
            obj["g"] = gesture.rawValue
            obj["ph"] = phase.rawValue
            obj["v"] = value
            obj["vel"] = velocity
            obj["inv"] = inverted
        case .cancel:
            obj["type"] = WireMessage.portalCancel
        }
        return try? JSONSerialization.data(withJSONObject: obj)
    }

    /// Nil for anything malformed or out of range: these values end up in
    /// input events on the receiving Mac, and the peer is not this code
    /// alone (PROTOCOL.md is public).
    static func decodeInput(_ obj: [String: Any]) -> InputMessage? {
        guard let type = obj["type"] as? String,
              let sequence = (obj["s"] as? NSNumber)?.uint64Value else { return nil }
        let travel = CGPoint(x: obj["cx"] as? Double ?? 0, y: obj["cy"] as? Double ?? 0)
        guard abs(travel.x) <= travelLimit, abs(travel.y) <= travelLimit else { return nil }
        let input: Input
        switch type {
        case WireMessage.portalLeave:
            guard let point = unitPoint(obj),
                  let edge = (obj["edge"] as? String).flatMap(Edge.init(rawValue:)) else { return nil }
            input = .leave(at: point, edge: edge)
        case WireMessage.portalMove:
            input = .move
        case WireMessage.portalButton:
            guard let number = obj["b"] as? Int, (0...31).contains(number),
                  let down = obj["down"] as? Bool else { return nil }
            input = .button(number: number, down: down,
                            clicks: min(max(obj["clicks"] as? Int ?? 1, 1), 255))
        case WireMessage.portalScroll:
            guard let dx = obj["dx"] as? Int, let dy = obj["dy"] as? Int,
                  abs(dx) <= scrollLimit, abs(dy) <= scrollLimit else { return nil }
            input = .scroll(dx: dx, dy: dy, pixels: obj["px"] as? Bool ?? true)
        case WireMessage.portalKey:
            guard let code = obj["k"] as? Int, (0...0xFFFF).contains(code),
                  let down = obj["down"] as? Bool else { return nil }
            input = .key(code: code, down: down, modifier: obj["mod"] as? Bool ?? false,
                         repeated: obj["rep"] as? Bool ?? false)
        case WireMessage.portalGesture:
            guard let gesture = (obj["g"] as? String).flatMap(Gesture.init(rawValue:)),
                  let phase = (obj["ph"] as? Int).flatMap(GesturePhase.init(rawValue:)),
                  let value = (obj["v"] as? NSNumber)?.doubleValue, abs(value) <= gestureLimit
            else { return nil }
            let velocity = (obj["vel"] as? NSNumber)?.doubleValue ?? 0
            guard abs(velocity) <= gestureLimit else { return nil }
            input = .gesture(gesture, phase: phase, value: value, velocity: velocity,
                             inverted: obj["inv"] as? Bool ?? false)
        case WireMessage.portalCancel:
            input = .cancel
        default:
            return nil
        }
        return InputMessage(input: input, sequence: sequence, travel: travel,
                            flags: (obj["f"] as? NSNumber)?.uint64Value ?? 0)
    }

    /// Far beyond any desktop, and safely inside what converts to an integer.
    private static let travelLimit: CGFloat = 1_000_000
    private static let scrollLimit = 100_000
    /// A swipe runs to about 1, a rotation step is a few degrees.
    private static let gestureLimit = 1000.0

    /// `x`, `y` as a point of the video, 0...1 each.
    private static func unitPoint(_ obj: [String: Any]) -> CGPoint? {
        guard let x = obj["x"] as? Double, let y = obj["y"] as? Double,
              (0...1).contains(x), (0...1).contains(y) else { return nil }
        return CGPoint(x: x, y: y)
    }
}
