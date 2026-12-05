import Foundation
import CoreMedia
import VideoToolbox

/// iPad side of the real-frame link test (Shared/LinkTest.swift): decodes one
/// pre-encoded frame, synchronously, and says how long that took. Debug
/// tooling, used only for test frames. No encoder is involved anywhere.
///
/// Two sessions per (codec, width, height), both with the default decoder
/// specification (hardware when the device has it):
///  - `420v`: asks for 8-bit 4:2:0 video range, Metal compatible. That is
///    what the renderer draws, so it includes any conversion the decoder does.
///  - native: no pixel format requested, whatever the decoder produces.
///
/// Called on the receiver's queue, one frame at a time, so a slow decode holds
/// up reading the socket. Fine for measuring decode; it does mean the paced
/// send→ack time includes the decode of the frames ahead of it.
final class LinkTestDecoder {
    struct Result {
        /// ms to decode into 420v; nil if that decode failed.
        let dec420: Double?
        /// ms to decode into the decoder's own format; nil if that failed.
        let decNative: Double?
        /// First failing OSStatus of the two, if any.
        let error: OSStatus?
    }

    private struct Sessions {
        let format: CMVideoFormatDescription
        var s420: VTDecompressionSession?
        var native: VTDecompressionSession?
    }

    private var sessions: [String: Sessions] = [:]
    private var loggedCodecs = Set<String>()

    func decode(codec: String, width: Int, height: Int, frame: Data) -> Result {
        let key = "\(codec)-\(width)x\(height)"
        guard let code = LinkTest.fourCC(codec) else { return Result(dec420: nil, decNative: nil, error: kVTParameterErr) }
        if sessions[key] == nil {
            var format: CMVideoFormatDescription?
            let status = CMVideoFormatDescriptionCreate(
                allocator: kCFAllocatorDefault, codecType: CMVideoCodecType(code),
                width: Int32(width), height: Int32(height), extensions: nil, formatDescriptionOut: &format)
            guard status == noErr, let format else { return Result(dec420: nil, decNative: nil, error: status) }
            sessions[key] = Sessions(format: format)
        }
        guard var entry = sessions[key] else { return Result(dec420: nil, decNative: nil, error: kVTParameterErr) }

        guard let sample = Self.sampleBuffer(frame, format: entry.format) else {
            return Result(dec420: nil, decNative: nil, error: kCMBlockBufferStructureAllocationFailedErr)
        }

        var firstError: OSStatus?
        var d420: Double?
        var dNative: Double?

        if entry.s420 == nil {
            let attrs: [CFString: Any] = [
                kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                kCVPixelBufferMetalCompatibilityKey: true,
            ]
            entry.s420 = Self.makeSession(entry.format, attrs: attrs)
        }
        if entry.native == nil { entry.native = Self.makeSession(entry.format, attrs: nil) }
        sessions[key] = entry

        if let session = entry.s420 {
            let r = Self.time(session, sample)
            d420 = r.ms
            if let e = r.error { firstError = firstError ?? e }
        } else {
            firstError = kVTCouldNotCreateInstanceErr
        }
        if let session = entry.native {
            let r = Self.time(session, sample)
            dNative = r.ms
            if let e = r.error { firstError = firstError ?? e }
            if loggedCodecs.insert(codec).inserted {
                let fmt = r.pixelFormat.map(Self.fourCCString) ?? "none"
                Log.info("link test decoder: \(codec) native output \(fmt), hardware decode supported \(VTIsHardwareDecodeSupported(CMVideoCodecType(code)))")
            }
        } else {
            firstError = firstError ?? kVTCouldNotCreateInstanceErr
        }
        return Result(dec420: d420, decNative: dNative, error: firstError)
    }

