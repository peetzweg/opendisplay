import Foundation

/// Which of this Mac's screens the receiver offers as the display. Saved as
/// the display's UUID: display IDs are renumbered across restarts and replugs.
struct ScreenPreference {
    static let key = "receiverScreen"

    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    /// nil follows whichever screen is the main one.
    var screenID: String? {
        get { defaults.string(forKey: Self.key) }
        nonmutating set { defaults.set(newValue, forKey: Self.key) }
    }

    /// The offered screen's index in `connected` (main screen first). An
    /// unplugged choice falls back to the main screen but stays saved, so
    /// plugging it back in restores it.
    func index(in connected: [String]) -> Int? {
        guard !connected.isEmpty else { return nil }
        return screenID.flatMap(connected.firstIndex(of:)) ?? 0
    }
}
