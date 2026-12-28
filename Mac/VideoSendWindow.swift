import Foundation

/// Accounting is scoped to a single TCP connection. Only throttle before
/// encoding, so no reference frame is discarded. Count UDP tickets at their
/// actual TCP size, not the size of the corresponding video payload.
struct VideoSendWindow {
    private(set) var count = 0
    private(set) var bytes = 0
    private(set) var peak = 0
    private(set) var longestMs = 0
    private(set) var longestEncodeMs = 0
    private(set) var maxFrame = 0
    private(set) var blocked = 0

    func full(highRate: Bool) -> Bool {
        count >= 3 || (highRate && (bytes >= 850_000 || (count >= 2 && bytes >= 500_000)))
    }

    mutating func start(bytes size: Int) {
        bytes += size
        count += 1
        peak = max(peak, bytes)
    }

    mutating func complete(bytes size: Int, elapsed: Double) {
        bytes -= size
        count -= 1
        longestMs = max(longestMs, Int((elapsed * 1000).rounded()))
    }

    mutating func noteEncode(bytes: Int, seconds: Double) {
        maxFrame = max(maxFrame, bytes)
        longestEncodeMs = max(longestEncodeMs, Int((seconds * 1000).rounded()))
    }

    mutating func noteBlocked() { blocked += 1 }

    mutating func report() -> String {
        let line = "transition: maxBytes=\(maxFrame) queuedBytes=\(peak) maxEncodeMs=\(longestEncodeMs) maxSendMs=\(longestMs) skipped=\(blocked)"
        longestMs = 0
        longestEncodeMs = 0
        peak = bytes
        maxFrame = 0
        blocked = 0
        return line
    }
}
