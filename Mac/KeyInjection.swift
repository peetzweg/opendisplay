/// The receiving computer's own keyboard (PROTOCOL.md 6.9), decided as
/// values: which keyboard event a `macKey` message becomes, and what to lift
/// when the receiver goes away. `InputInjector` posts them.
struct KeyInjection {
    struct Stroke: Equatable {
        var keyCode: UInt16
        var down: Bool
        /// A modifier key. Posted as a key event for its key code all the
        /// same: that is how macOS takes a modifier going down or up and
        /// updates the state that turns Shift-period into ">".
        var modifier: Bool
        var flags: UInt64
        var isRepeat: Bool
    }

    private var keys: Set<Int> = []
    private var modifiers: Set<Int> = []

    /// Nil for the repeat or release of a key this receiver never pressed.
    mutating func apply(_ input: ReceiverInput.Key) -> Stroke? {
        if input.mod {
            // Caps Lock toggles; nothing of it stays held.
            if input.k != ReceiverInput.capsLockKeyCode {
                if input.down {
                    modifiers.insert(input.k)
                } else {
                    guard modifiers.remove(input.k) != nil else { return nil }
                }
            }
            return Stroke(keyCode: UInt16(input.k), down: input.down, modifier: true,
                          flags: input.f, isRepeat: false)
        }
        if input.down {
            if input.rep {
                guard keys.contains(input.k) else { return nil }
            } else {
                keys.insert(input.k)
            }
        } else {
            guard keys.remove(input.k) != nil else { return nil }
        }
        return Stroke(keyCode: UInt16(input.k), down: input.down, modifier: false,
                      flags: input.f, isRepeat: input.down && input.rep)
    }

    /// Ups for every key, then every modifier, still held: the connection
    /// went away mid-press. Keys first, while their modifiers still hold, so
    /// no app sees a different shortcut on the way out.
    mutating func releaseAll() -> [Stroke] {
        var strokes: [Stroke] = []
        for code in keys.sorted() {
            strokes.append(Stroke(keyCode: UInt16(code), down: false, modifier: false,
                                  flags: heldFlags, isRepeat: false))
        }
        keys.removeAll()
        for code in modifiers.sorted() {
            modifiers.remove(code)
            strokes.append(Stroke(keyCode: UInt16(code), down: false, modifier: true,
                                  flags: heldFlags, isRepeat: false))
        }
        return strokes
    }

    private var heldFlags: UInt64 {
        modifiers.reduce(0) { $0 | (ReceiverInput.modifierFlag(forKeyCode: $1) ?? 0) }
    }
}
