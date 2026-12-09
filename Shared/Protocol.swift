// Compiled into BOTH the Mac and iOS targets (see project.yml `sources`).
// Keep this Foundation-only so it stays platform-neutral.

import Foundation

/// The wire-protocol contract between the two apps, decoupled from the app's
/// marketing version. See COMPATIBILITY.md.
///
/// Bumped only when the wire changes, not every release, so UI-only releases
/// never trigger a compatibility event. A peer that advertises no version is
/// protocol 1 — that's every install in the field that predates the handshake.
enum WireProtocol {
    /// The protocol version this build speaks.
    static let version = 3

    /// Protocol version that introduced Apple Pencil / proximity wire messages.
    /// Peers below this get pencil input as legacy `touch` events.
    static let pencilWireVersion = 3

    /// Oldest peer protocol version this build still supports. Stays at 1
    /// (support everything) until a deliberate two-phase breaking change
    /// raises it — raising this is what turns "peer too old" into a hard gate.
    static let minSupportedPeer = 1

    /// A peer that advertises no `pv` is defined as protocol 1.
    static let assumedWhenAbsent = 1
}

/// Control-message `type` strings introduced with the handshake. The pre-
/// existing types (`hello`, `ping`, `pong`, `touch`, …) stay inline for now to
/// keep this change additive and low-risk; unify later if we do a wider pass.
enum WireMessage {
    static let welcome = "welcome"                  // Mac -> phone: Mac's pv + min supported
    static let updateRequired = "updateRequired"    // Mac -> phone: peer is below the Mac's floor
    static let sleeping = "sleeping"                // phone -> Mac: device locked, reconnect on wake
    static let closing = "closing"                  // phone -> Mac: app quit, end the session for good
    static let streamConfig = "streamConfig"        // Mac -> receiver: selected video operating point
    static let power = "power"                      // Mac -> receiver: shut down (PROTOCOL.md 6.6)
}

/// Input features a sender announces in `welcome.input` (PROTOCOL.md 6.2).
/// Additive at pv 3, no bump: a receiver uses a feature only when the sender
/// lists it, so an older sender keeps getting the touch stream it understands.
enum InputFeature {
    /// `touch` may carry `button: "right"` (long press, two-finger tap).
    static let button = "button"
    /// `scroll` may carry `phase` (trackpad scroll and momentum phases).
    static let scrollPhase = "scrollPhase"
    /// `magnify` messages (two-finger pinch → trackpad magnify gesture).
    static let magnify = "magnify"
    /// `gesture` messages: system actions (Mission Control, Spaces, …) named
    /// in `welcome.actions`.
    static let gesture = "gesture"
    /// `rotate` messages (two-finger rotation → trackpad rotate gesture).
    static let rotate = "rotate"
    /// `pencil` and `proximity` may carry `tool: "eraser"` (Pencil double-tap
    /// toggles it); absent means the pen tip.
    static let eraser = "eraser"
    /// `touches` frames: raw multi-touch for touch passthrough, injected as
    /// trusted touch events into a debug-Chrome tab (touch-passthrough/PLAN.md).
    static let touches = "touches"

    /// Everything this build's sender handles, as announced in `welcome`.
    static let sender = [button, scrollPhase, magnify, gesture, rotate, eraser, touches]
}

/// Features a receiver announces in `hello.features`, so the sender only
/// sends what that receiver asked for.
enum ReceiverFeature {
    /// Send `touchRegions`: where a touch goes to a debug-Chrome tab.
    static let touchRegions = "touchRegions"
    /// The receiver presents a Display P3 stream exactly (a P3 Metal layer),
    /// so the sender may make its display, capture and stream P3.
    static let p3Video = "p3Video"
}

/// The end of the stylus a `pencil` or `proximity` message is for.
enum PencilTool: String {
    case pen, eraser
}

/// Extra `pencil` message keys. A Mac that doesn't know them ignores them.
enum PencilWire {
    /// true on a sample UIKit *predicted* (`UIEvent.predictedTouches(for:)`)
    /// rather than measured. Sent only when the iPad's "Predict Pencil
    /// strokes" setting is on. The Mac injects it like any move (an app can't
    /// take ink back), but leaves it out of its input-latency stats.
    static let predictedKey = "pred"
}

/// What a `power` message asks the receiver to do (PROTOCOL.md 6.6). The
/// wire says what, each receiver platform decides how.
enum PowerAction: String, CaseIterable {
    case shutdown
}

/// One receiver-supported operating envelope. Every non-nil limit in an
/// entry applies together; multiple entries for the same codec are alternatives.
/// Codec names stay strings so older builds can ignore future codecs.
struct VideoCapability: Codable, Equatable {
    let codec: String
    let maxWidth: Int?
    let maxHeight: Int?
    let maxFrameRate: Int?
    let maxPixelsPerSecond: Int?

    init(codec: String, maxWidth: Int? = nil, maxHeight: Int? = nil,
         maxFrameRate: Int? = nil, maxPixelsPerSecond: Int? = nil) {
        self.codec = codec
        self.maxWidth = maxWidth
        self.maxHeight = maxHeight
        self.maxFrameRate = maxFrameRate
        self.maxPixelsPerSecond = maxPixelsPerSecond
    }
}
