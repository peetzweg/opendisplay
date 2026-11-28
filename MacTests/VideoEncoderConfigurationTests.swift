import CoreMedia
import VideoToolbox
import XCTest

/// Pins what VideoToolbox is told about an encoder session: the encoder
/// specifications tried, the properties set, and what a live session reads
/// back. The stream's latency and its compatibility with receivers rest on
/// these, so a change here has to be deliberate, never a side effect of
/// moving encoder code around.
final class VideoEncoderConfigurationTests: XCTestCase {
    private let h264 = VideoStreamConfiguration(
        codec: VideoStreamConfiguration.h264Codec,
        encodedSize: PixelSize(width: 1920, height: 1080),
        bitrate: 18_000_000, framesPerSecond: 60)
    private let hevc = VideoStreamConfiguration(
        codec: VideoStreamConfiguration.hevcCodec,
        encodedSize: PixelSize(width: 1920, height: 1080),
        bitrate: 10_000_000, framesPerSecond: 55)

    private let lowLatency = kVTVideoEncoderSpecification_EnableLowLatencyRateControl
    private let hardwareOnly = kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder

    // MARK: - Encoder specification

    /// #133: Macs whose only encoder is AMD have no low-latency rate
    /// control, so the second attempt asks for nothing at all.
    func testH264TriesLowLatencyThenNoSpecificationAtAll() {
        assertSpecifications(
            VideoEncoder.specifications(codec: VideoStreamConfiguration.h264Codec, lowLatency: true),
            [[lowLatency: kCFBooleanTrue!], [:]])
    }

    func testHEVCRequiresAHardwareEncoderOnEveryAttempt() {
        assertSpecifications(
            VideoEncoder.specifications(codec: VideoStreamConfiguration.hevcCodec, lowLatency: true),
            [[lowLatency: kCFBooleanTrue!, hardwareOnly: kCFBooleanTrue!],
             [hardwareOnly: kCFBooleanTrue!]])
    }

    /// `-lowlatency NO`: one attempt, no retry.
    func testLowLatencyOffMakesASingleAttempt() {
        assertSpecifications(
            VideoEncoder.specifications(codec: VideoStreamConfiguration.h264Codec, lowLatency: false),
            [[:]])
        assertSpecifications(
            VideoEncoder.specifications(codec: VideoStreamConfiguration.hevcCodec, lowLatency: false),
            [[hardwareOnly: kCFBooleanTrue!]])
    }

    func testCodecTypes() {
        XCTAssertEqual(VideoEncoder.codecType(for: VideoStreamConfiguration.h264Codec), kCMVideoCodecType_H264)
        XCTAssertEqual(VideoEncoder.codecType(for: VideoStreamConfiguration.hevcCodec), kCMVideoCodecType_HEVC)
    }

    // MARK: - Session properties

    func testH264SessionProperties() {
        assertProperties(VideoEncoder.properties(for: h264, bitrate: h264.bitrate), [
            (kVTCompressionPropertyKey_RealTime, kCFBooleanTrue),
            (kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse),
            (kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_High_AutoLevel),
            (kVTCompressionPropertyKey_MaxKeyFrameInterval, 3600 as CFNumber),
            (kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, 60 as CFNumber),
            (kVTCompressionPropertyKey_MaxFrameDelayCount, 0 as CFNumber),
            (kVTCompressionPropertyKey_AverageBitRate, 18_000_000 as CFNumber),
            (kVTCompressionPropertyKey_ExpectedFrameRate, 60 as CFNumber),
            (kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality, kCFBooleanTrue),
        ])
    }

    /// The profile follows the codec, the frame rate follows the selection,
    /// and the bitrate is the one handed in (the Debug `-bitrate` override
    /// replaces the configuration's).
    func testHEVCSessionPropertiesFollowTheConfigurationAndTheGivenBitrate() {
        assertProperties(VideoEncoder.properties(for: hevc, bitrate: 25_000_000), [
            (kVTCompressionPropertyKey_RealTime, kCFBooleanTrue),
            (kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse),
            (kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_HEVC_Main_AutoLevel),
            (kVTCompressionPropertyKey_MaxKeyFrameInterval, 3600 as CFNumber),
            (kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, 60 as CFNumber),
            (kVTCompressionPropertyKey_MaxFrameDelayCount, 0 as CFNumber),
            (kVTCompressionPropertyKey_AverageBitRate, 25_000_000 as CFNumber),
            (kVTCompressionPropertyKey_ExpectedFrameRate, 55 as CFNumber),
            (kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality, kCFBooleanTrue),
        ])
    }

    // MARK: - Live sessions

    func testALiveLowLatencyH264SessionReadsBackWhatWasSet() throws {
        try assertLiveSession(h264, lowLatency: true)
    }

    func testALiveStandardH264SessionReadsBackWhatWasSet() throws {
        try assertLiveSession(h264, lowLatency: false)
    }

    func testALiveLowLatencyHEVCSessionReadsBackWhatWasSet() throws {
        try assertLiveSession(hevc, lowLatency: true)
    }

    func testALiveStandardHEVCSessionReadsBackWhatWasSet() throws {
        try assertLiveSession(hevc, lowLatency: false)
    }

