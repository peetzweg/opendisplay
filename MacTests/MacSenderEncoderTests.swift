import CoreMedia
import CoreVideo
import Network
import VideoToolbox
import XCTest

/// What `MacSender` does with its encoder and with the encoder's answers:
/// when a keyframe request is kept, what a reconnect and a cancelled start
/// leave behind, and when a failing HEVC stream is given up.
///
/// The sender here is never started, so it has no receiver, no display and
/// no capture. The tests make its encoder and submit frames through the
/// sender's own code (`...ForTesting`), on the sender's queue like the
/// capture callback does. Encoder completions run on that queue too, so a
/// frame submitted inside `onQueueForTesting` stays in flight until the
/// block returns, however fast the encoder is.
///
/// The sender logs through `Log`; the tests capture those lines, which also
/// keeps them out of the log file on the machine that runs the tests.
@available(macOS 14.0, *)
final class MacSenderEncoderTests: XCTestCase {
    private var sender: MacSender!
    private let logged = LoggedLines()

    override class func setUp() {
        super.setUp()
        EncoderTestMachine.announceOnce()
    }

    override func setUp() {
        super.setUp()
        Log.captureForTesting(logged.append)
        // Nothing listens on the discard port, should a test ever dial.
        sender = MacSender(transport: .tcp(.hostPort(host: "127.0.0.1", port: 9)),
                           name: "MacSenderEncoderTests", mode: .extend)
    }

    override func tearDown() {
        stopSender()
        sender = nil
        Log.captureForTesting(nil)
        super.tearDown()
    }

    // MARK: - Keyframe requests

    func testAKeyframeRequestIsSpentOnTheFrameThatIsSubmitted() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()

