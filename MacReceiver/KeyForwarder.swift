/// This Mac's own keyboard while the video window has it, as `macKey`
/// messages for the sender (issue #147, PROTOCOL.md 6.9). Pure: the video
/// view describes each AppKit key event and sends what comes back.
///
/// Only what went down here goes out: a key or modifier pressed before the
/// window had the keyboard keeps its repeats and its release where it was
/// pressed, and a modifier held from before is left out of the flags. That
/// way the sender never sees a release without its press, nor a shortcut
/// the user started somewhere else.
struct KeyForwarder {
    struct Event {
        enum Kind { case down, up, flags }
        var kind: Kind
        var keyCode: UInt16
        var isRepeat: Bool
        /// `NSEvent.modifierFlags.rawValue`.
        var flags: UInt64
    }

    /// Flags that are facts about the key or the keyboard, not about a key
    /// held here: Caps Lock and the numeric pad.
    private static let passedOn: UInt64 = 0x1_0000 | 0x20_0000

    private var keys: Set<Int> = []
    private var modifiers: Set<Int> = []

    var holdsKeys: Bool { !keys.isEmpty || !modifiers.isEmpty }

    mutating func key(_ event: Event) -> [ReceiverInput.Key] {
        let code = Int(event.keyCode)
        guard (0...127).contains(code) else { return [] }
        switch event.kind {
        case .down:
            if event.isRepeat {
                guard keys.contains(code) else { return [] }
            } else {
                keys.insert(code)
            }
            return [ReceiverInput.Key(k: code, down: true, mod: false, rep: event.isRepeat,
                                      f: flags(event.flags))]
        case .up:
            guard keys.remove(code) != nil else { return [] }
            return [ReceiverInput.Key(k: code, down: false, mod: false, rep: false,
                                      f: flags(event.flags))]
        case .flags:
            if code == ReceiverInput.capsLockKeyCode {
                let on = event.flags & 0x1_0000 != 0
                return [ReceiverInput.Key(k: code, down: on, mod: true, rep: false,
                                          f: flags(event.flags))]
            }
            guard let bit = ReceiverInput.modifierFlag(forKeyCode: code) else { return [] }
            // The flag is shared by the left and right key: while it is set,
            // a key we hold can only be coming up.
            let down: Bool
            if event.flags & bit == 0 || modifiers.contains(code) {
                guard modifiers.remove(code) != nil else { return [] }
                down = false
            } else {
                modifiers.insert(code)
                down = true
            }
            return [ReceiverInput.Key(k: code, down: down, mod: true, rep: false,
                                      f: flags(event.flags))]
        }
    }

    /// Lifts every key, then every modifier, held through this window: it
    /// lost the keyboard, closed, or the sender went away.
    mutating func releaseAll() -> [ReceiverInput.Key] {
        var released: [ReceiverInput.Key] = []
        for code in keys.sorted() {
            released.append(ReceiverInput.Key(k: code, down: false, mod: false, rep: false,
                                              f: heldFlags))
        }
        keys.removeAll()
        for code in modifiers.sorted() {
            modifiers.remove(code)
            released.append(ReceiverInput.Key(k: code, down: false, mod: true, rep: false,
                                              f: heldFlags))
        }
        return released
    }

    /// The modifiers held here, plus the pass-through facts of this event.
    private func flags(_ raw: UInt64) -> UInt64 {
        heldFlags | (raw & Self.passedOn)
    }

    private var heldFlags: UInt64 {
        modifiers.reduce(0) { $0 | (ReceiverInput.modifierFlag(forKeyCode: $1) ?? 0) }
    }
}
