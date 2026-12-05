import Foundation

/// Mac sound and iPad brightness, Mac → iPad (additive at pv 3; PROTOCOL.md).
///
/// **Brightness.** The receiver announces the panel's brightness in `hello`
/// (`hello.brightness`, 0...1), which also says it can take `brightness`
/// messages. The sender sends `{"type":"brightness","value":0.42}` to set it.
/// The receiver sends the same message back when the brightness changes on
/// the device itself (Control Center), so both ends show one value. A sender
/// never sends `brightness` to a receiver whose hello had no `brightness`.
///
/// **Sound.** The Mac has a Core Audio output device, "iPad (OpenDisplay)"
/// (tools/audio-driver), that loops whatever plays to it back to OpenDisplay.
/// The receiver listens for sound on its own TCP port, announced as
/// `hello.audioPort`, so audio never waits behind a large video frame on the
/// main connection. The sender dials it (over usbmux or Wi-Fi, as for the
/// main connection) and sends 4-byte big-endian length-prefixed frames:
/// - first, one JSON frame:
///   `{"type":"audioHello","rate":48000,"channels":2,"format":"s16le","token":"<hello.audioToken>"}`.
///   The receiver closes the connection if the token doesn't match the one
///   it put in its current hello, so a stale or stray connection can't attach
///   to the wrong session;
/// - then audio frames: an `AudioBlockHeader` (16 bytes, little-endian),
///   then `frames * channels` interleaved signed 16-bit little-endian samples.
/// The device applies the Mac's volume and mute before the samples leave the
/// Mac, so the Mac's volume keys set what the iPad plays; the iPad's own
/// volume buttons set its output level on top.
enum MediaControls {
    /// Control message type, both directions.
    static let brightnessType = "brightness"
    /// `hello` keys (receiver → sender).
    static let helloBrightnessKey = "brightness"
    static let helloAudioPortKey = "audioPort"
    static let helloAudioTokenKey = "audioToken"

    /// The audio connection's first frame.
    static let audioHelloType = "audioHello"
    static let sampleRate = 48_000
    static let channels = 2
    static let sampleFormat = "s16le"
    /// Frames per audio block: 5 ms at 48 kHz.
    static let framesPerBlock = 240
    /// The receiver's jitter buffer: it starts playing once this much is
    /// queued, and trims the *oldest* audio (never flushes all of it) when
    /// more than `maxQueuedMs` is queued, so latency can't creep. Over Wi-Fi
    /// the official receiver doubles both (80 / 160 ms).
    static let targetQueuedMs = 40
    static let maxQueuedMs = 80

    /// The receiver's audio port: the main port + 2 (main 9000, cursor UDP
    /// 9001, audio TCP 9002).
    static func audioPort(forMainPort port: UInt16) -> UInt16 { port &+ 2 }

    /// The Core Audio device the Mac reads from.
    static let deviceUID = "OpenDisplayAudio_UID"
    static let deviceName = "iPad (OpenDisplay)"

    /// One brightness key press, as macOS steps its own displays: 1/16, or
    /// 1/64 with Option+Shift held.
    static let brightnessStep = 1.0 / 16.0
    static let fineBrightnessStep = 1.0 / 64.0
}

/// The 16-byte header before each audio block's samples (little-endian).
struct AudioBlockHeader {
    static let size = 16
    static let magic: UInt32 = 0x3141_444F   // "ODA1" read as little-endian bytes
    /// Increments by one per block; a gap means blocks were dropped.
    var sequence: UInt32
    /// Sample frames in this block (`framesPerBlock` normally).
    var frames: UInt32
    /// When the first sample was captured, Mac wall-clock ms modulo 2^32
    /// (for latency logging with the ping clock offset; wraps every ~49 days).
    var captureMsLow: UInt32

    func encoded() -> Data {
        var data = Data(capacity: Self.size)
        for value in [Self.magic, sequence, frames, captureMsLow] {
            withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) }
        }
        return data
    }

    init(sequence: UInt32, frames: UInt32, captureMsLow: UInt32) {
        self.sequence = sequence
        self.frames = frames
        self.captureMsLow = captureMsLow
    }

    /// Parses the header at the start of `data`, or nil if it isn't one.
    init?(_ data: Data) {
        guard data.count >= Self.size else { return nil }
        func word(_ i: Int) -> UInt32 {
            data.withUnsafeBytes { raw in
                UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: i * 4, as: UInt32.self))
            }
        }
        guard word(0) == Self.magic else { return nil }
        sequence = word(1)
        frames = word(2)
        captureMsLow = word(3)
    }
}
