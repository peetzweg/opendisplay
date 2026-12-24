import VideoToolbox
import XCTest

/// What the encoder suites need from the machine they run on, and what
/// happens without it.
///
/// A CI virtual machine has no hardware encoder. That leaves no HEVC at all
/// (the sender only uses hardware HEVC) and, for H.264, the software encoder,
/// which holds frames back (measured: four frames in, none out until the
/// session ended), so no test that waits for encoded output can run there.
/// Those tests skip, each with its reason, and XCTest's summary line counts
/// them ("... with N tests skipped").
///
/// `OPENDISPLAY_REQUIRE_HW_ENCODER=1` turns every such skip into a failure.
/// Set it where the encoders must exist (an Apple silicon Mac on a desk, a
/// self-hosted runner): there a skip would only hide a broken encoder. With
/// xcodebuild the variable needs its prefix to reach the tests:
/// `TEST_RUNNER_OPENDISPLAY_REQUIRE_HW_ENCODER=1 xcodebuild test ...`.
///
/// An H.264 session can be made on every Mac, so the suites never skip over
/// an error making one: that is a failure everywhere.
enum EncoderTestMachine {
    static let environmentSwitch = "OPENDISPLAY_REQUIRE_HW_ENCODER"

    static let mustHaveHardwareEncoders =
        ProcessInfo.processInfo.environment[environmentSwitch] == "1"

    struct MissingCapability: Error, CustomStringConvertible {
        let description: String
    }

    /// The error that ends a test this machine cannot run: a skip, or a
    /// failure when the switch says the machine should have been able to.
    static func cannotRun(_ reason: String, file: StaticString = #filePath,
                          line: UInt = #line) -> Error {
        guard mustHaveHardwareEncoders else { return XCTSkip(reason, file: file, line: line) }
        return MissingCapability(description: "\(reason), and \(environmentSwitch) is set")
    }

    static func requireHardwareEncoder(for configuration: VideoStreamConfiguration,
                                       file: StaticString = #filePath, line: UInt = #line) throws {
        guard hasHardwareEncoder(for: configuration) else {
            throw cannotRun("no hardware \(configuration.codec) encoder on this machine",
                            file: file, line: line)
        }
    }

    /// Whether VideoToolbox makes a hardware-only session for this codec and
    /// size. A throwaway session, invalidated at once.
    static func hasHardwareEncoder(for configuration: VideoStreamConfiguration) -> Bool {
        var session: VTCompressionSession?
        let specification = [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: kCFBooleanTrue] as CFDictionary
        VTCompressionSessionCreate(
            allocator: nil,
            width: Int32(configuration.encodedSize.width),
            height: Int32(configuration.encodedSize.height),
            codecType: VideoEncoder.codecType(for: configuration.codec),
            encoderSpecification: specification, imageBufferAttributes: nil,
            compressedDataAllocator: nil, outputCallback: nil, refcon: nil,
            compressionSessionOut: &session)
        guard let session else { return false }
        VTCompressionSessionInvalidate(session)
        return true
    }

    /// Says once per test run what this machine can encode, so a log shows
    /// why tests were skipped without anyone having to read the skips.
    static func announceOnce() {
        _ = announcement
    }

    private static let announcement: Void = {
        func has(_ codec: String) -> String {
            let probe = VideoStreamConfiguration(codec: codec,
                                                 encodedSize: PixelSize(width: 640, height: 360),
                                                 bitrate: 6_000_000, framesPerSecond: 60)
            return hasHardwareEncoder(for: probe) ? "yes" : "no"
        }
        let policy = mustHaveHardwareEncoders
            ? "fail (\(environmentSwitch) is set)"
            : "are skipped (set \(environmentSwitch)=1 to make them fail)"
        print("Encoder tests: hardware H.264 \(has(VideoStreamConfiguration.h264Codec)), "
            + "hardware HEVC \(has(VideoStreamConfiguration.hevcCodec)). "
            + "Tests that need an encoder this machine lacks \(policy).")
    }()
}
