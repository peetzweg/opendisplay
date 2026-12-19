import Foundation

/// Whether this Mac's keys go to the other Mac or stay here (issue #147).
/// Pure: the video view describes each key event and where the window and
/// pointer are, and acts on the decision.
///
/// The keys go there while the video window is key and the pointer is over
/// the video, or anywhere in full screen. Moving the pointer out of a
/// windowed video gives the keyboard back to this Mac; in full screen
/// macOS keeps its own shortcuts (app switcher, Spotlight) here anyway.
/// Command-Shift-Escape pauses and resumes it, so typing can be sent to
/// either Mac on purpose.
struct KeyCapture {
    struct Context: Equatable {
        /// The setting is on, the sender takes keys, and the session may
        /// carry them (the direct cable, or WiFi when allowed).
        var allowed: Bool
        var windowIsKey: Bool
        var pointerOverVideo: Bool
        var fullScreen: Bool
    }

    enum Hint: Equatable {
        /// The keys now go to the other Mac.
        case typingThere
        /// The keys stay on this Mac until the toggle is pressed again.
        case typingHere
    }

    enum Decision: Equatable {
        /// Send it on; show the hint first if there is one.
        case forward(hint: Hint?)
        /// Keep it from both Macs: the toggle itself.
        case swallow(hint: Hint?)
        /// Leave it to this Mac.
        case local
    }

    /// How long the "typing there" hint stays quiet after it was shown.
    static let hintInterval: TimeInterval = 30
    static let escapeKeyCode: UInt16 = 53
    private static let command: UInt64 = 0x10_0000
    private static let shift: UInt64 = 0x2_0000
    private static let control: UInt64 = 0x4_0000
    private static let option: UInt64 = 0x8_0000

    /// Paused with Command-Shift-Escape.
    private(set) var paused = false
    private var capturing = false
    private var lastHint: TimeInterval?
    private var swallowEscapeUp = false

    mutating func decide(_ key: KeyForwarder.Event, _ context: Context,
                         now: TimeInterval) -> Decision {
        guard context.allowed, context.windowIsKey else {
            capturing = false
            return .local
        }
        if key.kind == .down, Self.isToggle(key) {
            swallowEscapeUp = true
            guard !key.isRepeat else { return .swallow(hint: nil) }
            paused.toggle()
            capturing = false
            lastHint = now
            return .swallow(hint: paused ? .typingHere : .typingThere)
        }
        if key.kind == .up, key.keyCode == Self.escapeKeyCode, swallowEscapeUp {
            swallowEscapeUp = false
            return .swallow(hint: nil)
        }
        guard !paused, context.fullScreen || context.pointerOverVideo else {
            capturing = false
            return .local
        }
        var hint: Hint?
        if !capturing {
            capturing = true
            if lastHint.map({ now - $0 >= Self.hintInterval }) ?? true {
                hint = .typingThere
                lastHint = now
            }
        }
        return .forward(hint: hint)
    }

    /// Command-Shift-Escape, without Control or Option.
    private static func isToggle(_ key: KeyForwarder.Event) -> Bool {
        let held = key.flags & (command | shift | control | option)
        return key.keyCode == escapeKeyCode && held == command | shift
    }
}
