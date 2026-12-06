import Foundation

/// Experimental ProRes video path, Mac → iPad (debug tooling,
/// `tools/hz120/README.md`, "ProRes checks"). Off unless the Mac is launched
/// with `-proresEncoder hw` or `-proresEncoder sw` AND the iPad announced
/// `ReceiverFeature`-style support in its hello (`helloFeature`). Otherwise
/// the stream is HEVC as always.
///
/// Why: HEVC encoding is 15–18 ms of the Pencil-to-glass time; ProRes encodes
/// in about 3 ms. The frames are far bigger (LT: ~130 KB for a plain page,
/// ~820 KB for a busy desktop at 2420x1668), but the USB path carried 1 MB
/// frames at 120/s in about 5 ms, and the iPad decodes LT in about 2 ms.
///
/// Wire: the same 4-byte length framing as video. The payload starts with the
/// usual telemetry JSON plus three keys, then one 0x00 byte, then the frame
/// exactly as VideoToolbox produced it (ProRes frames are self-contained; no
/// parameter sets, no keyframes):
/// `{"cap":<ms>,"snd":<ms>,"prores":"apcs","w":2420,"h":1668}` 0x00 <frame>
/// `cap` means what it means for HEVC: the Mac's wall-clock ms immediately
/// before the frame was handed to the encoder.
enum ProResStream {
    /// The iPad adds this to its hello `features` when it can decode ProRes LT
    /// in hardware (`VTIsHardwareDecodeSupported`).
    static let helloFeature = "proresLT"

    /// The Mac's everyday setting ("Low-latency Pencil"), on by default
    /// (registered at launch in OpenSidecarMacApp): ProRes LT on the hardware
    /// encoder at a 110 fps cap, only over the USB cable, only to an iPad
    /// that announced `helloFeature`. Measured 2026-12-02: newest Pencil
    /// sample 42.6 ms on glass against HEVC's 50.9 (tools/hz120/README.md).
    static let everydayKey = "lowLatencyPencil"
    /// The stream and virtual-display rate in that mode: at a full 120 the
    /// iPad's two-refresh display queue held one extra frame (~5 ms); at 110
    /// it drained.
    static let everydayFramesPerSecond = 110
    /// Set while a ProRes session runs, cleared when it ends cleanly. Found
    /// set at launch, the last ProRes session ended in a crash or a panic, so
    /// the everyday setting is switched off before it can restart one (a
    /// leftover setting plus open-at-login restarted a crashing stream once).
    static let sessionMarkerKey = "proresSessionActive"

    /// Mac launch argument: `hw` (the ProRes engine, AppleProResHW) or `sw`
    /// (VideoToolbox's software encoder, which runs in VTEncoderXPCService).
    static let encoderKey = "proresEncoder"
    /// Mac launch argument: `lt` (default), `proxy` or `422`. Proxy visibly
    /// softens text (27.6 dB on black text against LT's 53.7 dB).
    static let profileKey = "proresProfile"

    /// Frames larger than this are dropped and counted, not sent: 1.2 MB is
    /// under the ~1.5 MB per frame the cable carries at 120/s (190 MB/s).
    static let maxFrameBytes = 1_200_000

    /// FourCC, software encoder ID and hardware encoder ID per profile
    /// (`tools/hz120/prores-bench --list` on this Mac, macOS 27.2).
    struct Profile {
        let name: String
        let fourCC: String
        let softwareEncoderID: String
        let hardwareEncoderID: String
    }

    static let profiles: [Profile] = [
        Profile(name: "lt", fourCC: "apcs",
                softwareEncoderID: "com.apple.videotoolbox.videoencoder.prores-422lt",
                hardwareEncoderID: "com.apple.videotoolbox.videoencoder.appleproreshw.422lt"),
        Profile(name: "proxy", fourCC: "apco",
                softwareEncoderID: "com.apple.videotoolbox.videoencoder.prores-422proxy",
                hardwareEncoderID: "com.apple.videotoolbox.videoencoder.appleproreshw.422proxy"),
        Profile(name: "422", fourCC: "apcn",
                softwareEncoderID: "com.apple.videotoolbox.videoencoder.prores-422",
                hardwareEncoderID: "com.apple.videotoolbox.videoencoder.appleproreshw.422"),
    ]

    static func profile(named name: String?) -> Profile {
        profiles.first { $0.name == (name ?? "lt") } ?? profiles[0]
    }

    /// The payload for one encoded frame.
    static func payload(captureMs: Double, sendMs: Double, fourCC: String,
                        width: Int, height: Int, frame: Data) -> Data {
        var data = Data("{\"cap\":\(captureMs),\"snd\":\(sendMs),\"prores\":\"\(fourCC)\",\"w\":\(width),\"h\":\(height)}".utf8)
        data.append(0)
        data.append(frame)
        return data
    }

    struct Header {
        let captureMs: Double?
        let sendMs: Double?
        let fourCC: String
        let width: Int
        let height: Int
        /// Offset of the frame's first byte from the payload's `startIndex`.
        let bodyOffset: Int
    }

    /// The header of a ProRes payload, or nil for anything else (an HEVC
    /// frame's telemetry is followed by 00 00 00 01 and has no "prores" key;
    /// control JSON has no 0x00 at all). Cheap: looks at the first 256 bytes.
    static func header(of payload: Data) -> Header? {
        let head = payload.prefix(256)
        guard head.first == UInt8(ascii: "{"),
              let zero = head.firstIndex(of: 0),
              let object = try? JSONSerialization.jsonObject(with: payload[payload.startIndex..<zero]),
              let json = object as? [String: Any],
              let fourCC = json["prores"] as? String,
              let width = json["w"] as? Int,
              let height = json["h"] as? Int else { return nil }
        return Header(captureMs: json["cap"] as? Double, sendMs: json["snd"] as? Double,
                      fourCC: fourCC, width: width, height: height,
                      bodyOffset: payload.distance(from: payload.startIndex, to: zero) + 1)
    }
}
