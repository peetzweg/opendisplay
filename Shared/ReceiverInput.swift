// Compiled into the Mac sender, the Mac receiver and iOS (Shared/). Keep it
// Foundation-only.

import Foundation

/// A receiving computer's own mouse and keyboard on the stream (issue #147,
/// PROTOCOL.md 6.9). The receiver sends where its pointer is over the video,
/// what its buttons, scroll wheel and keys do; the sender posts them as input
/// events, so a spare Mac used as a display is also the mouse and keyboard
/// for the Mac it shows.
///
/// The message shapes are those proposed for an iPad's trackpad in #316
/// (`pointer`, `trackpadScroll`), so both kinds of receiver can speak one
/// dialect. They are gated on the sender's `welcome.input`, not on a `pv`
/// bump: senders that predate them never get them.
enum ReceiverInput {
    static let pointerType = "pointer"
    static let scrollType = "trackpadScroll"
    static let keyType = "macKey"
    /// The `welcome.input` entry with which a sender takes `pointer` and
    /// `trackpadScroll`.
    static let pointerCapability = "pointer"
    /// The `welcome.input` entry with which a sender takes `macKey`.
    static let keyCapability = "key"

    /// Caps Lock, Shift, Control, Option, Command and the numeric pad: the
    /// device-independent bits AppKit and CGEventFlags share. Anything else
    /// is refused rather than posted.
    static let modifierMask: UInt64 = 0x3f_0000
    static let maxScroll = 10_000.0
    /// What a key may carry: the six, plus Function (fn) for its own key and
    /// the keys it changes.
    static let keyModifierMask: UInt64 = modifierMask | 0x80_0000

    /// The flag a modifier key holds while it is down: both Commands,
    /// Shifts, Options and Controls, and Function. Nil for every other key,
    /// Caps Lock included, which toggles instead.
    static func modifierFlag(forKeyCode code: Int) -> UInt64? {
        switch code {
        case 54, 55: return 0x10_0000   // Command
        case 56, 60: return 0x2_0000    // Shift
        case 58, 61: return 0x8_0000    // Option
        case 59, 62: return 0x4_0000    // Control
        case 63: return 0x80_0000       // Function
        default: return nil
        }
    }
    static let capsLockKeyCode = 57

    enum Phase: String { case began, moved, ended, cancelled }

    /// A JSON number, whichever way it was boxed. A JSON `true` is not one.
    static func number(_ value: Any?) -> Double? {
        guard let number = value as? NSNumber,
              CFGetTypeID(number) != CFBooleanGetTypeID() else { return nil }
        return number.doubleValue
    }

    /// A JSON boolean, and only that.
    static func flag(_ value: Any?) -> Bool? {
        guard let number = value as? NSNumber,
              CFGetTypeID(number) == CFBooleanGetTypeID() else { return nil }
        return number.boolValue
    }

    /// Does this sender's `welcome` list `capability` in `input`?
    static func senderAccepts(_ capability: String, welcome: [String: Any]) -> Bool {
        (welcome["input"] as? [String])?.contains(capability) == true
    }

    /// `pointer`: `x`, `y` normalized in the video (section 7). A `moved`
    /// with no button held is a hover; with one held, a drag. `button` 1 is
    /// the primary button, 2 the secondary, 3 the middle; `clicks` 1 to 3.
    struct Pointer: Equatable {
        var phase: Phase
        var x: Double
        var y: Double
        var button: Int
        var clicks: Int
        var mod: UInt64
        /// Event time on the sender's clock, as in `touch`; optional.
        var t: Double?

        init(phase: Phase, x: Double, y: Double, button: Int, clicks: Int, mod: UInt64, t: Double?) {
            self.phase = phase
            self.x = x
            self.y = y
            self.button = button
            self.clicks = clicks
            self.mod = mod
            self.t = t
        }

