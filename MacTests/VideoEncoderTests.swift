import CoreMedia
import CoreVideo
import VideoToolbox
import XCTest

/// `VideoEncoder` against real VideoToolbox: what it emits, how many frames
/// it lets be in flight, and that its session always ends.
///
/// Completions arrive on `output`. A test that needs frames to *stay* in
/// flight parks that queue (`holdOutput`): the encoder releases a frame's
/// slot there, so nothing completes until the test lets go, however fast
/// the encoder is.
final class VideoEncoderTests: XCTestCase {
    private let output = DispatchQueue(label: "VideoEncoderTests.output")
    private let logged = Lines()

    override class func setUp() {
        super.setUp()
        EncoderTestMachine.announceOnce()
    }

    // MARK: - Output

    func testFirstFrameIsAKeyframeThatStartsWithItsParameterSets() throws {
        try requireHardwareEncoder()
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }

        let frame = try encodeAndWait(encoder, try buffer(), at: 0).get()

        XCTAssertTrue(frame.data.starts(with: [0, 0, 0, 1]))
        let types = h264UnitTypes(frame.data)
        XCTAssertEqual(Array(types.prefix(2)), [7, 8], "SPS, PPS")
        XCTAssertTrue(types.contains(5), "an IDR slice, got \(types)")
    }

    /// What a decoder reads from the parameter sets is the configured size,
    /// the right way round: a session made 360 wide and 640 high would
    /// still take 640x360 frames, and scale them.
    func testTheEncodedSizeIsTheConfiguredSize() throws {
        try requireHardwareEncoder()
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }

        let frame = try encodeAndWait(encoder, try buffer(), at: 0).get()

        XCTAssertEqual(configuration().encodedSize, PixelSize(width: 640, height: 360))
        XCTAssertEqual(try encodedSize(ofKeyframe: frame.data, hevc: false),
                       PixelSize(width: 640, height: 360))
    }

    func testFirstHEVCFrameStartsWithVPSThenSPSThenPPS() throws {
        let hevc = VideoStreamConfiguration.hevcCodec
        try requireHardwareEncoder(hevc)
        let encoder = try makeEncoder(configuration(hevc))
        defer { encoder.invalidate() }

        let frame = try encodeAndWait(encoder, try buffer(), at: 0).get()

        let types = hevcUnitTypes(frame.data)
        XCTAssertEqual(Array(types.prefix(3)), [32, 33, 34], "VPS, SPS, PPS")
        XCTAssertTrue(types.contains(19) || types.contains(20), "an IDR slice, got \(types)")
        XCTAssertEqual(try encodedSize(ofKeyframe: frame.data, hevc: true),
                       PixelSize(width: 640, height: 360))
    }

    func testH264KeyframeCarriesDisplayP3ColorMetadata() throws {
        try requireHardwareEncoder()
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }

        let frame = try encodeAndWait(encoder, try buffer(), at: 0).get()
        let format = try formatDescription(ofKeyframe: frame.data, hevc: false)

        assertDisplayP3ColorExtensions(format)
    }

    func testHEVCKeyframeCarriesDisplayP3ColorMetadata() throws {
        let hevc = VideoStreamConfiguration.hevcCodec
        try requireHardwareEncoder(hevc)
        let encoder = try makeEncoder(configuration(hevc))
        defer { encoder.invalidate() }

        let frame = try encodeAndWait(encoder, try buffer(), at: 0).get()
        let format = try formatDescription(ofKeyframe: frame.data, hevc: true)

        assertDisplayP3ColorExtensions(format)
    }

    /// ScreenCaptureKit on macOS 27.2.1 attaches BT.709 primaries and transfer
    /// to 420v buffers even when Display P3 was requested. `VideoEncoder`
    /// relabels the buffer to match the session before encoding, keeping
    /// neutral mid-grey from lifting.
    func testEncodeRelabelsInconsistentBufferAttachmentsAndPreservesNeutralGrey() throws {
        try requireHardwareEncoder()
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }

        let greyY: UInt8 = 126   // mid-grey (~128 in 8-bit RGB) in video range 16...235
        let pixelBuffer = try flatNV12Buffer(y: greyY, cb: 128, cr: 128)
        CVBufferSetAttachment(pixelBuffer, kCVImageBufferColorPrimariesKey,
                              kCVImageBufferColorPrimaries_ITU_R_709_2, .shouldPropagate)
        CVBufferSetAttachment(pixelBuffer, kCVImageBufferTransferFunctionKey,
                              kCVImageBufferTransferFunction_ITU_R_709_2, .shouldPropagate)
        CVBufferSetAttachment(pixelBuffer, kCVImageBufferYCbCrMatrixKey,
                              kCVImageBufferYCbCrMatrix_ITU_R_709_2, .shouldPropagate)

        let frame = try encodeAndWait(encoder, pixelBuffer, at: 0).get()

        XCTAssertEqual(attachmentString(pixelBuffer, kCVImageBufferColorPrimariesKey),
                       kCVImageBufferColorPrimaries_P3_D65 as String)
        XCTAssertEqual(attachmentString(pixelBuffer, kCVImageBufferTransferFunctionKey),
                       kCVImageBufferTransferFunction_sRGB as String)
        XCTAssertEqual(attachmentString(pixelBuffer, kCVImageBufferYCbCrMatrixKey),
                       kCVImageBufferYCbCrMatrix_ITU_R_709_2 as String)

        let decoded = try decodeKeyframe(frame.data, hevc: false)
        let sample = centerNV12Sample(decoded)
        XCTAssertLessThanOrEqual(abs(Int(sample.y) - Int(greyY)), 3,
                                 "expected neutral mid-grey near Y=\(greyY), got Y=\(sample.y)")
        XCTAssertLessThanOrEqual(abs(Int(sample.cb) - 128), 3, "got Cb=\(sample.cb)")
        XCTAssertLessThanOrEqual(abs(Int(sample.cr) - 128), 3, "got Cr=\(sample.cr)")
    }

    /// No periodic keyframes: after the first, a frame is a keyframe only
    /// when the sender asks (reconnect, a receiver that lost sync, a blank).
    func testAfterTheFirstOnlyAForcedFrameIsAKeyframe() throws {
        try requireHardwareEncoder()
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }

        let first = try encodeAndWait(encoder, try buffer(shade: 40), at: 0).get()
        let second = try encodeAndWait(encoder, try buffer(shade: 80), at: 1).get()
        let forced = try encodeAndWait(encoder, try buffer(shade: 120), at: 2, forceKeyframe: true).get()
        let fourth = try encodeAndWait(encoder, try buffer(shade: 160), at: 3).get()

        XCTAssertEqual([first, second, forced, fourth].map { isH264Keyframe($0.data) },
                       [true, false, true, false])
        XCTAssertEqual(Array(h264UnitTypes(forced.data).prefix(2)), [7, 8],
                       "a forced keyframe carries its parameter sets again")
        XCTAssertFalse(h264UnitTypes(second.data).contains(7))
    }

    func testAnEncodedFrameCarriesItsTiming() throws {
        try requireHardwareEncoder()
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }

        let started = Date()
        let frame = try encodeAndWait(encoder, try buffer(), at: 0).get()

        XCTAssertGreaterThan(frame.encodeDuration, 0)
        XCTAssertLessThan(frame.encodeDuration, 5)
        // Two clocks, so only roughly: the wall-clock stamps the receiver
        // gets span the same encode the monotonic duration measured.
        XCTAssertEqual(frame.submittedAt.timeIntervalSince(started), 0, accuracy: 1)
        XCTAssertEqual(frame.emittedAt.timeIntervalSince(frame.submittedAt), frame.encodeDuration, accuracy: 1)
    }

    /// The second slot the 120 Hz work needs: frames encoded side by side
    /// must still reach the socket in the order they were captured.
    func testFramesInFlightTogetherCompleteInSubmissionOrder() throws {
        try requireHardwareEncoder()
        let encoder = try makeEncoder(maxInFlight: 3)
        defer { encoder.invalidate() }
        let order = Box<[Int]>([])
        let done = expectation(description: "three frames")
        done.expectedFulfillmentCount = 3

        for index in 0..<3 {
            let submission = encoder.encode(try buffer(shade: UInt8(60 + index * 40)),
                                            pts: time(Int64(index))) { result in
                if case .success = result {
                    order.update { $0.append(index) }
                }
                done.fulfill()
            }
            XCTAssertEqual(submission, .submitted)
        }
        wait(for: [done], timeout: 5)

        XCTAssertEqual(order.value, [0, 1, 2])
        XCTAssertEqual(encoder.inFlight, 0)
    }

    /// The path a Mac without low-latency rate control ends up on (#133).
    func testTheStandardRateControllerEncodesToo() throws {
        try requireHardwareEncoder()
        let encoder = try makeEncoder(lowLatency: false)
        defer { encoder.invalidate() }
        XCTAssertEqual(encoder.rateControl, .standard)

        let first = try encodeAndWait(encoder, try buffer(shade: 40), at: 0).get()
        let second = try encodeAndWait(encoder, try buffer(shade: 90), at: 1).get()

        XCTAssertEqual([isH264Keyframe(first.data), isH264Keyframe(second.data)], [true, false])
        XCTAssertEqual(Array(h264UnitTypes(first.data).prefix(2)), [7, 8])
    }

    // MARK: - The retry without low-latency rate control (#133)

    /// A Mac whose only encoder is AMD refuses the low-latency
    /// specification, and the session is made by the second one. No Apple
    /// silicon Mac does that by itself, so the tests put a specification in
    /// front that every Mac refuses.
    func testASessionIsMadeByTheSecondSpecificationWhenTheFirstIsRefused() throws {
        let encoder = try VideoEncoder(configuration: configuration(),
                                       specificationsForTesting: [refusedSpecification, standardSpecification],
                                       outputQueue: output, log: logged.append)
        defer { encoder.invalidate() }

        XCTAssertEqual(encoder.rateControl, .standardAfterFallback)
        XCTAssertTrue(isLive(encoder.sessionForTesting))
        XCTAssertEqual(logged.sessionCreation, [
            "VTCompressionSessionCreate failed with low-latency rate control (status \(kVTCouldNotFindVideoEncoderErr)) — retrying without an encoder specification",
        ])
    }

    func testAnEncoderMadeByTheSecondSpecificationEncodes() throws {
        try requireHardwareEncoder()
        let encoder = try VideoEncoder(configuration: configuration(),
                                       specificationsForTesting: [refusedSpecification, standardSpecification],
                                       outputQueue: output, log: logged.append)
        defer { encoder.invalidate() }

        let first = try encodeAndWait(encoder, try buffer(shade: 40), at: 0).get()
        let second = try encodeAndWait(encoder, try buffer(shade: 90), at: 1).get()

        XCTAssertEqual([isH264Keyframe(first.data), isH264Keyframe(second.data)], [true, false])
        XCTAssertEqual(Array(h264UnitTypes(first.data).prefix(2)), [7, 8])
        XCTAssertEqual(logged.encodeFailures, [])
    }

    func testASpecificationThatIsAcceptedIsNotRetried() throws {
        let encoder = try VideoEncoder(configuration: configuration(),
                                       specificationsForTesting: [standardSpecification, refusedSpecification],
                                       outputQueue: output, log: logged.append)
        defer { encoder.invalidate() }

        XCTAssertNotEqual(encoder.rateControl, .standardAfterFallback)
        XCTAssertEqual(logged.sessionCreation, [])
    }

    func testNoSessionWhenEverySpecificationIsRefused() {
        XCTAssertThrowsError(try VideoEncoder(configuration: configuration(),
                                              specificationsForTesting: [refusedSpecification, refusedSpecification],
                                              outputQueue: output, log: logged.append)) { error in
            XCTAssertEqual(error as? VideoEncoder.SetupError,
                           .sessionCreationFailed(kVTCouldNotFindVideoEncoderErr))
        }
        XCTAssertEqual(logged.sessionCreation, [
            "VTCompressionSessionCreate failed with low-latency rate control (status \(kVTCouldNotFindVideoEncoderErr)) — retrying without an encoder specification",
            "FATAL: VTCompressionSessionCreate failed (status \(kVTCouldNotFindVideoEncoderErr))",
        ])
    }

    /// The sender's window shows these behind "Failed: ".
    func testSetupErrorsReadAsTheSenderShowsThem() {
        XCTAssertEqual(VideoEncoder.SetupError.sessionCreationFailed(-12908).localizedDescription,
                       "This Mac's video encoder could not be started (VideoToolbox error -12908)")
        XCTAssertEqual(VideoEncoder.SetupError.prepareFailed(-12903).localizedDescription,
                       "HEVC encoder could not prepare (status -12903)")
    }

    // MARK: - In-flight limit

    func testASecondFrameIsRefusedWhileOneIsInFlight() throws {
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }
        let release = holdOutput()
        defer { release() }
        let refusedAnswers = Box(0)

        XCTAssertEqual(encoder.maxInFlight, 1)
        XCTAssertEqual(encoder.encode(try buffer(), pts: time(0)) { _ in }, .submitted)
        XCTAssertEqual(encoder.inFlight, 1)
        XCTAssertEqual(encoder.encode(try buffer(), pts: time(1)) { _ in refusedAnswers.update { $0 += 1 } }, .busy)
        XCTAssertEqual(encoder.inFlight, 1)

        encoder.invalidate()
        release()
        drainOutput()
        XCTAssertEqual(refusedAnswers.value, 0, "a refused frame has no completion")
    }

    func testTwoFramesMayBeInFlightWhenAllowed() throws {
        let encoder = try makeEncoder(maxInFlight: 2)
        defer { encoder.invalidate() }
        let release = holdOutput()
        defer { release() }

        XCTAssertEqual(encoder.encode(try buffer(), pts: time(0)) { _ in }, .submitted)
        XCTAssertEqual(encoder.encode(try buffer(), pts: time(1)) { _ in }, .submitted)
        XCTAssertEqual(encoder.inFlight, 2)
        XCTAssertEqual(encoder.encode(try buffer(), pts: time(2)) { _ in }, .busy)
        XCTAssertEqual(encoder.inFlight, 2)
    }

    func testMaxInFlightIsAtLeastOne() throws {
        let encoder = try makeEncoder(maxInFlight: 0)
        defer { encoder.invalidate() }

        XCTAssertEqual(encoder.maxInFlight, 1)
    }

    /// The slot is released in the same turn of the output queue in which
    /// the completion runs, and before it: a sender that hands the frame to
    /// its socket there never shows a gap between "encoding" and "sending".
    func testASlotIsFreeAgainOnceItsFrameCompleted() throws {
        try requireHardwareEncoder()
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }
        let release = holdOutput()
        defer { release() }
        let inFlightAtCompletion = Box<Int?>(nil)
        let completed = expectation(description: "first frame")

        XCTAssertEqual(encoder.encode(try buffer(), pts: time(0)) { [unowned encoder] _ in
            inFlightAtCompletion.update { $0 = encoder.inFlight }
            completed.fulfill()
        }, .submitted)
        XCTAssertEqual(encoder.encode(try buffer(), pts: time(1)) { _ in }, .busy)
        release()
        wait(for: [completed], timeout: 5)

        XCTAssertEqual(inFlightAtCompletion.value, 0)
        XCTAssertEqual(encoder.inFlight, 0)
        XCTAssertNoThrow(try encodeAndWait(encoder, try buffer(shade: 200), at: 2).get())
    }

    /// What a reconnect does: frames still encoding for the old connection
    /// must not hold back the new peer's keyframe.
    func testForgettingTheFramesInFlightFreesTheirSlots() throws {
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }
        let release = holdOutput()
        defer { release() }

        XCTAssertEqual(encoder.encode(try buffer(), pts: time(0)) { _ in }, .submitted)
        encoder.forgetInFlight()
        XCTAssertEqual(encoder.inFlight, 0)

        XCTAssertEqual(encoder.encode(try buffer(), pts: time(1), forceKeyframe: true) { _ in }, .submitted)
        XCTAssertEqual(encoder.inFlight, 1)
        XCTAssertEqual(encoder.encode(try buffer(), pts: time(2)) { _ in }, .busy,
                       "the limit holds for frames submitted after the reset")
    }

    func testAForgottenFrameStillCompletesWithoutFreeingANewerFramesSlot() throws {
        try requireHardwareEncoder()
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }
        let release = holdOutput()
        defer { release() }
        let inFlightWhenForgottenCompleted = Box<Int?>(nil)
        let both = expectation(description: "both frames")
        both.expectedFulfillmentCount = 2

        XCTAssertEqual(encoder.encode(try buffer(shade: 50), pts: time(0)) { [unowned encoder] result in
            if case .success = result {
                inFlightWhenForgottenCompleted.update { $0 = encoder.inFlight }
            }
            both.fulfill()
        }, .submitted)
        encoder.forgetInFlight()
        XCTAssertEqual(encoder.encode(try buffer(shade: 150), pts: time(1)) { _ in both.fulfill() }, .submitted)
        release()
        wait(for: [both], timeout: 5)

        XCTAssertEqual(inFlightWhenForgottenCompleted.value, 1, "the newer frame still held its slot")
        XCTAssertEqual(encoder.inFlight, 0)
    }

    // MARK: - Invalidate

    func testEncodingAfterInvalidateFailsCleanly() throws {
        let encoder = try makeEncoder()
        let answers = Box(0)

        encoder.invalidate()

        XCTAssertTrue(encoder.isInvalidated)
        XCTAssertEqual(encoder.encode(try buffer(), pts: time(0)) { _ in answers.update { $0 += 1 } }, .invalidated)
        XCTAssertEqual(encoder.inFlight, 0)
        // None of these may touch the dead session.
        encoder.setBitrate(1_000_000)
        encoder.forgetInFlight()
        encoder.invalidate()
        drainOutput()
        XCTAssertEqual(answers.value, 0)
        XCTAssertFalse(isLive(encoder.sessionForTesting))
    }

    /// The pending counter can never stick: whatever VideoToolbox does with
    /// a frame in flight at invalidate, the frame is answered, once.
    func testInvalidateAnswersAFrameInFlightAndFreesItsSlot() throws {
        let encoder = try makeEncoder()
        let release = holdOutput()
        defer { release() }
        let answers = Box<[Result<VideoEncoder.EncodedFrame, VideoEncoder.EncodeError>]>([])

        XCTAssertEqual(encoder.encode(try buffer(), pts: time(0)) { result in
            answers.update { $0.append(result) }
        }, .submitted)
        XCTAssertEqual(encoder.inFlight, 1)

        encoder.invalidate()

        XCTAssertEqual(encoder.inFlight, 0, "free at once, before any completion ran")
        XCTAssertEqual(encoder.encode(try buffer(), pts: time(1)) { _ in XCTFail("never submitted") }, .invalidated)
        release()
        // VideoToolbox emitted the frame while it invalidated; that late
        // output is queued behind the answer and must not answer it again.
        drainOutput()
        drainOutput()
        XCTAssertEqual(answers.value.count, 1)
        XCTAssertEqual(answers.value.first?.failure, .invalidated)
    }

    func testInvalidateAnswersEveryFrameInFlightOnceInSubmissionOrder() throws {
        let encoder = try makeEncoder(maxInFlight: 3)
        let release = holdOutput()
        defer { release() }
        let answered = Box<[Int]>([])

        for index in 0..<3 {
            XCTAssertEqual(encoder.encode(try buffer(), pts: time(Int64(index))) { result in
                XCTAssertEqual(result.failure, .invalidated)
                answered.update { $0.append(index) }
            }, .submitted)
        }
        encoder.invalidate()
        release()
        drainOutput()
        drainOutput()

        XCTAssertEqual(answered.value, [0, 1, 2])
        XCTAssertEqual(encoder.inFlight, 0)
    }

    func testAnEncoderDroppedWithAFrameInFlightStillAnswersIt() throws {
        var encoder: VideoEncoder? = try makeEncoder()
        let release = holdOutput()
        defer { release() }
        let answers = Box<[VideoEncoder.EncodeError?]>([])

        XCTAssertEqual(encoder?.encode(try buffer(), pts: time(0)) { result in
            answers.update { $0.append(result.failure) }
        }, .submitted)
        encoder = nil
        release()
        drainOutput()
        drainOutput()

        XCTAssertEqual(answers.value, [.invalidated])
    }

    // MARK: - No session left behind (#474)

    /// #474 as it happened: capture recovery set a new encoder up over a
    /// live one without invalidating it, and every orphan kept its buffers
    /// in VTEncoderXPCService until the app quit. An encoder that is merely
    /// overwritten now ends its own session.
    func testAnEncoderOverwrittenWithoutInvalidateStillEndsItsSession() throws {
        var encoder: VideoEncoder? = try makeEncoder()
        weak var overwritten: VideoEncoder?
        overwritten = encoder
        let orphan = try XCTUnwrap(encoder?.sessionForTesting)
        XCTAssertTrue(isLive(orphan))

        encoder = try makeEncoder()   // no invalidate(): the #474 call pattern

        XCTAssertNil(overwritten, "nothing keeps a replaced encoder alive")
        XCTAssertFalse(isLive(orphan), "its session was invalidated, not just released")
        XCTAssertTrue(isLive(try XCTUnwrap(encoder?.sessionForTesting)))
        encoder?.invalidate()
    }

    /// The same through the reference the sender holds: however many times
    /// capture restarts over a live encoder, one session is alive.
    func testSettingUpOverALiveEncoderLeavesOneSessionAlive() throws {
        let reference = VideoEncoder.Reference()
        var sessions: [VTCompressionSession] = []
        weak var previous: VideoEncoder?

        for round in 0..<4 {
            let fresh = try makeEncoder()
            sessions.append(fresh.sessionForTesting)
            reference.replace(with: fresh)
            XCTAssertNil(previous, "round \(round): the replaced encoder is gone")
            previous = fresh
        }

        XCTAssertEqual(sessions.map(isLive), [false, false, false, true])
        XCTAssertTrue(reference.current === previous)

        reference.replace(with: nil)
        XCTAssertNil(reference.current)
        XCTAssertEqual(sessions.map(isLive), [false, false, false, false])
    }

    func testPuttingTheCurrentEncoderInAgainKeepsItAlive() throws {
        let reference = VideoEncoder.Reference()
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }
        reference.replace(with: encoder)

        reference.replace(with: encoder)

        XCTAssertTrue(reference.current === encoder)
        XCTAssertFalse(encoder.isInvalidated)
    }

    /// A start that failed after making its encoder ends that encoder, but
    /// not the one an overlapping start has put in its place since.
    func testInvalidateIfCurrentLeavesANewerEncoderAlone() throws {
        let reference = VideoEncoder.Reference()
        let own = try makeEncoder()
        let newer = try makeEncoder()
        reference.replace(with: own)
        reference.replace(with: newer)
        XCTAssertTrue(own.isInvalidated)

        reference.invalidate(ifCurrent: own)

        XCTAssertTrue(reference.current === newer)
        XCTAssertFalse(newer.isInvalidated)
        XCTAssertTrue(isLive(newer.sessionForTesting))

        reference.invalidate(ifCurrent: newer)

        XCTAssertNil(reference.current)
        XCTAssertTrue(newer.isInvalidated)
        XCTAssertFalse(isLive(newer.sessionForTesting))
    }

    // MARK: - Bitrate

    func testABitrateChangeReachesTheSession() throws {
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }
        let base = configuration().bitrate
        XCTAssertEqual(bitrate(of: encoder), base)

        encoder.setBitrate(base * 4)   // what settle refinement does
        XCTAssertEqual(bitrate(of: encoder), base * 4)

        encoder.setBitrate(0)
        XCTAssertEqual(bitrate(of: encoder), base * 4, "a non-positive bitrate is ignored")

        encoder.setBitrate(base)
        XCTAssertEqual(bitrate(of: encoder), base)
    }

    /// The Debug `-bitrate` override.
    func testAGivenBitrateReplacesTheConfigurations() throws {
        let encoder = try VideoEncoder(configuration: configuration(), bitrate: 25_000_000,
                                       outputQueue: output, log: logged.append)
        defer { encoder.invalidate() }

        XCTAssertEqual(bitrate(of: encoder), 25_000_000)
    }

    // MARK: - Failures

    /// A dead session fails every frame: the frame is answered once, with
    /// the error, and takes no slot with it. Which way the error comes
    /// depends on the macOS (`DeadSessionRoute`).
    func testAFrameForADeadSessionIsAnsweredOnceAndTakesNoSlot() throws {
        let encoder = try makeEncoder()
        defer { encoder.invalidate() }
        let answers = Box(0)
        killSession(of: encoder)

        let route = try encodeOnDeadSession(encoder, at: 0, answers: answers)

        XCTAssertEqual(encoder.inFlight, 0)
        drainOutput()
        XCTAssertEqual(answers.value, route == .returnValue ? 0 : 1)
        XCTAssertEqual(logged.encodeFailures, [route.logLine(count: 1)])
    }

    /// What switches a failing HEVC stream to H.264 in the sender.
    func testThirtyFailuresInARowAreAPersistentFailureReportedOnce() throws {
        let reports = Box<[ObjectIdentifier]>([])
        let encoder = try makeEncoder(onPersistentFailure: { failing in
            reports.update { $0.append(ObjectIdentifier(failing)) }
        })
        defer { encoder.invalidate() }
        killSession(of: encoder)
        XCTAssertEqual(VideoEncoder.persistentFailureThreshold, 30)

        for index in 0..<29 {
            try encodeOnDeadSession(encoder, at: Int64(index))
        }
        drainOutput()
        XCTAssertEqual(reports.value, [])

        try encodeOnDeadSession(encoder, at: 29)
        drainOutput()
        XCTAssertEqual(reports.value, [ObjectIdentifier(encoder)])

        for index in 30..<90 {
            try encodeOnDeadSession(encoder, at: Int64(index))
        }
        drainOutput()
        XCTAssertEqual(reports.value.count, 1, "once per run, not once per frame")
    }

    func testASuccessStartsTheFailureRunAgain() {
        var run = VideoEncoder.FailureRun()

        for _ in 0..<29 { XCTAssertFalse(run.record(succeeded: false)) }
        XCTAssertFalse(run.record(succeeded: true))
        for _ in 0..<29 { XCTAssertFalse(run.record(succeeded: false)) }
        XCTAssertTrue(run.record(succeeded: false), "the 30th in a row")
        XCTAssertFalse(run.record(succeeded: false), "reported once, however long the run gets")
        XCTAssertFalse(run.record(succeeded: true))
        for _ in 0..<29 { XCTAssertFalse(run.record(succeeded: false)) }
        XCTAssertTrue(run.record(succeeded: false), "and again for the next run")
    }

    /// What makes the sender leave HEVC, for real: a session that takes every
    /// submit and rejects every output. #271 is such a session: above the
    /// H.264 level's pixel rate VideoToolbox reports no error and hands back
    /// no frame. That has to count as a failure, or the receiver stays black
    /// with every counter green.
    func testASessionThatDropsEveryFrameSilentlyIsAPersistentFailureReportedOnce() throws {
        try requireHardwareEncoder()
        let overLevel = PixelSize(width: 2752, height: 2064)
        let reports = Box(0)
        let encoder = try makeEncoder(configuration(size: overLevel, framesPerSecond: 120),
                                      onPersistentFailure: { _ in reports.update { $0 += 1 } })
        defer { encoder.invalidate() }
        let frame = try buffer(size: overLevel)

        let first = try encodeAndWait(encoder, frame, at: 0)
        guard first.failure == .rejected(noErr) else {
            throw EncoderTestMachine.cannotRun(
                "this encoder does not drop H.264 above level 5.2 silently: \(first)")
        }
        XCTAssertEqual(logged.encodeFailures, ["encoder output rejected: nil buffer despite noErr (1 since last report)"])

        for index in 1..<29 {
            XCTAssertEqual(try encodeAndWait(encoder, frame, at: Int64(index)).failure, .rejected(noErr))
        }
        drainOutput()
        XCTAssertEqual(reports.value, 0, "29 in a row")

        XCTAssertEqual(try encodeAndWait(encoder, frame, at: 29).failure, .rejected(noErr))
        drainOutput()
        XCTAssertEqual(reports.value, 1, "the 30th")

        for index in 30..<60 {
            XCTAssertEqual(try encodeAndWait(encoder, frame, at: Int64(index)).failure, .rejected(noErr))
        }
        drainOutput()
        XCTAssertEqual(reports.value, 1, "once per run, not once per frame")
        XCTAssertEqual(encoder.inFlight, 0)
    }

    /// The same on any machine, where no encoder may be at hand that can be
    /// made to reject output: every submit is a real one that VideoToolbox
    /// takes, and the test answers it the way VideoToolbox answers a frame
    /// it rejects. The output queue is parked, so the real answer cannot
    /// get there first; it is dropped when it comes.
    func testASessionWhoseEveryOutputIsRejectedIsAPersistentFailureReportedOnce() throws {
        let reports = Box<[ObjectIdentifier]>([])
        let encoder = try makeEncoder(onPersistentFailure: { failing in
            reports.update { $0.append(ObjectIdentifier(failing)) }
        })
        defer { encoder.invalidate() }
        let release = holdOutput()
        defer { release() }
        let rejected = Box(0)
        let status = kVTVideoEncoderMalfunctionErr

        for index in 0..<60 {
            XCTAssertEqual(encoder.encode(try buffer(), pts: time(Int64(index))) { result in
                if result.failure == .rejected(status) { rejected.update { $0 += 1 } }
            }, .submitted)
            XCTAssertEqual(encoder.inFlight, 1)
            encoder.rejectOldestFrameInFlightForTesting(status: status)
            XCTAssertEqual(encoder.inFlight, 0, "a rejected frame frees its slot")
        }
        XCTAssertEqual(rejected.value, 60, "each frame was answered on the spot")
        XCTAssertEqual(reports.value, [], "the report is waiting on the output queue")

        release()
        drainOutput()
        drainOutput()
        XCTAssertEqual(reports.value, [ObjectIdentifier(encoder)], "once for 60 failures in a row")
        XCTAssertEqual(rejected.value, 60, "VideoToolbox's own late answers answered nothing twice")
        XCTAssertEqual(logged.encodeFailures.first,
                       "encoder output rejected: status \(status) (1 since last report)")
    }

    /// One line a second while a session keeps failing, and the count that
    /// was held back is not lost when the encoder goes away.
    func testFailureLogIsThrottledAndItsRemainderReportedOnInvalidate() throws {
        let encoder = try makeEncoder()
        killSession(of: encoder)

        let route = try encodeOnDeadSession(encoder, at: 0)
        for index in 1..<5 {
            XCTAssertEqual(try encodeOnDeadSession(encoder, at: Int64(index)), route)
        }
        XCTAssertEqual(logged.encodeFailures, [route.logLine(count: 1)])

        encoder.invalidate()

        XCTAssertEqual(logged.encodeFailures, [route.logLine(count: 1), route.logLine(count: 4)])
    }

    /// An encoder that was replaced has nothing left to say about the
    /// stream: the sender must not switch codecs on its account.
    func testAnInvalidatedEncoderReportsNoPersistentFailure() throws {
        let reports = Box(0)
        // Room for all 30: where the error comes through the output handler
        // (`DeadSessionRoute`) each frame holds its slot until the parked
        // output queue runs.
        let encoder = try makeEncoder(maxInFlight: 30, onPersistentFailure: { _ in reports.update { $0 += 1 } })
        let release = holdOutput()
        defer { release() }
        killSession(of: encoder)

        for index in 0..<30 {
            _ = encoder.encode(try buffer(), pts: time(Int64(index))) { _ in }
        }
        // The report is on its way to the output queue; invalidation wins.
        encoder.invalidate()
        release()
        drainOutput()
        XCTAssertEqual(reports.value, 0)

        for index in 30..<90 {
            XCTAssertEqual(encoder.encode(try buffer(), pts: time(Int64(index))) { _ in }, .invalidated)
        }
        drainOutput()
        XCTAssertEqual(reports.value, 0)
    }

    // MARK: - Threads

    /// Capture submits on one queue while setup, reconfiguration and stop
    /// come from others. Whatever the interleaving: every frame the encoder
    /// accepted is answered exactly once, none it refused is, and no slot
    /// is left taken.
    func testConcurrentUseAnswersEveryAcceptedFrameExactlyOnce() throws {
        let encoder = try makeEncoder(maxInFlight: 2)
        let frame = try buffer()
        let accepted = Box<Set<Int>>([])
        let answered = Box<[Int: Int]>([:])
        let workers = 4, rounds = 150

        DispatchQueue.concurrentPerform(iterations: workers + 1) { worker in
            guard worker < workers else {
                usleep(20_000)
                encoder.invalidate()
                return
            }
            for round in 0..<rounds {
                let id = worker * rounds + round
                let submission = encoder.encode(frame, pts: time(Int64(id)),
                                                forceKeyframe: round % 40 == 0) { _ in
                    answered.update { $0[id, default: 0] += 1 }
                }
                if submission == .submitted { accepted.update { $0.insert(id) } }
                _ = encoder.inFlight
                if round % 7 == 0 { encoder.setBitrate(4_000_000 + round * 1_000) }
                if round % 31 == 0 { encoder.forgetInFlight() }
                usleep(200)
            }
        }
        encoder.invalidate()
        drainOutput()
        drainOutput()

        XCTAssertEqual(Set(answered.value.keys), accepted.value)
        XCTAssertEqual(answered.value.values.filter { $0 != 1 }, [], "exactly once each")
        XCTAssertEqual(encoder.inFlight, 0)
        XCTAssertFalse(isLive(encoder.sessionForTesting))
    }

    // MARK: - Helpers

    private func configuration(_ codec: String = VideoStreamConfiguration.h264Codec,
                               size: PixelSize = PixelSize(width: 640, height: 360),
                               framesPerSecond: Int = 60) -> VideoStreamConfiguration {
        VideoStreamConfiguration(codec: codec, encodedSize: size, bitrate: 6_000_000,
                                 framesPerSecond: framesPerSecond)
    }

    /// HEVC is hardware only, so a machine without that encoder cannot run an
    /// HEVC test. Any other error making an encoder fails the test: an H.264
    /// session can be made on every Mac.
    private func makeEncoder(_ configuration: VideoStreamConfiguration? = nil,
                             lowLatency: Bool = true, maxInFlight: Int = 1,
                             onPersistentFailure: @escaping (VideoEncoder) -> Void = { _ in }) throws -> VideoEncoder {
        let configuration = configuration ?? self.configuration()
        if configuration.codec == VideoStreamConfiguration.hevcCodec {
            try EncoderTestMachine.requireHardwareEncoder(for: configuration)
        }
        return try VideoEncoder(configuration: configuration, lowLatencyRateControl: lowLatency,
                                maxInFlight: maxInFlight, outputQueue: output,
                                log: logged.append, onPersistentFailure: onPersistentFailure)
    }

    /// For the tests that wait for encoded output: only a hardware encoder
    /// emits a frame without being fed the next ones (`EncoderTestMachine`).
    private func requireHardwareEncoder(_ codec: String = VideoStreamConfiguration.h264Codec,
                                        line: UInt = #line) throws {
        try EncoderTestMachine.requireHardwareEncoder(for: configuration(codec), line: line)
    }

    /// No encoder has this ID, so VideoToolbox finds none for it.
    private var refusedSpecification: [CFString: Any] {
        [kVTVideoEncoderSpecification_EncoderID: "app.opendisplay.tests.no-such-encoder" as CFString]
    }

    /// What the sender retries with: its specification without low-latency
    /// rate control.
    private var standardSpecification: [CFString: Any] {
        VideoEncoder.specifications(codec: VideoStreamConfiguration.h264Codec, lowLatency: false)[0]
    }

    /// Park the output queue until the returned closure is called.
    private func holdOutput() -> () -> Void {
        let gate = DispatchSemaphore(value: 0)
        let parked = DispatchSemaphore(value: 0)
        let released = Box(false)
        output.async {
            parked.signal()
            gate.wait()
        }
        parked.wait()
        return {
            // Safe to call twice: once by the test, once by its `defer`.
            let first = released.update { value -> Bool in
                defer { value = true }
                return !value
            }
            if first { gate.signal() }
        }
    }

    /// Returns once everything queued on the output queue so far has run.
    private func drainOutput() {
        output.sync {}
    }

    /// End the session behind the encoder's back: from then on VideoToolbox
    /// fails every frame, like a session that died under a sender.
    ///
    /// The way to make frames fail here. Feeding the encoder a pixel format
    /// it cannot convert fails them too, but that error path inside
    /// VideoToolbox reads garbage and crashes under Thread Sanitizer.
    private func killSession(of encoder: VideoEncoder) {
        VTCompressionSessionInvalidate(encoder.sessionForTesting)
    }

    /// How VideoToolbox answers a frame for a dead session. Up to macOS
    /// 27.0 the submit itself is refused. From macOS 27.2 the submit is
    /// taken and the same error comes through the output handler. The
    /// encoder counts and reports both alike; only the log line differs.
    private enum DeadSessionRoute: Equatable {
        case returnValue, outputHandler

        func logLine(count: Int) -> String {
            switch self {
            case .returnValue:
                return "VTCompressionSessionEncodeFrame failed: \(kVTInvalidSessionErr) (\(count) since last report)"
            case .outputHandler:
                return "encoder output rejected: status \(kVTInvalidSessionErr) (\(count) since last report)"
            }
        }
    }

    /// Submit one frame to a session `killSession` ended, and return once
    /// it is answered, whichever way the answer comes. Not with the output
    /// queue parked: an answer through the output handler needs it.
    @discardableResult
    private func encodeOnDeadSession(_ encoder: VideoEncoder, at frame: Int64, answers: Box<Int>? = nil,
                                     line: UInt = #line) throws -> DeadSessionRoute {
        let answer = Box<VideoEncoder.EncodeError?>(nil)
        let answered = DispatchSemaphore(value: 0)
        let submission = encoder.encode(try buffer(), pts: time(frame)) { result in
            answers?.update { $0 += 1 }
            answer.update { $0 = result.failure }
            answered.signal()
        }
        switch submission {
        case .failed(let status):
            XCTAssertEqual(status, kVTInvalidSessionErr, line: line)
            return .returnValue
        case .submitted:
            XCTAssertEqual(answered.wait(timeout: .now() + 5), .success,
                           "a frame the dead session took was never answered", line: line)
            XCTAssertEqual(answer.value, .rejected(kVTInvalidSessionErr), line: line)
            return .outputHandler
        case .busy, .invalidated:
            XCTFail("a dead session answered \(submission)", line: line)
            return .returnValue
        }
    }

    private func isLive(_ session: VTCompressionSession) -> Bool {
        var value: Unmanaged<CFTypeRef>?
        let status = withUnsafeMutablePointer(to: &value) {
            VTSessionCopyProperty(session, key: kVTCompressionPropertyKey_ExpectedFrameRate,
                                  allocator: nil, valueOut: $0)
        }
        value?.release()
        return status != kVTInvalidSessionErr
    }

    private func bitrate(of encoder: VideoEncoder) -> Int? {
        var value: Unmanaged<CFTypeRef>?
        let status = withUnsafeMutablePointer(to: &value) {
            VTSessionCopyProperty(encoder.sessionForTesting, key: kVTCompressionPropertyKey_AverageBitRate,
                                  allocator: nil, valueOut: $0)
        }
        guard status == noErr else { return nil }
        return (value?.takeRetainedValue() as? NSNumber)?.intValue
    }

    private func time(_ frame: Int64) -> CMTime {
        CMTime(value: frame, timescale: 60)
    }

    /// Submit one frame and wait for its answer.
    private func encodeAndWait(_ encoder: VideoEncoder, _ pixelBuffer: CVPixelBuffer,
                               at frame: Int64, forceKeyframe: Bool = false,
                               line: UInt = #line) throws -> Result<VideoEncoder.EncodedFrame, VideoEncoder.EncodeError> {
        let answer = Box<Result<VideoEncoder.EncodedFrame, VideoEncoder.EncodeError>?>(nil)
        let answered = expectation(description: "frame \(frame)")
        let submission = encoder.encode(pixelBuffer, pts: time(frame),
                                        forceKeyframe: forceKeyframe) { result in
            answer.update { $0 = result }
            answered.fulfill()
        }
        XCTAssertEqual(submission, .submitted, line: line)
        wait(for: [answered], timeout: 5)
        return try XCTUnwrap(answer.value, line: line)
    }

    /// A frame the way ScreenCaptureKit delivers it: IOSurface-backed NV12,
    /// here with a vertical gradient so frames differ.
    private func buffer(shade: UInt8 = 128, size: PixelSize? = nil) throws -> CVPixelBuffer {
        let size = size ?? configuration().encodedSize
        var created: CVPixelBuffer?
        CVPixelBufferCreate(nil, size.width, size.height,
                            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                            [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &created)
        let pixelBuffer = try XCTUnwrap(created)
        CVPixelBufferLockBaseAddress(pixelBuffer, [])
        defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, []) }
        for plane in 0..<CVPixelBufferGetPlaneCount(pixelBuffer) {
            guard let base = CVPixelBufferGetBaseAddressOfPlane(pixelBuffer, plane) else { continue }
            let stride = CVPixelBufferGetBytesPerRowOfPlane(pixelBuffer, plane)
            for row in 0..<CVPixelBufferGetHeightOfPlane(pixelBuffer, plane) {
                // Luma: the gradient. Chroma: neutral.
                let value = plane == 0 ? Int32(shade &+ UInt8(truncatingIfNeeded: row / 4)) : 128
                memset(base + row * stride, value, stride)
            }
        }
        return pixelBuffer
    }

    /// The NAL units of an Annex B stream, without their start codes.
    private func units(_ data: Data) -> [[UInt8]] {
        let bytes = [UInt8](data)
        var starts: [Int] = []
        var index = 0
        while index + 4 <= bytes.count {
            if bytes[index] == 0, bytes[index + 1] == 0, bytes[index + 2] == 0, bytes[index + 3] == 1 {
                starts.append(index + 4)
                index += 4
            } else {
                index += 1
            }
        }
        return starts.enumerated().map { position, start in
            let end = position + 1 < starts.count ? starts[position + 1] - 4 : bytes.count
            return Array(bytes[start..<end])
        }
    }

    private func h264UnitTypes(_ data: Data) -> [UInt8] {
        units(data).compactMap { $0.first.map { $0 & 0x1F } }
    }

    /// An IDR slice makes a keyframe; nothing else in the stream does.
    private func isH264Keyframe(_ data: Data) -> Bool {
        h264UnitTypes(data).contains(5)
    }

    /// The picture size a decoder gets from a keyframe's leading parameter
    /// sets, parsed by Core Media the way the receivers do it.
    private func encodedSize(ofKeyframe data: Data, hevc: Bool) throws -> PixelSize {
        let format = try formatDescription(ofKeyframe: data, hevc: hevc)
        let dimensions = CMVideoFormatDescriptionGetDimensions(format)
        return PixelSize(width: Int(dimensions.width), height: Int(dimensions.height))
    }

    private func formatDescription(ofKeyframe data: Data, hevc: Bool) throws -> CMFormatDescription {
        let sets = Array(units(data).prefix(hevc ? 3 : 2))
        let pointers: [UnsafePointer<UInt8>] = sets.map { set in
            let copy = UnsafeMutablePointer<UInt8>.allocate(capacity: set.count)
            copy.initialize(from: set, count: set.count)
            return UnsafePointer(copy)
        }
        defer { pointers.forEach { $0.deallocate() } }
        let sizes = sets.map(\.count)
        var format: CMFormatDescription?
        let status = hevc
            ? CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                allocator: nil, parameterSetCount: sets.count,
                parameterSetPointers: pointers, parameterSetSizes: sizes,
                nalUnitHeaderLength: 4, extensions: nil, formatDescriptionOut: &format)
            : CMVideoFormatDescriptionCreateFromH264ParameterSets(
                allocator: nil, parameterSetCount: sets.count,
                parameterSetPointers: pointers, parameterSetSizes: sizes,
                nalUnitHeaderLength: 4, formatDescriptionOut: &format)
        XCTAssertEqual(status, noErr, "the parameter sets did not parse")
        return try XCTUnwrap(format)
    }

    private func assertDisplayP3ColorExtensions(_ format: CMFormatDescription, line: UInt = #line) {
        func ext(_ key: CFString) -> String? {
            CMFormatDescriptionGetExtension(format, extensionKey: key) as? String
        }
        XCTAssertEqual(ext(kCMFormatDescriptionExtension_ColorPrimaries),
                       kCVImageBufferColorPrimaries_P3_D65 as String, line: line)
        XCTAssertEqual(ext(kCMFormatDescriptionExtension_TransferFunction),
                       kCVImageBufferTransferFunction_sRGB as String, line: line)
        XCTAssertEqual(ext(kCMFormatDescriptionExtension_YCbCrMatrix),
                       kCVImageBufferYCbCrMatrix_ITU_R_709_2 as String, line: line)
    }

    private func flatNV12Buffer(y: UInt8, cb: UInt8, cr: UInt8,
                                size: PixelSize? = nil) throws -> CVPixelBuffer {
        let size = size ?? configuration().encodedSize
        var created: CVPixelBuffer?
        CVPixelBufferCreate(nil, size.width, size.height,
                            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                            [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &created)
        let pixelBuffer = try XCTUnwrap(created)
        CVPixelBufferLockBaseAddress(pixelBuffer, [])
        defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, []) }
        if let yBase = CVPixelBufferGetBaseAddressOfPlane(pixelBuffer, 0) {
            let stride = CVPixelBufferGetBytesPerRowOfPlane(pixelBuffer, 0)
            let height = CVPixelBufferGetHeightOfPlane(pixelBuffer, 0)
            memset(yBase, Int32(y), stride * height)
        }
        if let uvBase = CVPixelBufferGetBaseAddressOfPlane(pixelBuffer, 1)?.assumingMemoryBound(to: UInt8.self) {
            let stride = CVPixelBufferGetBytesPerRowOfPlane(pixelBuffer, 1)
            let width = CVPixelBufferGetWidthOfPlane(pixelBuffer, 1)
            let height = CVPixelBufferGetHeightOfPlane(pixelBuffer, 1)
            for row in 0..<height {
                let rowPtr = uvBase + row * stride
                for col in 0..<width {
                    rowPtr[col * 2] = cb
                    rowPtr[col * 2 + 1] = cr
                }
            }
        }
        return pixelBuffer
    }

    private func attachmentString(_ buffer: CVPixelBuffer, _ key: CFString) -> String? {
        CVBufferCopyAttachment(buffer, key, nil) as? String
    }

    private func decodeKeyframe(_ data: Data, hevc: Bool) throws -> CVPixelBuffer {
        let format = try formatDescription(ofKeyframe: data, hevc: hevc)
        let vcl = units(data).dropFirst(hevc ? 3 : 2)
        var avcc = Data()
        for nalu in vcl {
            var length = UInt32(nalu.count).bigEndian
            withUnsafeBytes(of: &length) { avcc.append(contentsOf: $0) }
            avcc.append(contentsOf: nalu)
        }
        var block: CMBlockBuffer?
        let allocStatus = CMBlockBufferCreateWithMemoryBlock(
            allocator: nil, memoryBlock: nil, blockLength: avcc.count,
            blockAllocator: nil, customBlockSource: nil, offsetToData: 0,
            dataLength: avcc.count, flags: 0, blockBufferOut: &block)
        XCTAssertEqual(allocStatus, kCMBlockBufferNoErr)
        let blockBuffer = try XCTUnwrap(block)
        let copyStatus = avcc.withUnsafeBytes { bytes in
            CMBlockBufferReplaceDataBytes(with: bytes.baseAddress!, blockBuffer: blockBuffer,
                                          offsetIntoDestination: 0, dataLength: avcc.count)
        }
        XCTAssertEqual(copyStatus, kCMBlockBufferNoErr)

        var sample: CMSampleBuffer?
        var sampleSize = avcc.count
        let sampleStatus = CMSampleBufferCreateReady(
            allocator: nil, dataBuffer: blockBuffer, formatDescription: format,
            sampleCount: 1, sampleTimingEntryCount: 0, sampleTimingArray: nil,
            sampleSizeEntryCount: 1, sampleSizeArray: &sampleSize,
            sampleBufferOut: &sample)
        XCTAssertEqual(sampleStatus, noErr)
        let sampleBuffer = try XCTUnwrap(sample)

        let attrs: [CFString: Any] = [
            kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        ]
        var session: VTDecompressionSession?
        let sessionStatus = VTDecompressionSessionCreate(
            allocator: nil, formatDescription: format, decoderSpecification: nil,
            imageBufferAttributes: attrs as CFDictionary, outputCallback: nil,
            decompressionSessionOut: &session)
        XCTAssertEqual(sessionStatus, noErr)
        let decoder = try XCTUnwrap(session)
        defer { VTDecompressionSessionInvalidate(decoder) }

        var decoded: CVPixelBuffer?
        var decodeStatus = noErr
        let submitStatus = VTDecompressionSessionDecodeFrame(
            decoder, sampleBuffer: sampleBuffer, flags: [], infoFlagsOut: nil
        ) { status, _, imageBuffer, _, _ in
            decodeStatus = status
            decoded = imageBuffer
        }
        XCTAssertEqual(submitStatus, noErr)
        XCTAssertEqual(decodeStatus, noErr)
        return try XCTUnwrap(decoded)
    }

    private func centerNV12Sample(_ buffer: CVPixelBuffer) -> (y: UInt8, cb: UInt8, cr: UInt8) {
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        let yBase = CVPixelBufferGetBaseAddressOfPlane(buffer, 0)!.assumingMemoryBound(to: UInt8.self)
        let yStride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
        let yW = CVPixelBufferGetWidthOfPlane(buffer, 0)
        let yH = CVPixelBufferGetHeightOfPlane(buffer, 0)
        let y = yBase[(yH / 2) * yStride + (yW / 2)]

        let uvBase = CVPixelBufferGetBaseAddressOfPlane(buffer, 1)!.assumingMemoryBound(to: UInt8.self)
        let uvStride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 1)
        let uvW = CVPixelBufferGetWidthOfPlane(buffer, 1)
        let uvH = CVPixelBufferGetHeightOfPlane(buffer, 1)
        let uvOffset = (uvH / 2) * uvStride + (uvW / 2) * 2
        return (y, uvBase[uvOffset], uvBase[uvOffset + 1])
    }

    private func hevcUnitTypes(_ data: Data) -> [UInt8] {
        units(data).compactMap { $0.first.map { ($0 >> 1) & 0x3F } }
    }
}

/// A value shared between the test and the encoder's output queue.
private final class Box<Value> {
    private let lock = NSLock()
    private var stored: Value

    init(_ value: Value) {
        stored = value
    }

    var value: Value {
        lock.lock()
        defer { lock.unlock() }
        return stored
    }

    @discardableResult
    func update<Result>(_ change: (inout Value) -> Result) -> Result {
        lock.lock()
        defer { lock.unlock() }
        return change(&stored)
    }
}

/// The encoder's log lines, instead of the real log file.
private final class Lines {
    private let lines = Box<[String]>([])

    /// Without what session creation logged: on a Mac that has no
    /// low-latency encoder that is the fallback line (#133).
    var encodeFailures: [String] {
        lines.value.filter { !$0.hasPrefix("VTCompressionSessionCreate") }
    }

    /// What session creation logged: the retry and the failure.
    var sessionCreation: [String] {
        lines.value.filter { $0.hasPrefix("VTCompressionSessionCreate") || $0.hasPrefix("FATAL") }
    }

    func append(_ line: String) {
        lines.update { $0.append(line) }
    }
}

private extension Result {
    var failure: Failure? {
        if case .failure(let error) = self { return error }
        return nil
    }
}
