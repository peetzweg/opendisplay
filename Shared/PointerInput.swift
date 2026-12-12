// Compiled into the Mac sender, the Mac receiver and iOS (Shared/). Keep it
// Foundation-only.

import Foundation

/// A receiving computer's own mouse on the stream (issue #147, PROTOCOL.md
/// 6.9). The receiver sends where its pointer is over the video and what its
/// buttons and scroll wheel do; the sender posts them as mouse events on the
/// virtual display, so a spare Mac used as a display is also the mouse for it.
///
/// The message shapes are those proposed for an iPad's trackpad in #316
/// (`pointer`, `trackpadScroll`), so both kinds of receiver can speak one
/// dialect. They are gated on the sender's `welcome.input`, not on a `pv`
/// bump: senders that predate them never get them.
enum PointerInput {
    static let pointerType = "pointer"
    static let scrollType = "trackpadScroll"
    /// The `welcome.input` entry with which a sender takes both messages.
    static let capability = "pointer"

    /// Caps Lock, Shift, Control, Option, Command and the numeric pad: the
    /// device-independent bits AppKit and CGEventFlags share. Anything else
    /// is refused rather than posted.
    static let modifierMask: UInt64 = 0x3f_0000
    static let maxScroll = 10_000.0

    enum Phase: String { case began, moved, ended, cancelled }

    /// A JSON number, whichever way it was boxed. A JSON `true` is not one.
    static func number(_ value: Any?) -> Double? {
        guard let number = value as? NSNumber,
              CFGetTypeID(number) != CFBooleanGetTypeID() else { return nil }
        return number.doubleValue
    }

    /// Does this sender's `welcome` say it takes `pointer`?
    static func senderAccepts(welcome: [String: Any]) -> Bool {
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
                  let x = PointerInput.number(json["x"]), let y = PointerInput.number(json["y"]),
                  let button = PointerInput.number(json["button"]).flatMap({ Int(exactly: $0) }),
                  let clicks = PointerInput.number(json["clicks"]).flatMap({ Int(exactly: $0) }),
                  let mod = PointerInput.number(json["mod"]).flatMap({ UInt64(exactly: $0) })
            else { return nil }
            self.init(phase: phase, x: x, y: y, button: button, clicks: clicks, mod: mod,
                      t: PointerInput.number(json["t"]))
            guard isValid else { return nil }
        }

        var isValid: Bool {
            (0...1).contains(x) && (0...1).contains(y)
                && (1...3).contains(button) && (1...3).contains(clicks)
                && mod & ~PointerInput.modifierMask == 0
        }

        var json: [String: Any] {
            var json: [String: Any] = ["type": PointerInput.pointerType, "phase": phase.rawValue,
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
                  let dx = PointerInput.number(json["dx"]), let dy = PointerInput.number(json["dy"]),
                  let mod = PointerInput.number(json["mod"]).flatMap({ UInt64(exactly: $0) })
            else { return nil }
            self.init(phase: phase, dx: dx, dy: dy, mod: mod)
            guard isValid else { return nil }
        }

        var isValid: Bool {
            abs(dx) <= PointerInput.maxScroll && abs(dy) <= PointerInput.maxScroll
                && mod & ~PointerInput.modifierMask == 0
                && (phase == .began || phase == .changed || (dx == 0 && dy == 0))
        }

        var json: [String: Any] {
            ["type": PointerInput.scrollType, "phase": phase.rawValue, "dx": dx, "dy": dy, "mod": mod]
        }
    }
}