        /// Nil for anything a sender must not turn into input.
        init?(json: [String: Any]) {
            guard let phase = (json["phase"] as? String).flatMap(Phase.init(rawValue:)),
                  let x = ReceiverInput.number(json["x"]), let y = ReceiverInput.number(json["y"]),
                  let button = ReceiverInput.number(json["button"]).flatMap({ Int(exactly: $0) }),
                  let clicks = ReceiverInput.number(json["clicks"]).flatMap({ Int(exactly: $0) }),
                  let mod = ReceiverInput.number(json["mod"]).flatMap({ UInt64(exactly: $0) })
            else { return nil }
            self.init(phase: phase, x: x, y: y, button: button, clicks: clicks, mod: mod,
                      t: ReceiverInput.number(json["t"]))
            guard isValid else { return nil }
        }

        var isValid: Bool {
            (0...1).contains(x) && (0...1).contains(y)
                && (1...3).contains(button) && (1...3).contains(clicks)
                && mod & ~ReceiverInput.modifierMask == 0
        }

        var json: [String: Any] {
            var json: [String: Any] = ["type": ReceiverInput.pointerType, "phase": phase.rawValue,
                                       "x": x, "y": y, "button": button, "clicks": clicks,
                                       "mod": mod]
            if let t { json["t"] = t }
            return json
        }
    }

    /// `trackpadScroll`: `dx`, `dy` in points of the sender's desktop, with
    /// the sign of the receiver's own scrolling (its natural-scrolling
    /// setting already applied). `ended` and `cancelled` carry no travel.
    struct Scroll: Equatable {
        enum Phase: String { case began, changed, ended, cancelled }
        var phase: Phase
        var dx: Double
        var dy: Double
        var mod: UInt64

        init(phase: Phase, dx: Double, dy: Double, mod: UInt64) {
            self.phase = phase
            self.dx = dx
            self.dy = dy
            self.mod = mod
        }

        init?(json: [String: Any]) {
            guard let phase = (json["phase"] as? String).flatMap(Phase.init(rawValue:)),
                  let dx = ReceiverInput.number(json["dx"]), let dy = ReceiverInput.number(json["dy"]),
                  let mod = ReceiverInput.number(json["mod"]).flatMap({ UInt64(exactly: $0) })
            else { return nil }
            self.init(phase: phase, dx: dx, dy: dy, mod: mod)
            guard isValid else { return nil }
        }

        var isValid: Bool {
            abs(dx) <= ReceiverInput.maxScroll && abs(dy) <= ReceiverInput.maxScroll
                && mod & ~ReceiverInput.modifierMask == 0
                && (phase == .began || phase == .changed || (dx == 0 && dy == 0))
        }

        var json: [String: Any] {
            ["type": ReceiverInput.scrollType, "phase": phase.rawValue, "dx": dx, "dy": dy, "mod": mod]
        }
    }

    /// `macKey`: a key of the receiver's own keyboard, as in `portalKey`
    /// (6.8). `k` is the macOS virtual key code, so the sender's own layout
    /// and input method make the characters. With `mod` a modifier key
    /// changed and `down` says which way; `rep` marks auto-repeat, at the
    /// receiver's own rate. `f` is the modifier flags that hold for it.
    struct Key: Equatable {
        var k: Int
        var down: Bool
        var mod: Bool
        var rep: Bool
        var f: UInt64

        init(k: Int, down: Bool, mod: Bool, rep: Bool, f: UInt64) {
            self.k = k
            self.down = down
            self.mod = mod
            self.rep = rep
            self.f = f
        }

        init?(json: [String: Any]) {
            guard let k = ReceiverInput.number(json["k"]).flatMap({ Int(exactly: $0) }),
                  let down = ReceiverInput.flag(json["down"]),
                  let mod = ReceiverInput.flag(json["mod"]),
                  let rep = ReceiverInput.flag(json["rep"]),
                  let f = ReceiverInput.number(json["f"]).flatMap({ UInt64(exactly: $0) })
            else { return nil }
            self.init(k: k, down: down, mod: mod, rep: rep, f: f)
            guard isValid else { return nil }
        }

        var isValid: Bool {
            (0...127).contains(k) && f & ~ReceiverInput.keyModifierMask == 0
        }

        var json: [String: Any] {
            ["type": ReceiverInput.keyType, "k": k, "down": down, "mod": mod, "rep": rep, "f": f]
        }
    }
}
