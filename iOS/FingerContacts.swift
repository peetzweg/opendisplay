import Foundation

#if canImport(UIKit)
    import UIKit
#endif

// Each update is a complete snapshot. Lifted slots stay reserved until the next update.
struct FingerContacts<Key: Hashable> {
    private var active: [Key: TouchContact] = [:]
    mutating func sample(_ changes: [(Key, CGPoint, TouchContact.Phase)], video: CGRect) -> [TouchContact] {
        guard video.width > 0, video.height > 0 else { return cancel() }
        var frame = active.mapValues { TouchContact(slot: $0.slot, x: $0.x, y: $0.y, phase: .held) }
        for (key, p, phase) in changes {
            let slot: Int
            if phase == .down {
                guard frame[key] == nil, video.contains(p),
                    let free = (0..<2).first(where: { i in !frame.values.contains { $0.slot == i } })
                else { continue }
                slot = free
            } else if let old = frame[key] {
                slot = old.slot
            } else {
                continue
            }
            let x = (p.x - video.minX) / video.width
            let y = (p.y - video.minY) / video.height
            guard x.isFinite, y.isFinite else { return cancel() }
            frame[key] = TouchContact(slot: slot, x: min(1, max(0, x)), y: min(1, max(0, y)), phase: phase)
        }
        active = frame.filter { $0.value.phase == .held || $0.value.phase == .down }
        return frame.values.sorted { $0.slot < $1.slot }
    }
    mutating func cancel() -> [TouchContact] {
        defer { active.removeAll() }
        return active.values.sorted { $0.slot < $1.slot }.map {
            TouchContact(slot: $0.slot, x: $0.x, y: $0.y, phase: .cancelled)
        }
    }
}
#if canImport(UIKit)
    extension FingerContacts where Key == ObjectIdentifier {
        @MainActor mutating func capture(_ changed: Set<UITouch>, in view: UIView, video: CGRect)
            -> [TouchContact]
        {
            sample(
                changed.compactMap { touch -> (ObjectIdentifier, CGPoint, TouchContact.Phase)? in
                    guard touch.type == .direct else { return nil }
                    let phase: TouchContact.Phase
                    switch touch.phase {
                    case .began: phase = .down
                    case .moved, .stationary: phase = .held
                    case .ended: phase = .up
                    case .cancelled: phase = .cancelled
                    default: return nil
                    }
                    return (ObjectIdentifier(touch), touch.location(in: view), phase)
                }, video: video)
        }
    }
#endif
