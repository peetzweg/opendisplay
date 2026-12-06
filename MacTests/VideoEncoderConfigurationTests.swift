import CoreMedia
import VideoToolbox
import XCTest

/// Pins what VideoToolbox is told about an encoder session: the encoder
/// specifications tried, the properties set, and what a live session reads
/// back. The stream's latency and its compatibility with receivers rest on
/// these, so a change here has to be deliberate, never a side effect of
/// moving encoder code around.
///
/// The tables below were transcribed from the inline setup code the encoder
/// used to be (`MacSender.setupEncoder` on origin/main 3897251): the session
/// is identical to that one by table comparison. No test here ever ran
/// against that inline code.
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

    override class func setUp() {
        super.setUp()
        EncoderTestMachine.announceOnce()
    }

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
            (kVTCompressionPropertyKey_ColorPrimaries, kCVImageBufferColorPrimaries_P3_D65),
            (kVTCompressionPropertyKey_TransferFunction, kCVImageBufferTransferFunction_sRGB),
            (kVTCompressionPropertyKey_YCbCrMatrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2),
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
            (kVTCompressionPropertyKey_ColorPrimaries, kCVImageBufferColorPrimaries_P3_D65),
            (kVTCompressionPropertyKey_TransferFunction, kCVImageBufferTransferFunction_sRGB),
            (kVTCompressionPropertyKey_YCbCrMatrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2),
            (kVTCompressionPropertyKey_AverageBitRate, 25_000_000 as CFNumber),
            (kVTCompressionPropertyKey_ExpectedFrameRate, 55 as CFNumber),
            (kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality, kCFBooleanTrue),
        ])
    }

    func testPixelBufferColorAttachmentsMatchTheSessionProperties() {
        assertProperties(VideoEncoder.colorAttachments, [
            (kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_P3_D65),
            (kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_sRGB),
            (kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_709_2),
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
    func testLowLatencyH264SelectsADifferentEncoderThanTheDefault() throws {
        try assertLowLatencySelectsItsOwnEncoder(h264)
    }

    func testLowLatencyHEVCSelectsADifferentEncoderThanTheDefault() throws {
        try assertLowLatencySelectsItsOwnEncoder(hevc)
    }

    // MARK: - Helpers

    /// Reported back by every encoder measured: the software H.264 encoder
    /// and, on Apple silicon, the low-latency and the standard hardware
    /// encoder of both codecs.
    private static let reportedByEveryEncoder: Set<String> = [
        kVTCompressionPropertyKey_RealTime as String,
        kVTCompressionPropertyKey_AllowFrameReordering as String,
        kVTCompressionPropertyKey_ProfileLevel as String,
        kVTCompressionPropertyKey_MaxKeyFrameInterval as String,
        kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration as String,
        kVTCompressionPropertyKey_ColorPrimaries as String,
        kVTCompressionPropertyKey_TransferFunction as String,
        kVTCompressionPropertyKey_YCbCrMatrix as String,
        kVTCompressionPropertyKey_AverageBitRate as String,
        kVTCompressionPropertyKey_ExpectedFrameRate as String,
    ]

    /// Taken and reported only by the standard hardware encoder (measured on
    /// Apple silicon). The low-latency encoder and the software encoder
    /// reject both with kVTPropertyNotSupportedErr. They are set regardless,
    /// as before the encoder moved: VideoToolbox ignores what an encoder
    /// does not support.
    private static let reportedByTheStandardHardwareEncoderOnly: Set<String> = [
        kVTCompressionPropertyKey_MaxFrameDelayCount as String,
        kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality as String,
    ]

    /// Whether a session that does not report `key` fails the test.
    private static func mustReport(_ key: String, hardware: Bool,
                                   rateControl: VideoEncoder.RateControl) -> Bool {
        if reportedByEveryEncoder.contains(key) { return true }
        #if arch(arm64)
        return hardware && rateControl == .standard
        #else
        return false
        #endif
    }

    /// A configured session for `configuration`, the way the sender makes it.
    /// HEVC is hardware only, so a machine without that encoder cannot run an
    /// HEVC test. Any other error making a session fails the test: an H.264
    /// session can be made on every Mac.
    private func withSession(_ configuration: VideoStreamConfiguration, lowLatency: Bool,
                             _ body: (VTCompressionSession, VideoEncoder.RateControl) throws -> Void) throws {
        if configuration.codec == VideoStreamConfiguration.hevcCodec {
            try EncoderTestMachine.requireHardwareEncoder(for: configuration)
        }
        let encoder = try VideoEncoder(configuration: configuration, lowLatencyRateControl: lowLatency,
                                       outputQueue: .main, log: { _ in })
        defer { encoder.invalidate() }
        try body(encoder.sessionForTesting, encoder.rateControl)
    }

    private func assertLiveSession(_ configuration: VideoStreamConfiguration, lowLatency: Bool,
                                   line: UInt = #line) throws {
        let hardware = EncoderTestMachine.hasHardwareEncoder(for: configuration)
        try withSession(configuration, lowLatency: lowLatency) { session, rateControl in
            if lowLatency {
                XCTAssertNotEqual(rateControl, .standard, line: line)
                #if arch(arm64)
                // Every Apple silicon Mac has the low-latency encoder; only
                // a virtual machine without hardware encoders falls back.
                if hardware {
                    XCTAssertEqual(rateControl, .lowLatency, line: line)
                }
                #endif
            } else {
                XCTAssertEqual(rateControl, .standard, line: line)
            }
            for property in VideoEncoder.properties(for: configuration, bitrate: configuration.bitrate) {
                let key = property.key as String
                // A property added to the session has to be sorted into one
                // of the two sets above before this test says anything.
                XCTAssertTrue(Self.reportedByEveryEncoder.contains(key)
                                  || Self.reportedByTheStandardHardwareEncoderOnly.contains(key),
                              "\(key) is not classified", line: line)
                guard let value = Self.copyProperty(session, property.key) else {
                    XCTAssertFalse(Self.mustReport(key, hardware: hardware, rateControl: rateControl),
                                   "\(key) was not readable", line: line)
                    continue
                }
                XCTAssertTrue(value.isEqual(property.value),
                              "\(key) reads back \(value), set \(property.value)", line: line)
            }
        }
    }

    private func assertLowLatencySelectsItsOwnEncoder(_ configuration: VideoStreamConfiguration,
                                                      line: UInt = #line) throws {
        // Only a hardware encoder offers the mode.
        try EncoderTestMachine.requireHardwareEncoder(for: configuration, line: line)
        var lowLatencyEncoder: NSObject?
        var standardEncoder: NSObject?
        var rateControl = VideoEncoder.RateControl.standard
        try withSession(configuration, lowLatency: true) { session, control in
            rateControl = control
            lowLatencyEncoder = Self.copyProperty(session, kVTCompressionPropertyKey_EncoderID)
        }
        try withSession(configuration, lowLatency: false) { session, _ in
            standardEncoder = Self.copyProperty(session, kVTCompressionPropertyKey_EncoderID)
        }
        guard rateControl == .lowLatency else {
            // #133: the session fell back to the default encoder, so there
            // is no second encoder to tell apart.
            throw EncoderTestMachine.cannotRun(
                "this Mac's \(configuration.codec) encoder has no low-latency rate control", line: line)
        }
        let lowLatencyID = try XCTUnwrap(lowLatencyEncoder, "EncoderID was not readable", line: line)
        let standardID = try XCTUnwrap(standardEncoder, "EncoderID was not readable", line: line)
        XCTAssertNotEqual(lowLatencyID, standardID, line: line)
    }

    private static func copyProperty(_ session: VTCompressionSession, _ key: CFString) -> NSObject? {
        var value: Unmanaged<CFTypeRef>?
        let status = withUnsafeMutablePointer(to: &value) {
            VTSessionCopyProperty(session, key: key, allocator: nil, valueOut: $0)
        }
        guard status == noErr else { return nil }
        return value?.takeRetainedValue() as? NSObject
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
