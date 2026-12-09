import Foundation

/// Whether a newly shown receiver video window enters native fullscreen.
/// A receiver Mac acts as a display, so the default is fullscreen; the
/// user's last green-button choice sticks across sessions and relaunches.
struct FullscreenPreference {
    static let key = "receiverFullscreen"

    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    var wantsFullscreen: Bool {
        get { defaults.object(forKey: Self.key) as? Bool ?? true }
        nonmutating set { defaults.set(newValue, forKey: Self.key) }
    }
}

/// Whether the receiver uses the whole panel, including the menu-bar strip
/// beside a notch. Off by default: native fullscreen cannot cover that strip,
/// so this mode presents the video in a normal-level borderless window with
/// the menu bar hidden, and announces the full panel height to the sender.
struct NotchAreaPreference {
    static let key = "receiverUseNotchArea"

    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    var enabled: Bool {
        get { defaults.bool(forKey: Self.key) }
        nonmutating set { defaults.set(newValue, forKey: Self.key) }
    }
}
