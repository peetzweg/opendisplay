import AVFoundation
import XCTest

/// A layer that keeps what it was given instead of showing it.
private final class RecordingLayer: AVSampleBufferDisplayLayer {
    private let lock = NSLock()
    private var samples: [CMSampleBuffer] = []
    var received: [CMSampleBuffer] { lock.withLock { samples } }
    override func enqueue(_ sampleBuffer: CMSampleBuffer) { lock.withLock { samples.append(sampleBuffer) } }
}

final class EveryFrameDecodedTests: XCTestCase {
    private let layer = RecordingLayer()
    private lazy var receiver = StreamReceiver(displayLayer: layer, deviceKind: "Mac",
                                               fallbackServiceName: "Test")

    override func tearDown() {
        Log.captureForTesting(nil)
        super.tearDown()
    }

    private func encoded(_ shades: [UInt8]) throws -> [Data] {
        let configuration = VideoStreamConfiguration(
            codec: VideoStreamConfiguration.h264Codec, encodedSize: PixelSize(width: 640, height: 360),
            bitrate: 10_000_000, framesPerSecond: 60)
        let encoder = try VideoEncoder(configuration: configuration, lowLatencyRateControl: true,
                                       outputQueue: DispatchQueue(label: "encoded"), log: { _ in })
        defer { encoder.invalidate() }
        return try shades.enumerated().map { index, shade in
            var made: CVPixelBuffer?
            CVPixelBufferCreate(nil, 640, 360, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                                [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &made)
            let buffer = try XCTUnwrap(made)
            CVPixelBufferLockBaseAddress(buffer, [])
            memset(CVPixelBufferGetBaseAddressOfPlane(buffer, 0), Int32(shade),
                   CVPixelBufferGetBytesPerRowOfPlane(buffer, 0) * 360)
            memset(CVPixelBufferGetBaseAddressOfPlane(buffer, 1), 128,
                   CVPixelBufferGetBytesPerRowOfPlane(buffer, 1) * 180)
            CVPixelBufferUnlockBaseAddress(buffer, [])
            let done = expectation(description: "frame \(index)")
            var data = Data()
            _ = encoder.encode(buffer, pts: CMTime(value: CMTimeValue(index), timescale: 60)) { result in
                if case .success(let frame) = result { data = frame.data }
                done.fulfill()
            }
            wait(for: [done], timeout: 5)
            return data
        }
    }

    private func shade(_ sample: CMSampleBuffer) throws -> Int {
        let image = try XCTUnwrap(CMSampleBufferGetImageBuffer(sample), "still compressed: macOS may skip it")
        CVPixelBufferLockBaseAddress(image, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
        let row = CVPixelBufferGetBytesPerRowOfPlane(image, 0)
        return Int(try XCTUnwrap(CVPixelBufferGetBaseAddressOfPlane(image, 0))
            .load(fromByteOffset: 180 * row + 320, as: UInt8.self))
    }

    func testABurstReachesTheScreenAsFinishedPicturesInOrder() throws {
        let shades = (0..<12).map { UInt8(40 + $0 * 15) }
        for frame in try encoded(shades) { receiver.queue.sync { receiver.handleAnnexB(frame) } }

        let all = expectation(for: NSPredicate { [layer] _, _ in layer.received.count == 12 }, evaluatedWith: nil)
        wait(for: [all], timeout: 5)
        for (sample, expected) in zip(layer.received, shades) {
            XCTAssertEqual(try shade(sample), Int(expected), accuracy: 3)
        }
    }

    func testASlowDecoderDoesNotHoldUpTheOtherMessages() throws {
        let frames = try encoded([60, 120])
        receiver.decodeQueue.suspend()
        for frame in frames { receiver.queue.sync { receiver.handleAnnexB(frame) } }
        Thread.sleep(forTimeInterval: 0.3)
        XCTAssertEqual(layer.received.count, 0, "decoded on the queue the cursor shares")

        receiver.decodeQueue.resume()
        let all = expectation(for: NSPredicate { [layer] _, _ in layer.received.count == 2 }, evaluatedWith: nil)
        wait(for: [all], timeout: 5)
    }

    func testADecoderThatCannotKeepUpSlowsTheSenderInsteadOfPilingUpFrames() throws {
        let frames = try encoded((0..<6).map { UInt8(40 + $0 * 30) })
        receiver.decodeQueue.suspend()
        let accepted = expectation(description: "all frames accepted")
        let done = DispatchSemaphore(value: 0)
        DispatchQueue.global().async { [receiver] in
            for frame in frames { receiver.queue.sync { receiver.handleAnnexB(frame) } }
            done.signal()
            accepted.fulfill()
        }
        XCTAssertEqual(done.wait(timeout: .now() + 0.5), .timedOut, "frames pile up without a limit")

        receiver.decodeQueue.resume()
        wait(for: [accepted], timeout: 5)
        let all = expectation(for: NSPredicate { [layer] _, _ in layer.received.count == 6 }, evaluatedWith: nil)
        wait(for: [all], timeout: 5)
    }

    func testAFrameThatCannotBeDecodedAsksForAFreshPicture() throws {
        let asked = expectation(description: "asked for a keyframe")
        Log.captureForTesting { if $0.hasPrefix("requesting keyframe") { asked.fulfill() } }
        let first = try encoded([80])[0]
        receiver.queue.sync {
            receiver.handleAnnexB(first)
            receiver.handleAnnexB(Data([0, 0, 0, 1, 0x41]) + Data(repeating: 0xFF, count: 400))
        }
        wait(for: [asked], timeout: 5)
    }
}
