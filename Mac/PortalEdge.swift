// The sender's decision whether a pointer move pushes out of the virtual
// display towards the receiving Mac's desktop (PROTOCOL.md 6.8). Pure: no
// system calls, so the rules are unit tested.

import CoreGraphics
import Foundation

struct PortalEdgeDetector {
    /// Edges the receiver has desktop beyond; empty means no portal.
    var edges: Set<PortalWire.Edge> = []

    /// How hard an edge has to be pushed. The edge of a screen is where
    /// people throw the pointer: at the menu bar, the Dock, a scroll bar, a
    /// corner. A throw overshoots for a moment and stops; a push that means
    /// to go through keeps going.
    struct Push {
        /// Pinned at the edge and pushing for this long ...
        let duration: TimeInterval
        /// ... counting only travel after this much of it ...
        let settle: TimeInterval
        /// ... and at least this many points of that.
        let travel: Double
    }
    /// The top and the bottom are the menu bar's and the Dock's edges and
    /// get the firmer rule.
    static let firmPush = Push(duration: 0.25, settle: 0.1, travel: 12)
    static let sidePush = Push(duration: 0.1, settle: 0, travel: 4)
    /// A pause longer than this starts the push over.
    static let pushPause: TimeInterval = 0.25

    private var pushing: PortalWire.Edge?
    private var pushStart: TimeInterval = 0
    private var pushLast: TimeInterval = 0
    private var pushAmount = 0.0

    /// The edge a move crosses, if any. `location` and `bounds` are in
    /// global display coordinates (y down), `dx`/`dy` the move's own travel.
    /// `isDesktop` says whether the sender has a display at a point: an edge
    /// that borders another of its displays belongs to that display.
    ///
    /// A hand's push is ragged: moves along the edge in between are neither
    /// progress nor a retreat. Pulling back is a retreat.
    mutating func crossing(at location: CGPoint, dx: Double, dy: Double, in bounds: CGRect,
                           now: TimeInterval, isDesktop: (CGPoint) -> Bool) -> PortalWire.Edge? {
        guard !edges.isEmpty, bounds.width > 0, bounds.height > 0,
              bounds.insetBy(dx: -1, dy: -1).contains(location) else {
            pushing = nil
            return nil
        }
        var pinned = false
        for edge in [PortalWire.Edge.right, .left, .bottom, .top] where edges.contains(edge) {
            let atEdge: Bool, outward: Double, beyond: CGPoint
            switch edge {
            case .right:
                (atEdge, outward) = (location.x >= bounds.maxX - 1.5, dx)
                beyond = CGPoint(x: bounds.maxX + 2, y: location.y)
            case .left:
                (atEdge, outward) = (location.x <= bounds.minX + 0.5, -dx)
                beyond = CGPoint(x: bounds.minX - 2, y: location.y)
            case .bottom:
                (atEdge, outward) = (location.y >= bounds.maxY - 1.5, dy)
                beyond = CGPoint(x: location.x, y: bounds.maxY + 2)
            case .top:
                (atEdge, outward) = (location.y <= bounds.minY + 0.5, -dy)
                beyond = CGPoint(x: location.x, y: bounds.minY - 2)
            }
            guard atEdge, !isDesktop(beyond) else { continue }
            pinned = true
            if outward < 0, pushing == edge { pushing = nil }
            guard outward > 0 else { continue }
            if pushing != edge || now - pushLast > Self.pushPause {
                pushing = edge
                pushStart = now
                pushAmount = 0
            }
            pushLast = now
            let rule = edge == .top || edge == .bottom ? Self.firmPush : Self.sidePush
            if now - pushStart >= rule.settle { pushAmount += outward }
            guard now - pushStart >= rule.duration, pushAmount >= rule.travel else { return nil }
            pushing = nil
            return edge
        }
        if !pinned { pushing = nil }
        return nil
    }

    /// A point of the display as 0...1 of its size.
    static func normalized(_ location: CGPoint, in bounds: CGRect) -> CGPoint {
        CGPoint(x: min(max((location.x - bounds.minX) / bounds.width, 0), 1),
                y: min(max((location.y - bounds.minY) / bounds.height, 0), 1))
    }

    /// Where the pointer lands when it comes back: the normalized point,
    /// kept just inside the display so it does not sit on an edge.
    static func landing(_ normalized: CGPoint, in bounds: CGRect) -> CGPoint? {
        guard bounds.width > 8, bounds.height > 8 else { return nil }
        return CGPoint(
            x: min(max(bounds.minX + normalized.x * bounds.width, bounds.minX + 2), bounds.maxX - 3),
            y: min(max(bounds.minY + normalized.y * bounds.height, bounds.minY + 2), bounds.maxY - 3))
    }
}
