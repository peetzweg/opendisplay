import Foundation

/// All rates in bits/s. Only the live session changes. Idle desktops don't
/// generate enough samples to draw conclusions from a low frame count.
struct WirelessRate {
    static let key = "adaptiveWiFiBitrate"

    private(set) var target = 0
    private var good = 0
    private var ceiling = 0

    mutating func next(limit: Int, rtt: Double, jitter: Double, drops: Int, fps: Double) -> Int {
        if ceiling != limit { ceiling = limit; target = limit; good = 0 }
        guard limit > 0, rtt.isFinite, jitter.isFinite, rtt >= 0 else { return target }
        let floor = min(limit, max(3_000_000, limit / 4))
        if drops >= 2 || (fps >= 8 && (rtt > 45 || jitter > 28)) {
            good = 0
            target = max(floor, target * 3 / 4)
        } else if drops == 0 && fps >= 8 && rtt < 25 && jitter < 14 {
            good += 1
            if good >= 2 {
                target = min(limit, target + max(500_000, limit / 12))
                good = 0
            }
        } else { good = 0 }
        return target
    }
}
