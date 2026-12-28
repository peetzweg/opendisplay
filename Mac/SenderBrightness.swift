import Foundation

/// The sender's view of one receiver's backlight (PROTOCOL.md 6.9): the level
/// the menu shows. A change made here shows at once; the receiver's reports
/// and hellos update it, except for a moment after a change made here, so a
/// late echo of an older step cannot pull the slider back during a drag.
struct SenderBrightness {
    static let echoWindow: TimeInterval = 0.6

    /// What the menu shows; nil while the receiver does not offer it.
    private(set) var shown: Double?
    private var lastLocalSetAt: TimeInterval?

    /// A hello: offered with this level, or not offered (nil).
    mutating func hello(level: Double?, now: TimeInterval) {
        guard let level else {
            shown = nil
            return
        }
        if shown == nil || !inEchoWindow(now) { shown = level }
    }

    /// The receiver reported its level.
    mutating func report(_ level: Double, now: TimeInterval) {
        guard shown != nil, !inEchoWindow(now) else { return }
        shown = level
    }

    /// A level chosen on this Mac (slider, keys, another app). Returns the
    /// level to send, clamped, or nil while the receiver does not offer it.
    mutating func localSet(_ level: Double, now: TimeInterval) -> Double? {
        guard shown != nil else { return nil }
        let clamped = min(max(level, 0), 1)
        shown = clamped
        lastLocalSetAt = now
        return clamped
    }

    private func inEchoWindow(_ now: TimeInterval) -> Bool {
        guard let lastLocalSetAt else { return false }
        return now - lastLocalSetAt < Self.echoWindow
    }
}

/// The desk level: the last level chosen on this Mac for a device, sent again
/// on each new connection so the device returns to it after every lock.
/// Only changes made on this Mac save it; a report from the device never
/// does, or auto-brightness and the device's own restore would overwrite it.
enum DeskBrightnessStore {
    static func key(installID: String) -> String { "brightness." + installID }

    static func load(key: String, from defaults: UserDefaults = .standard) -> Double? {
        guard let level = defaults.object(forKey: key) as? Double else { return nil }
        return BrightnessOffer.valid(level)
    }

    static func save(_ level: Double, key: String, to defaults: UserDefaults = .standard) {
        defaults.set(level, forKey: key)
    }
}