        sender.onQueueForTesting {
            XCTAssertTrue(sender.needsKeyframeForTesting, "a new sender owes its receiver a keyframe")
            sender.encodeForTesting(frame, pts: time(0))

            XCTAssertEqual(encoder.inFlight, 1)
            XCTAssertFalse(sender.needsKeyframeForTesting)
        }
    }

    /// The watchdog replays the last frame as a keyframe without asking
    /// whether the encoder is free. Refused as busy, the request must stay,
    /// or the receiver that asked never gets its keyframe.
    func testAKeyframeRequestSurvivesABusyEncoder() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()

        sender.onQueueForTesting {
            sender.encodeForTesting(frame, pts: time(0))   // takes the one slot
            sender.needsKeyframeForTesting = true          // a reconnect, a receiver's request
            sender.encodeForTesting(frame, pts: time(1))

            XCTAssertEqual(encoder.inFlight, 1, "the second frame was refused")
            XCTAssertTrue(sender.needsKeyframeForTesting)
        }
    }

    /// A capture restart on another thread replaces the encoder between the
    /// moment a submit reads it and the submit itself. The frame goes
    /// nowhere, so its keyframe request must not go with it.
    func testAKeyframeRequestSurvivesAnEncoderInvalidatedUnderTheSubmit() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()
        encoder.invalidate()

        sender.onQueueForTesting {
            sender.encodeForTesting(frame, pts: time(0))

            XCTAssertTrue(sender.needsKeyframeForTesting)
        }
        XCTAssertEqual(encoder.inFlight, 0)
    }

    // MARK: - Reconnect

    /// A frame in flight when the connection drops belongs to the old
    /// connection. The new peer's first frame, its keyframe, must not be
    /// refused as busy behind it.
    func testAReconnectFreesTheSlotOfAFrameInFlight() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()

        sender.onQueueForTesting {
            sender.encodeForTesting(frame, pts: time(0))
            XCTAssertEqual(encoder.inFlight, 1)

            sender.scheduleReconnectForTesting()

            XCTAssertEqual(encoder.inFlight, 0)
            sender.needsKeyframeForTesting = true          // what the new connection sets
            sender.encodeForTesting(frame, pts: time(1))
            XCTAssertEqual(encoder.inFlight, 1, "the new peer's frame was submitted")
            XCTAssertFalse(sender.needsKeyframeForTesting, "as its keyframe")
        }
        stopSender()   // before the redial a reconnect schedules
    }

    // MARK: - One encoder at a time (#474)

    /// Capture recovery and the rebuild after display renumbering set an
    /// encoder up over a live one.
    func testSettingUpOverALiveEncoderEndsIt() throws {
        let first = try sender.setupEncoderForTesting(configuration())
        let session = first.sessionForTesting

        let second = try sender.setupEncoderForTesting(configuration())

        XCTAssertTrue(first.isInvalidated)
        XCTAssertFalse(isLive(session))
        XCTAssertTrue(sender.encoderForTesting === second)
        XCTAssertTrue(isLive(second.sessionForTesting))
        XCTAssertEqual(logged.lines(withPrefix: "encoder ready: 640x360 H264 6Mbps @60fps quality=best ").count, 2)
    }

    func testStopEndsTheEncoder() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        let session = encoder.sessionForTesting

        stopSender()

        XCTAssertNil(sender.encoderForTesting)
        XCTAssertFalse(isLive(session))
    }

    /// A start cancelled after its capture began ends its own encoder.
    func testACancelledStartEndsItsOwnEncoder() throws {
        let own = try sender.setupEncoderForTesting(configuration())
        let session = own.sessionForTesting

        sender.discardPipelineForTesting(ofCancelledStartWith: own)

        XCTAssertNil(sender.encoderForTesting)
        XCTAssertFalse(isLive(session))
    }

    /// Two starts can overlap (a rotation during a capture recovery). When
    /// the older one is cancelled after the newer one made its encoder, that
    /// encoder is the stream's and stays.
    func testACancelledStartSparesTheEncoderOfANewerStart() throws {
        let own = try sender.setupEncoderForTesting(configuration())
        let newer = try sender.setupEncoderForTesting(configuration())

        sender.discardPipelineForTesting(ofCancelledStartWith: own)

        XCTAssertTrue(sender.encoderForTesting === newer)
        XCTAssertFalse(newer.isInvalidated)
        XCTAssertTrue(isLive(newer.sessionForTesting))
    }

    // MARK: - Giving up HEVC

    /// An HEVC session that fails every frame leaves the receiver black; the
    /// sender switches the stream to H.264. Here the session dies under the
    /// sender and the capture callback keeps submitting.
    func testAnHEVCEncoderFailingThirtyFramesInARowIsGivenUp() throws {
        let hevc = configuration(VideoStreamConfiguration.hevcCodec)
        try EncoderTestMachine.requireHardwareEncoder(for: hevc)
        let encoder = try sender.setupEncoderForTesting(hevc)
        let frame = try buffer()
        VTCompressionSessionInvalidate(encoder.sessionForTesting)

        submit(frame, times: VideoEncoder.persistentFailureThreshold - 1)
        XCTAssertFalse(sender.hevcEncoderFailedForTesting)

        submit(frame, times: 1, from: VideoEncoder.persistentFailureThreshold - 1)
        XCTAssertTrue(sender.hevcEncoderFailedForTesting)
        XCTAssertEqual(logged.lines(withPrefix: "HEVC encoder failed"),
                       ["HEVC encoder failed 30 frames in a row; switching to H.264"])
    }

    /// The same when the error only comes through the output handler, which
    /// is how macOS 27.2 reports a dead session. Runs on any macOS: every
    /// submit is a real one that VideoToolbox takes, and the test answers it
    /// the way the output handler does, inside the turn that submitted it.
    func testAnHEVCEncoderWhoseOutputFailsThirtyFramesInARowIsGivenUp() throws {
        let hevc = configuration(VideoStreamConfiguration.hevcCodec)
        try EncoderTestMachine.requireHardwareEncoder(for: hevc)
        let encoder = try sender.setupEncoderForTesting(hevc)
        let frame = try buffer()

        for index in 0..<VideoEncoder.persistentFailureThreshold {
            XCTAssertFalse(sender.hevcEncoderFailedForTesting, "frame \(index)")
            sender.onQueueForTesting {
                sender.encodeForTesting(frame, pts: time(index))
                XCTAssertEqual(encoder.inFlight, 1)
                encoder.answerOldestFrameInFlightForTesting(.failure(.rejected(kVTInvalidSessionErr)))
                XCTAssertEqual(encoder.inFlight, 0, "a rejected frame frees its slot")
            }
            sender.onQueueForTesting {}
        }

        XCTAssertTrue(sender.hevcEncoderFailedForTesting)
        XCTAssertEqual(logged.lines(withPrefix: "HEVC encoder failed"),
                       ["HEVC encoder failed 30 frames in a row; switching to H.264"])
    }

    /// HEVC is given up once per sender. A second report (an HEVC encoder
    /// made while the switch to H.264 was still under way) must not start
    /// the switch again.
    func testHEVCIsGivenUpOnce() throws {
        let hevc = configuration(VideoStreamConfiguration.hevcCodec)
        try EncoderTestMachine.requireHardwareEncoder(for: hevc)
        let encoder = try sender.setupEncoderForTesting(hevc)

        sender.onQueueForTesting {
            sender.handlePersistentFailureForTesting(of: encoder)
            sender.handlePersistentFailureForTesting(of: encoder)
        }

        XCTAssertTrue(sender.hevcEncoderFailedForTesting)
        XCTAssertEqual(logged.lines(withPrefix: "HEVC encoder failed").count, 1)
    }

    /// There is nothing below H.264 to switch to, so a session that rejects
    /// every frame is rebuilt instead: an encoder VideoToolbox cannot use does
    /// not come back by itself (-12915/-12907).
    func testAnH264EncoderFailingThirtyFramesInARowRebuildsTheEncoder() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()
        VTCompressionSessionInvalidate(encoder.sessionForTesting)

        submit(frame, times: VideoEncoder.persistentFailureThreshold)

        XCTAssertFalse(sender.hevcEncoderFailedForTesting)
        XCTAssertEqual(logged.lines(withPrefix: "encoder failed"),
                       ["encoder failed 30 frames in a row; rebuilding it (1/3)"])
    }

    /// Rebuilding an encoder that stays unavailable is bounded: after three
    /// attempts the sender stops hammering VideoToolbox and asks the user to
    /// reconnect, instead of a black receiver that only a relaunch clears.
    func testRepeatedEncoderFailuresStopRebuildingAndAskTheUserToReconnect() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        try failOneFrame(of: encoder)

        reportPersistentFailure(of: encoder, times: 5)

        XCTAssertEqual(logged.lines(withPrefix: "encoder failed").count, 3)
        XCTAssertEqual(logged.lines(withPrefix: "video encoder unavailable"),
                       ["video encoder unavailable after 3 rebuilds; asking to reconnect"])
        XCTAssertFalse(sender.hevcEncoderFailedForTesting)
    }

    /// Frames the encoder skips without an error (rate control, the H.264
    /// level's pixel rate) are not a dead session: a new one would skip
    /// them too. Such a stream is left alone, as before, however long the
    /// run of skipped frames gets.
    func testAnH264EncoderThatOnlySkipsFramesIsNotRebuilt() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()

        for index in 0..<(2 * VideoEncoder.persistentFailureThreshold) {
            sender.onQueueForTesting {
                sender.encodeForTesting(frame, pts: time(index))
                encoder.answerOldestFrameInFlightForTesting(.failure(.rejected(noErr)))
            }
            sender.onQueueForTesting {}
        }

        XCTAssertEqual(logged.lines(withPrefix: "encoder failed"), [])
        XCTAssertEqual(logged.lines(withPrefix: "video encoder unavailable"), [])
        XCTAssertTrue(sender.encoderForTesting === encoder)
    }

    /// The budget comes back only after a healthy run. A session that gets a
    /// few frames out between its failures (H.264 above its level under
    /// noise, on a real Mac: 46 rebuilds in 75 s) would otherwise rebuild
    /// for ever.
    func testAShortRunOfDeliveredFramesDoesNotRestoreTheRebuildBudget() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        try failOneFrame(of: encoder)
        reportPersistentFailure(of: encoder, times: 2)

        try deliver(MacSender.healthyFramesAfterRebuild - 1, from: encoder, startingAt: 1)
        reportPersistentFailure(of: encoder, times: 2)

        XCTAssertEqual(logged.lines(withPrefix: "encoder failed").map { String($0.suffix(5)) },
                       ["(1/3)", "(2/3)", "(3/3)"])
        XCTAssertEqual(logged.lines(withPrefix: "video encoder unavailable").count, 1)
    }

    func testAHealthyRunRestoresTheRebuildBudget() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        try failOneFrame(of: encoder)
        reportPersistentFailure(of: encoder, times: 2)

        try deliver(MacSender.healthyFramesAfterRebuild, from: encoder, startingAt: 1)
        reportPersistentFailure(of: encoder, times: 1)

        XCTAssertEqual(logged.lines(withPrefix: "encoder failed").map { String($0.suffix(5)) },
                       ["(1/3)", "(2/3)", "(1/3)"])
        XCTAssertEqual(logged.lines(withPrefix: "video encoder unavailable"), [])
    }

    /// The run has to be unbroken: one failed frame starts it again.
    func testAFailedFrameStartsTheHealthyRunAgain() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        try failOneFrame(of: encoder)
        let most = MacSender.healthyFramesAfterRebuild - 1
        reportPersistentFailure(of: encoder, times: 2)

        try deliver(most, from: encoder, startingAt: 1)
        try failOneFrame(of: encoder, at: most + 1)
        try deliver(most, from: encoder, startingAt: most + 2)
        reportPersistentFailure(of: encoder, times: 1)

        XCTAssertEqual(logged.lines(withPrefix: "encoder failed").map { String($0.suffix(5)) },
                       ["(1/3)", "(2/3)", "(3/3)"])
    }

    // MARK: - One rebuild at a time

    /// The sender here has no stream, like one still in setup or one whose
    /// capture is being recovered. A rebuild must not start beside what is
    /// building the stream: it is left as a request, which setup, a running
    /// reconfigure and a capture recovery round all end with.
    func testARebuildAskedForWhileTheStreamIsBeingBuiltIsLeftAsARequest() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        try failOneFrame(of: encoder)
        XCTAssertFalse(sender.onQueueForTesting { sender.canvasNeedsRebuildForTesting })

        reportPersistentFailure(of: encoder, times: 1)

        XCTAssertTrue(sender.onQueueForTesting { sender.canvasNeedsRebuildForTesting })
    }

    // MARK: - What the window says about a given-up encoder

    /// The stream can come back after the sender gave up (VideoToolbox takes
    /// frames again, or a rotation made a new encoder that works). The
    /// window must not go on asking for a reconnect then.
    @MainActor
    func testAHealthyRunTakesTheGiveUpMessageDown() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        try failOneFrame(of: encoder)
        XCTAssertEqual(status { reportPersistentFailure(of: encoder, times: 4) },
                       "Video encoder unavailable — reconnect")

        let said = try status {
            try deliver(MacSender.healthyFramesAfterRebuild, from: encoder, startingAt: 1)
        }

        XCTAssertEqual(said, "Extending to device (640×360)")
    }

    /// A capture start (a rotation, a capture recovery) puts its own status
    /// over the message. When its encoder fails as well, the message is back.
    @MainActor
    func testTheGiveUpMessageIsSaidAgainWhileTheEncoderKeepsFailing() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        try failOneFrame(of: encoder)
        _ = status { reportPersistentFailure(of: encoder, times: 4) }

        let said = status { reportPersistentFailure(of: encoder, times: 1) }

        XCTAssertEqual(said, "Video encoder unavailable — reconnect")
        XCTAssertEqual(logged.lines(withPrefix: "video encoder unavailable").count, 1, "logged once")
    }

    /// A frame VideoToolbox fails never reached the receiver. If it carried
    /// the forced IDR, the request has to survive, or the receiver waits for a
    /// keyframe that never comes and stays black. Whichever way the failure
    /// is reported: by the submit's return value, or through the output
    /// handler a turn later (macOS 27.2, see `submit`).
    func testAFailedFrameKeepsTheKeyframeRequest() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()
        VTCompressionSessionInvalidate(encoder.sessionForTesting)
        XCTAssertTrue(sender.onQueueForTesting { sender.needsKeyframeForTesting })

        submit(frame, times: 1)

        XCTAssertTrue(sender.onQueueForTesting { sender.needsKeyframeForTesting },
                      "a keyframe the encoder refused must stay requested")
    }

    /// The output-handler route on any macOS: the submit is taken, so the
    /// request is spent, and the failed answer has to bring it back.
    func testAFrameWhoseOutputFailsKeepsTheKeyframeRequest() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()

        sender.onQueueForTesting {
            sender.encodeForTesting(frame, pts: time(0))
            XCTAssertFalse(sender.needsKeyframeForTesting, "spent on the submitted frame")
            encoder.answerOldestFrameInFlightForTesting(.failure(.rejected(kVTInvalidSessionErr)))
            XCTAssertTrue(sender.needsKeyframeForTesting,
                          "a keyframe the encoder rejected must be asked for again")
        }
    }

    /// The report of an encoder the stream has since replaced says nothing
    /// about the one it has now.
    func testAPersistentFailureOfAReplacedEncoderIsIgnored() throws {
        let hevc = configuration(VideoStreamConfiguration.hevcCodec)
        try EncoderTestMachine.requireHardwareEncoder(for: hevc)
        let replaced = try sender.setupEncoderForTesting(hevc)
        let current = try sender.setupEncoderForTesting(hevc)

        sender.onQueueForTesting { sender.handlePersistentFailureForTesting(of: replaced) }
        XCTAssertFalse(sender.hevcEncoderFailedForTesting)
        XCTAssertEqual(logged.lines(withPrefix: "HEVC encoder failed"), [])

        sender.onQueueForTesting { sender.handlePersistentFailureForTesting(of: current) }
        XCTAssertTrue(sender.hevcEncoderFailedForTesting)
    }

    // MARK: - What the sender says

    /// An encoder that cannot be made ends the session with this error; the
    /// window shows its text behind "Failed: ".
    func testAnEncoderThatCannotBeMadeFailsWithTheSendersError() {
        let unmakeable = configuration(size: PixelSize(width: 0, height: 0))

        XCTAssertThrowsError(try sender.setupEncoderForTesting(unmakeable)) { error in
            let error = error as NSError
            XCTAssertEqual(error.domain, "MacSender")
            XCTAssertEqual(error.code, 4)
            XCTAssertTrue(error.localizedDescription.hasPrefix(
                "This Mac's video encoder could not be started (VideoToolbox error -"),
                error.localizedDescription)
        }
        XCTAssertNil(sender.encoderForTesting)
        XCTAssertEqual(logged.lines(withPrefix: "FATAL").count, 1)
        XCTAssertEqual(logged.lines(withPrefix: "encoder ready"), [])
    }

    func testTheEncoderReadyLine() {
        let pixel = VideoStreamConfiguration(codec: VideoStreamConfiguration.hevcCodec,
                                             encodedSize: PixelSize(width: 1080, height: 2424),
                                             bitrate: 18_000_000, framesPerSecond: 60)
        let legacy = VideoStreamConfiguration(codec: VideoStreamConfiguration.h264Codec,
                                              encodedSize: PixelSize(width: 4096, height: 2304),
                                              bitrate: 18_000_000, framesPerSecond: 55)

        XCTAssertEqual(
            MacSender.encoderReadyLine(pixel, bitrate: 18_000_000, quality: .best, rateControl: .lowLatency),
            "encoder ready: 1080x2424 HEVC 18Mbps @60fps quality=best lowLatencyRC=true")
        XCTAssertEqual(
            MacSender.encoderReadyLine(legacy, bitrate: 40_000_000, quality: .balanced, rateControl: .standard),
            "encoder ready: 4096x2304 H264 40Mbps @55fps quality=balanced lowLatencyRC=false")
        XCTAssertEqual(
            MacSender.encoderReadyLine(legacy, bitrate: 18_000_000, quality: .best,
                                       rateControl: .standardAfterFallback),
            "encoder ready: 4096x2304 H264 18Mbps @55fps quality=best lowLatencyRC=false (fallback)")
    }

    // MARK: - Helpers

    private func configuration(_ codec: String = VideoStreamConfiguration.h264Codec,
                               size: PixelSize = PixelSize(width: 640, height: 360)) -> VideoStreamConfiguration {
        VideoStreamConfiguration(codec: codec, encodedSize: size, bitrate: 6_000_000, framesPerSecond: 60)
    }

    /// `stop()` on the sender's queue. The app calls it on the main thread,
    /// where its unsynchronised cancel of the drop replay timer races that
    /// timer (as on main; Thread Sanitizer reports it). Not this suite's
    /// subject, so the tests stay clear of it.
    private func stopSender() {
        sender.onQueueForTesting { sender.stop() }
    }

    private func time(_ frame: Int) -> CMTime {
        CMTime(value: Int64(frame), timescale: 60)
    }

    /// One frame of `encoder` answered with a real error, the way the output
    /// handler reports a dead session: from then on the sender takes a
    /// persistent failure of this encoder for one worth a rebuild.
    private func failOneFrame(of encoder: VideoEncoder, at index: Int = 0) throws {
        let frame = try buffer()
        sender.onQueueForTesting {
            sender.encodeForTesting(frame, pts: time(index))
            encoder.answerOldestFrameInFlightForTesting(.failure(.rejected(kVTInvalidSessionErr)))
        }
        sender.onQueueForTesting {}
    }

    /// `count` frames in a row that come back encoded, on any machine: each
    /// is submitted for real and answered in VideoToolbox's place inside the
    /// turn that submitted it. (The software encoder of a CI machine holds
    /// its output back, so its own answers cannot be waited for.)
    private func deliver(_ count: Int, from encoder: VideoEncoder, startingAt first: Int) throws {
        let frame = try buffer()
        let encoded = VideoEncoder.EncodedFrame(data: Data(), submittedAt: Date(), emittedAt: Date(),
                                                encodeDuration: 0)
        for index in first..<(first + count) {
            sender.onQueueForTesting {
                sender.encodeForTesting(frame, pts: time(index))
                encoder.answerOldestFrameInFlightForTesting(.success(encoded))
            }
        }
    }

    /// What the encoder tells the sender each time thirty of its frames in a
    /// row have failed.
    private func reportPersistentFailure(of encoder: VideoEncoder, times: Int) {
        sender.onQueueForTesting {
            for _ in 0..<times { sender.handlePersistentFailureForTesting(of: encoder) }
        }
    }

    /// The status text `action` makes the sender show, nil when it shows none.
    @MainActor
    private func status(_ action: () throws -> Void) rethrows -> String? {
        let shown = expectation(description: "a status text")
        shown.assertForOverFulfill = false
        var text: String?
        sender.onStatus = { text = $0; shown.fulfill() }
        try action()
        wait(for: [shown], timeout: 5)
        sender.onStatus = nil
        return text
    }

    /// Submit `times` frames, each in its own turn of the sender's queue, and
    /// return once everything their answers queued there has run. For a
    /// session that was ended behind the encoder, and for a live one on a
    /// hardware encoder (which answers each frame without being fed the next).
    ///
    /// Up to macOS 27.0 VideoToolbox refuses such a submit by its return
    /// value. From macOS 27.2 it takes the frame and reports the error
    /// through the output handler, so the answer comes a moment later, in a
    /// turn of its own. Each frame is waited for: the next one would
    /// otherwise find the slot taken and not count.
    private func submit(_ frame: CVPixelBuffer, times: Int, from first: Int = 0) {
        let encoder = sender.onQueueForTesting { sender.encoderForTesting }
        for index in first..<(first + times) {
            sender.onQueueForTesting { sender.encodeForTesting(frame, pts: time(index)) }
            let deadline = Date().addingTimeInterval(5)
            while let encoder, encoder.inFlight > 0, Date() < deadline { usleep(200) }
            // The answer's own turn, then what that turn queued (the report
            // of a persistent failure).
            sender.onQueueForTesting {}
            sender.onQueueForTesting {}
        }
    }

    /// A frame the way ScreenCaptureKit delivers it: IOSurface-backed NV12.
    private func buffer() throws -> CVPixelBuffer {
        let size = configuration().encodedSize
        var created: CVPixelBuffer?
        CVPixelBufferCreate(nil, size.width, size.height,
                            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                            [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &created)
        return try XCTUnwrap(created)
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
}

/// What the sender logged, instead of the log file.
private final class LoggedLines {
    private let lock = NSLock()
    private var lines: [String] = []

    func append(_ line: String) {
        lock.lock()
        lines.append(line)
        lock.unlock()
    }

    func lines(withPrefix prefix: String) -> [String] {
        lock.lock()
        defer { lock.unlock() }
        return lines.filter { $0.hasPrefix(prefix) }
    }
}
