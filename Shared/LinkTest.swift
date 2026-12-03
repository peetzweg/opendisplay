import Foundation

/// The USB link test's contract between the Mac and the iPad
/// (`tools/hz120/link-test.sh`). Debug tooling: the Mac sends test frames only
/// with `-linkTest YES`; the iPad answers any it receives.
///
/// Question it answers: can the cable carry ProRes-sized frames (0.35–2.5 MB,
/// measured for 2420x1668) at 120 a second, and how long does one take to
/// arrive? No video encoder is involved: the frames are filler bytes sent
/// through the same connection, framing and receive path as video.
///
/// A test frame is the usual 4-byte big-endian length, then this payload:
/// an ASCII JSON header `{"linkTest":<seq>,"size":<bytes>,"snd":<Mac wall ms>}`,
/// one 0x00 byte, then 0xA5 filler up to `size` bytes in all. The filler has
/// no zero bytes, so it can never look like an Annex B start code to an iPad
/// build that predates the test (it would find no NAL units and drop it).
///
/// The iPad answers each one on the control channel with
/// `{"type":"linkTestAck","seq":<seq>,"rcv":<ms>}`, where `rcv` is when the
/// whole frame had arrived, in the Mac's wall clock via the ping offset
/// (omitted until the offset is known).
enum LinkTest {
    /// Mac launch argument (UserDefaults key): `-linkTest YES`.
    static let defaultsKey = "linkTest"
    /// The control message type of the iPad's answer.
    static let ackType = "linkTestAck"

    /// Frame sizes to try, bytes: the smallest and largest ProRes frames
    /// measured on this Mac, and one in between.
    static let sizes = [350_000, 1_000_000, 2_500_000]
    /// Paced phase: frames per size, sent at `pacedRate` a second.
    static let pacedFrames = 240
    static let pacedRate = 120.0
    /// Burst phase: frames per size, sent back to back (at most `maxBacklog`
    /// unanswered), to find the ceiling.
    static let burstFrames = 60
    /// Unanswered frames allowed before the paced phase skips a send instead
    /// of queueing more (so a slow link can't pile up memory).
    static let maxBacklog = 24

    // MARK: Real frames (ProRes check)
    //
    // With `-linkTestFrames <dir>` as well, the Mac sends real encoded frames
    // instead of filler: the files `tools/hz120/prores-bench.sh` wrote, listed
    // in `<dir>/frames.json` (`FrameSet`). Nothing is encoded during the test.
    // The header then also carries the codec and size:
    // `{"linkTest":<seq>,"size":<bytes>,"snd":<ms>,"codec":"apcs","w":2420,"h":1668}`
    // and everything after the 0x00 byte is the frame, as VideoToolbox
    // produced it. The iPad decodes it (hardware, if the iPad has it) and adds
    // to its ack how long that took:
    // `"dec"`: ms to decode into the renderer's format (8-bit 4:2:0 `420v`);
    // `"decNative"`: ms to decode into the decoder's own format;
    // `"decErr"`: the OSStatus, when either decode failed.

    /// Mac launch argument: directory holding `frames.json` and the frames.
    static let framesDirKey = "linkTestFrames"
    /// Real frames: how many to send per profile, at `pacedRate`.
    static let realFramesPerProfile = 240

    /// `<dir>/frames.json`, written by the ProRes bench.
    struct FrameSet: Codable {
        struct Profile: Codable {
            let name: String        // "proxy", "lt", "422"
            let codec: String       // FourCC: "apco", "apcs", "apcn"
            let width: Int
            let height: Int
            let files: [String]     // relative to the directory
        }
        let profiles: [Profile]
    }

    private static let headerStart = Data("{\"linkTest\":".utf8)

    static func makePayload(seq: Int, size: Int, sendMs: Double) -> Data {
        var data = Data("{\"linkTest\":\(seq),\"size\":\(size),\"snd\":\(sendMs)}".utf8)
        data.append(0)
        if data.count < size {
            data.append(Data(repeating: 0xA5, count: size - data.count))
        }
        return data
    }

    /// A real encoded frame as a test payload. `size` in the header is the
    /// whole payload, as for filler frames.
    static func makePayload(seq: Int, sendMs: Double, frame: Data,
                            codec: String, width: Int, height: Int) -> Data {
        let json = "{\"linkTest\":\(seq),\"size\":SIZE,\"snd\":\(sendMs),\"codec\":\"\(codec)\",\"w\":\(width),\"h\":\(height)}"
        // The size includes the header itself; two passes settle its digits.
        var size = json.utf8.count + 1 + frame.count
        size = json.replacingOccurrences(of: "SIZE", with: "\(size)").utf8.count + 1 + frame.count
        var data = Data(json.replacingOccurrences(of: "SIZE", with: "\(size)").utf8)
        data.append(0)
        data.append(frame)
        return data
    }

    /// True for a test frame's payload (cheap: compares the first 12 bytes).
    static func isTestFrame(_ payload: Data) -> Bool {
        payload.count > headerStart.count && payload.prefix(headerStart.count) == headerStart
    }

    struct Header {
        let seq: Int
        let size: Int
        let sendMs: Double
        /// Set for a real frame: FourCC, width, height.
        let codec: String?
        let width: Int?
        let height: Int?
        /// Offset of the first byte after the header's 0x00, from `startIndex`.
        let bodyOffset: Int
    }

    /// The header of a test frame, or nil if it isn't one.
    static func header(of payload: Data) -> Header? {
        guard isTestFrame(payload),
              let zero = payload.prefix(256).firstIndex(of: 0),
              let object = try? JSONSerialization.jsonObject(with: payload[payload.startIndex..<zero]),
              let json = object as? [String: Any],
              let seq = json["linkTest"] as? Int,
              let size = json["size"] as? Int,
              let sendMs = json["snd"] as? Double else { return nil }
        return Header(seq: seq, size: size, sendMs: sendMs,
                      codec: json["codec"] as? String,
                      width: json["w"] as? Int, height: json["h"] as? Int,
                      bodyOffset: payload.distance(from: payload.startIndex, to: zero) + 1)
    }

    /// FourCC string ("apcs") to its code, or nil if it isn't four ASCII bytes.
    static func fourCC(_ string: String) -> UInt32? {
        let bytes = Array(string.utf8)
        guard bytes.count == 4 else { return nil }
        return bytes.reduce(0) { ($0 << 8) | UInt32($1) }
    }
}
