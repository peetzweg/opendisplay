// VideoEncoder — the sender's VideoToolbox compression session.
//
// What VideoToolbox is told about a session is plain data here (the encoder
// specifications to try, the properties to set), so the tests can pin it:
// a change to the stream's encoder settings is then always a deliberate one.

import CoreMedia
import Foundation
import VideoToolbox

enum VideoEncoder {

    /// Which rate controller the session ended up with.
    enum RateControl: Equatable {
        /// Low-latency rate control: every frame is emitted immediately.
        case lowLatency
        /// The default rate controller, because low latency was not asked for.
        case standard
        /// The default rate controller, because this Mac has no encoder that
        /// offers the low-latency one (#133).
        case standardAfterFallback
    }

    enum SetupError: LocalizedError, Equatable {
        case sessionCreationFailed(OSStatus)
        case prepareFailed(OSStatus)

        var errorDescription: String? {
            switch self {
            case .sessionCreationFailed(let status):
                return "This Mac's video encoder could not be started (VideoToolbox error \(status))"
            case .prepareFailed(let status):
                return "HEVC encoder could not prepare (status \(status))"
            }
        }
    }

    // MARK: - What VideoToolbox is told

    static func codecType(for codec: String) -> CMVideoCodecType {
        codec == VideoStreamConfiguration.hevcCodec ? kCMVideoCodecType_HEVC : kCMVideoCodecType_H264
    }

    /// The encoder specifications to try, in order; the first one VideoToolbox
    /// accepts makes the session.
    ///
    /// Low-latency rate control: the hardware encoder emits every frame
    /// immediately instead of pipelining. The specification filters which
    /// encoder VideoToolbox is allowed to pick, so an unsupported key fails
    /// creation outright rather than being ignored the way the properties
    /// are: this key *requires* an encoder that offers the mode, and Macs
    /// whose only encoder is AMD have none (#133). Retrying without it is
    /// close to free — the guarantees the mode makes (infinite GOP, no
    /// reordering, High profile) are all set explicitly in `properties`, and
    /// the default rate controller only pipelines when it is fed faster than
    /// real time, which the sender's in-flight limit already prevents.
    /// Measured on Apple silicon at a paced 60fps: 5.3ms mean submit→emit
    /// without the specification vs 6.1ms with it, 1 frame held either way.
    /// (Overfeeding it at ~320fps does queue ~8 frames, hence the limit.)
    ///
    /// HEVC requires a hardware encoder on every attempt: the codec policy
    /// only picks HEVC for a Mac that encodes it in hardware, and failing
    /// here is what sends the session to H.264.
    static func specifications(codec: String, lowLatency: Bool) -> [[CFString: Any]] {
        var standard: [CFString: Any] = [:]
        if codec == VideoStreamConfiguration.hevcCodec {
            standard[kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder] = kCFBooleanTrue
        }
        guard lowLatency else { return [standard] }
        var preferred = standard
        preferred[kVTVideoEncoderSpecification_EnableLowLatencyRateControl] = kCFBooleanTrue
        return [preferred, standard]
    }

    /// The session properties, in the order they are set. VideoToolbox
    /// ignores the ones an encoder does not support.
    static func properties(for configuration: VideoStreamConfiguration,
                           bitrate: Int) -> [(key: CFString, value: CFTypeRef)] {
        [
            // Low-latency settings: real-time, no B-frames, periodic keyframes.
            (kVTCompressionPropertyKey_RealTime, kCFBooleanTrue),
            (kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse),
            (kVTCompressionPropertyKey_ProfileLevel,
             configuration.codec == VideoStreamConfiguration.hevcCodec
                 ? kVTProfileLevel_HEVC_Main_AutoLevel
                 : kVTProfileLevel_H264_High_AutoLevel),
            // No periodic IDRs: each one is a bitrate spike → transmit-time hiccup.
            // TCP never loses data, and we force a keyframe on reconnect/drop.
            (kVTCompressionPropertyKey_MaxKeyFrameInterval, 3600 as CFNumber),
            (kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, 60 as CFNumber),
            (kVTCompressionPropertyKey_MaxFrameDelayCount, 0 as CFNumber),
            (kVTCompressionPropertyKey_AverageBitRate, bitrate as CFNumber),
            (kVTCompressionPropertyKey_ExpectedFrameRate, configuration.framesPerSecond as CFNumber),
            (kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality, kCFBooleanTrue),
        ]
    }

    // MARK: - Session creation

    /// Create, configure and prepare a session. The caller owns it and must
    /// invalidate it: a session that is only released stays alive in
    /// VTEncoderXPCService with its buffers (~170 MB at 2048x1536) until the
    /// app quits (#474).
    static func makeSession(for configuration: VideoStreamConfiguration, bitrate: Int,
                            lowLatency: Bool) throws -> (session: VTCompressionSession, rateControl: RateControl) {
        let attempts = specifications(codec: configuration.codec, lowLatency: lowLatency)
        var created: VTCompressionSession?
        var status = noErr
        var usedFallback = false
        for (index, specification) in attempts.enumerated() {
            if index > 0 {
                Log.info("VTCompressionSessionCreate failed with low-latency rate control (status \(status)) — retrying without an encoder specification")
                usedFallback = true
            }
            status = VTCompressionSessionCreate(
                allocator: nil,
                width: Int32(configuration.encodedSize.width),
                height: Int32(configuration.encodedSize.height),
                codecType: codecType(for: configuration.codec),
                encoderSpecification: specification.isEmpty ? nil : specification as CFDictionary,
                imageBufferAttributes: nil,
                compressedDataAllocator: nil,
                outputCallback: nil,
                refcon: nil,
                compressionSessionOut: &created
            )
            if created != nil { break }
        }
        guard let session = created else {
            // Returning here used to leave the session "connected, all green"
            // with a dead encoder and a black receiver. Throw so the failure
            // reaches the UI as a red "Failed:" status.
            Log.info("FATAL: VTCompressionSessionCreate failed (status \(status))")
            throw SetupError.sessionCreationFailed(status)
        }
        for property in properties(for: configuration, bitrate: bitrate) {
            VTSessionSetProperty(session, key: property.key, value: property.value)
        }
        let prepareStatus = VTCompressionSessionPrepareToEncodeFrames(session)
        if prepareStatus != noErr, configuration.codec == VideoStreamConfiguration.hevcCodec {
            VTCompressionSessionInvalidate(session)
            throw SetupError.prepareFailed(prepareStatus)
        }
        let rateControl: RateControl = usedFallback ? .standardAfterFallback
            : (lowLatency ? .lowLatency : .standard)
        return (session, rateControl)
    }
}
