import AppKit

/// Tag events at the actual posting site, after validation and no-op checks.
/// The marker stays inside CoreGraphics. It is not a wire field.
enum ForwardedPointer {
    static let marker: Int64 = 0x4f44_5054_524d_4f56

    static func isForwarded(_ event: CGEvent) -> Bool {
        event.getIntegerValueField(.eventSourceUserData) == marker ||
            event.getIntegerValueField(.eventSourceUnixProcessID) == Int64(getpid())
    }
}

/// The sampler sees a single desktop cursor. Only physical moves can enter
/// the local path. The first local event takes over even between USB packets.
struct CursorSources {
    struct Sample {
        let forwarded: Bool
        let reset: Bool
        let localPoints: [CGPoint]
    }

    private var recent: [CGPoint] = []
    private var updated = -1.0
    private var forwarded = false
    private var switched = false
    private var lastStamp: UInt64 = 0

    mutating func record(_ point: CGPoint, forwarded remote: Bool, at now: Double, stamp: UInt64 = 0) {
        // A delayed callback must not give the retired input its old path back.
        if stamp != 0 {
            guard stamp >= lastStamp else { return }
            lastStamp = stamp
        }
        if forwarded != remote {
            forwarded = remote
            switched = true
            recent.removeAll(keepingCapacity: true)
        }
        if now - updated > 0.012 { recent.removeAll(keepingCapacity: true) }
        updated = now
        guard !remote else { return }
        if recent.count == 6 { recent.removeFirst() }
        recent.append(point)
    }

    mutating func take(at now: Double) -> Sample {
        // Only a fallback for lost or unavailable event taps. A real local
        // event above always cancels the bypass immediately.
        if forwarded && now - updated >= 0.15 {
            forwarded = false
            switched = true
        }
        defer {
            switched = false
            recent.removeAll(keepingCapacity: true)
        }
        return Sample(forwarded: forwarded, reset: switched,
                      localPoints: now - updated <= 0.012 ? recent : [])
    }
}
