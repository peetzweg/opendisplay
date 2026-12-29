struct TouchContact: Codable, Equatable {
    enum Phase: String, Codable { case down, held, up, cancelled }
    let slot: Int
    let x, y: Double
    let phase: Phase
}

/// A full frame includes the final positions of fingers that were just lifted.
struct TouchSequence {
    private(set) var active = [Int: TouchContact]()

    mutating func accept(_ frame: [TouchContact]) -> Bool {
        let slots = Set(frame.map(\.slot))
        guard (1...2).contains(frame.count), slots.count == frame.count,
            Set(active.keys).isSubset(of: slots),
            frame.allSatisfy({ point in
                (0...1).contains(point.slot) && (0...1).contains(point.x) && (0...1).contains(point.y)
                    && (active[point.slot] == nil) == (point.phase == .down)
            })
        else { return false }
        for point in frame {
            active[point.slot] = point.phase == .up || point.phase == .cancelled ? nil : point
        }
        return true
    }
}