    /// One frame into the cached `420v` Metal-compatible session, for the
    /// ProRes video path (Shared/ProResStream.swift). Synchronous; `ms` is the
    /// decode call alone. `imageBuffer` is nil on failure, with `error` set.
    func decodeToImage(codec: String, width: Int, height: Int, frame: Data)
        -> (imageBuffer: CVImageBuffer?, ms: Double, error: OSStatus?) {
        let key = "\(codec)-\(width)x\(height)"
        guard let code = LinkTest.fourCC(codec) else { return (nil, 0, kVTParameterErr) }
        if sessions[key] == nil {
            var format: CMVideoFormatDescription?
            let status = CMVideoFormatDescriptionCreate(
                allocator: kCFAllocatorDefault, codecType: CMVideoCodecType(code),
                width: Int32(width), height: Int32(height), extensions: nil, formatDescriptionOut: &format)
            guard status == noErr, let format else { return (nil, 0, status) }
            sessions[key] = Sessions(format: format)
        }
        guard var entry = sessions[key] else { return (nil, 0, kVTParameterErr) }
        if entry.s420 == nil {
            let attrs: [CFString: Any] = [
                kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                kCVPixelBufferMetalCompatibilityKey: true,
            ]
            entry.s420 = Self.makeSession(entry.format, attrs: attrs)
            sessions[key] = entry
        }
        guard let session = entry.s420 else { return (nil, 0, kVTCouldNotCreateInstanceErr) }
        guard let sample = Self.sampleBuffer(frame, format: entry.format) else {
            return (nil, 0, kCMBlockBufferStructureAllocationFailedErr)
        }
        var outputStatus: OSStatus = noErr
        var image: CVImageBuffer?
        let start = DispatchTime.now().uptimeNanoseconds
        let status = VTDecompressionSessionDecodeFrame(
            session, sampleBuffer: sample, flags: [], infoFlagsOut: nil
        ) { status, _, buffer, _, _ in
            outputStatus = status
            image = buffer
        }
        if status == noErr { VTDecompressionSessionWaitForAsynchronousFrames(session) }
        let ms = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
        if status != noErr { return (nil, ms, status) }
        if outputStatus != noErr { return (nil, ms, outputStatus) }
        guard let image else { return (nil, ms, kVTVideoDecoderMalfunctionErr) }
        return (image, ms, nil)
    }

    // MARK: - VideoToolbox

    private static func makeSession(_ format: CMVideoFormatDescription, attrs: [CFString: Any]?) -> VTDecompressionSession? {
        var session: VTDecompressionSession?
        let status = VTDecompressionSessionCreate(
            allocator: kCFAllocatorDefault, formatDescription: format,
            decoderSpecification: nil, imageBufferAttributes: attrs as CFDictionary?,
            outputCallback: nil, decompressionSessionOut: &session)
        if status != noErr {
            Log.info("link test decoder: session create failed (\(status)), requested 420v \(attrs != nil)")
            return nil
        }
        return session
    }

    /// One synchronous decode; the clock covers the decode call and nothing else.
    private static func time(_ session: VTDecompressionSession, _ sample: CMSampleBuffer)
        -> (ms: Double?, error: OSStatus?, pixelFormat: OSType?) {
        var outputStatus: OSStatus = noErr
        var pixelFormat: OSType?
        let start = DispatchTime.now().uptimeNanoseconds
        let status = VTDecompressionSessionDecodeFrame(
            session, sampleBuffer: sample, flags: [], infoFlagsOut: nil
        ) { status, _, image, _, _ in
            outputStatus = status
            if let image { pixelFormat = CVPixelBufferGetPixelFormatType(image) }
        }
        if status == noErr { VTDecompressionSessionWaitForAsynchronousFrames(session) }
        let ms = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
        if status != noErr { return (nil, status, nil) }
        if outputStatus != noErr { return (nil, outputStatus, nil) }
        if pixelFormat == nil { return (nil, kVTVideoDecoderMalfunctionErr, nil) }
        return (ms, nil, pixelFormat)
    }

    // MARK: - Sample buffer

    private static func sampleBuffer(_ frame: Data, format: CMVideoFormatDescription) -> CMSampleBuffer? {
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(
                allocator: kCFAllocatorDefault, memoryBlock: nil, blockLength: frame.count,
                blockAllocator: kCFAllocatorDefault, customBlockSource: nil, offsetToData: 0,
                dataLength: frame.count, flags: 0, blockBufferOut: &block) == noErr,
              let block else { return nil }
        let copied = frame.withUnsafeBytes {
            CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: frame.count)
        }
        guard copied == noErr else { return nil }
        var sample: CMSampleBuffer?
        var size = frame.count
        guard CMSampleBufferCreateReady(
                allocator: kCFAllocatorDefault, dataBuffer: block, formatDescription: format,
                sampleCount: 1, sampleTimingEntryCount: 0, sampleTimingArray: nil,
                sampleSizeEntryCount: 1, sampleSizeArray: &size, sampleBufferOut: &sample) == noErr
        else { return nil }
        return sample
    }

    private static func fourCCString(_ code: OSType) -> String {
        let bytes = [24, 16, 8, 0].map { UInt8((code >> UInt32($0)) & 0xFF) }
        return String(bytes: bytes, encoding: .ascii) ?? String(code)
    }
}