    /// The specification is not readable from a session, the encoder it
    /// selected is: low latency has to pick a different one than the default.
    func testLowLatencySelectsADifferentEncoderThanTheDefault() throws {
        for configuration in [h264, hevc] {
            var lowLatencyEncoder: NSObject?
            var standardEncoder: NSObject?
            var rateControl = VideoEncoder.RateControl.standard
            do {
                try withSession(configuration, lowLatency: true) { session, control in
                    rateControl = control
                    lowLatencyEncoder = Self.copyProperty(session, kVTCompressionPropertyKey_EncoderID)
                }
                try withSession(configuration, lowLatency: false) { session, _ in
                    standardEncoder = Self.copyProperty(session, kVTCompressionPropertyKey_EncoderID)
                }
            } catch is XCTSkip {
                continue   // no encoder for this codec here
            }
            // A Mac without the mode fell back to the default encoder (#133).
            guard rateControl == .lowLatency,
                  let lowLatencyEncoder, let standardEncoder else { continue }
            XCTAssertNotEqual(lowLatencyEncoder, standardEncoder, configuration.codec)
        }
    }

    // MARK: - Helpers

    /// A configured session for `configuration`, the way the sender makes it.
    private func withSession(_ configuration: VideoStreamConfiguration, lowLatency: Bool,
                             _ body: (VTCompressionSession, VideoEncoder.RateControl) throws -> Void) throws {
        let made: (session: VTCompressionSession, rateControl: VideoEncoder.RateControl)
        do {
            made = try VideoEncoder.makeSession(for: configuration, bitrate: configuration.bitrate,
                                                lowLatency: lowLatency)
        } catch {
            // HEVC needs a hardware encoder; a CI virtual machine has none.
            throw XCTSkip("no \(configuration.codec) encoder on this machine: \(error.localizedDescription)")
        }
        defer { VTCompressionSessionInvalidate(made.session) }
        try body(made.session, made.rateControl)
    }

    private func assertLiveSession(_ configuration: VideoStreamConfiguration, lowLatency: Bool,
                                   line: UInt = #line) throws {
        try withSession(configuration, lowLatency: lowLatency) { session, rateControl in
            if lowLatency {
                XCTAssertNotEqual(rateControl, .standard, line: line)
                #if arch(arm64)
                // Every Apple silicon Mac has the low-latency encoder; only
                // a virtual machine without hardware encoders falls back.
                if Self.hasHardwareEncoder(configuration) {
                    XCTAssertEqual(rateControl, .lowLatency, line: line)
                }
                #endif
            } else {
                XCTAssertEqual(rateControl, .standard, line: line)
            }
            var readable: [String] = []
            for property in VideoEncoder.properties(for: configuration, bitrate: configuration.bitrate) {
                // An encoder that does not support a property neither takes
                // nor reports it (the low-latency one: MaxFrameDelayCount).
                guard let value = Self.copyProperty(session, property.key) else { continue }
                readable.append(property.key as String)
                XCTAssertTrue(value.isEqual(property.value),
                              "\(property.key) reads back \(value), set \(property.value)", line: line)
            }
            guard Self.hasHardwareEncoder(configuration) else { return }
            // What every hardware encoder reports; a software one may not.
            for key in [kVTCompressionPropertyKey_RealTime,
                        kVTCompressionPropertyKey_AllowFrameReordering,
                        kVTCompressionPropertyKey_ProfileLevel,
                        kVTCompressionPropertyKey_MaxKeyFrameInterval,
                        kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration,
                        kVTCompressionPropertyKey_AverageBitRate,
                        kVTCompressionPropertyKey_ExpectedFrameRate] {
                XCTAssertTrue(readable.contains(key as String), "\(key) was not readable", line: line)
            }
        }
    }

    private static func copyProperty(_ session: VTCompressionSession, _ key: CFString) -> NSObject? {
        var value: Unmanaged<CFTypeRef>?
        let status = withUnsafeMutablePointer(to: &value) {
            VTSessionCopyProperty(session, key: key, allocator: nil, valueOut: $0)
        }
        guard status == noErr else { return nil }
        return value?.takeRetainedValue() as? NSObject
    }

    private static func hasHardwareEncoder(_ configuration: VideoStreamConfiguration) -> Bool {
        var session: VTCompressionSession?
        let specification = [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: kCFBooleanTrue] as CFDictionary
        VTCompressionSessionCreate(
            allocator: nil,
            width: Int32(configuration.encodedSize.width), height: Int32(configuration.encodedSize.height),
            codecType: VideoEncoder.codecType(for: configuration.codec),
            encoderSpecification: specification, imageBufferAttributes: nil,
            compressedDataAllocator: nil, outputCallback: nil, refcon: nil,
            compressionSessionOut: &session)
        guard let session else { return false }
        VTCompressionSessionInvalidate(session)
        return true
    }

    private func assertSpecifications(_ actual: [[CFString: Any]], _ expected: [[CFString: Any]],
                                      line: UInt = #line) {
        XCTAssertEqual(actual.map { $0 as NSDictionary }, expected.map { $0 as NSDictionary }, line: line)
    }

    /// Order, keys, values and value types: `CFEqual` tells a boolean from
    /// the number 1, which `==` on the bridged values would not.
    private func assertProperties(_ actual: [(key: CFString, value: CFTypeRef)],
                                  _ expected: [(CFString, CFTypeRef)], line: UInt = #line) {
        XCTAssertEqual(actual.map { $0.key as String }, expected.map { $0.0 as String }, line: line)
        for (property, want) in zip(actual, expected) {
            XCTAssertTrue(CFEqual(property.value, want.1),
                          "\(property.key) is \(property.value), expected \(want.1)", line: line)
        }
    }
}
