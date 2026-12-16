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

    // MARK: - A capture that arrives while the encoder is busy

    /// The capture is skipped, and encoded in the very turn that frees the
    /// encoder. Left to the drop replay timer, a frame later, it used to lose
    /// to the next capture. (5 fps here so that the encode fits before "the
    /// next capture is due" however slow the machine is.)
    func testACaptureSkippedForABusyEncoderIsEncodedWhenTheEncoderIsFree() throws {
        let slowStream = configuration(framesPerSecond: 5)
        try EncoderTestMachine.requireHardwareEncoder(for: slowStream)
        let encoder = try sender.setupEncoderForTesting(slowStream)
        let frame = try buffer()

        sender.onQueueForTesting {
            sender.connectionReadyForTesting = true
            sender.captureForTesting(frame, pts: time(0))   // takes the one slot
            sender.needsKeyframeForTesting = true           // spent by the next frame submitted
            sender.captureForTesting(frame, pts: time(1))

            XCTAssertEqual(encoder.inFlight, 1, "the second capture was skipped")
            XCTAssertTrue(sender.captureIsWaitingForTesting)
            XCTAssertTrue(sender.needsKeyframeForTesting)
        }
        let leftWaitingBehindAFreeEncoder = waitForAnswers(of: encoder)

        XCTAssertFalse(leftWaitingBehindAFreeEncoder, "it was not left to the replay timer")
        sender.onQueueForTesting {
            XCTAssertFalse(sender.needsKeyframeForTesting, "the capture that waited was submitted")
            XCTAssertEqual(sender.encoderDropsForTesting, 0, "it was sent, so it is not a drop")
        }
    }

    /// An encode that takes longer than a frame (4K and up; 1,000 fps here,
    /// which no encode fits into) is left as it was: the capture stays with
    /// the drop replay timer, which submits it a frame later. (At this rate
    /// the encoder's rate control may skip that frame, so the test watches
    /// the submission, not the keyframe.)
    func testACaptureBehindAnEncodeLongerThanAFrameIsLeftToTheReplayTimer() throws {
        let fastStream = configuration(framesPerSecond: 1_000)
        try EncoderTestMachine.requireHardwareEncoder(for: fastStream)
        let encoder = try sender.setupEncoderForTesting(fastStream)
        let frame = try buffer()

        sender.onQueueForTesting {
            sender.connectionReadyForTesting = true
            sender.captureForTesting(frame, pts: time(0))
            sender.captureForTesting(frame, pts: time(1))
        }
        let leftWaitingBehindAFreeEncoder = waitForAnswers(of: encoder)

        XCTAssertTrue(leftWaitingBehindAFreeEncoder, "not encoded in the turn that freed the encoder")
        sender.onQueueForTesting {
            XCTAssertFalse(sender.captureIsWaitingForTesting, "the timer submitted it, as before")
            XCTAssertEqual(sender.encoderDropsForTesting, 0)
        }
    }

    /// The capture is encoded under its own display time. Stamped "now", as
    /// the timer's replay is, it moves the frame rate limit's next deadline
    /// past the next capture's display time, and that capture is refused.
    func testACaptureThatWaitedKeepsItsDisplayTime() throws {
        let slowStream = configuration(framesPerSecond: 5)   // as above: the encode fits
        try EncoderTestMachine.requireHardwareEncoder(for: slowStream)
        let encoder = try sender.setupEncoderForTesting(slowStream)
        let frame = try buffer()

        sender.onQueueForTesting {
            sender.connectionReadyForTesting = true
            sender.captureForTesting(frame, pts: time(0))
            sender.captureForTesting(frame, pts: time(1))
        }
        waitForAnswers(of: encoder)

        sender.onQueueForTesting {
            sender.captureForTesting(frame, pts: time(2))
            XCTAssertEqual(encoder.inFlight, 1, "the capture after the one that waited was submitted")
        }
    }

    /// Latest frame wins: a capture that is still waiting when the next one
    /// arrives is replaced, and that is the drop the counter reports.
    func testAWaitingCaptureReplacedByANewerOneIsTheDrop() throws {
        try EncoderTestMachine.requireHardwareEncoder(for: configuration())
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()

        sender.onQueueForTesting {
            sender.connectionReadyForTesting = true
            sender.captureForTesting(frame, pts: time(0))
            sender.captureForTesting(frame, pts: time(1))
            XCTAssertEqual(sender.encoderDropsForTesting, 0, "it may still be encoded")
            sender.captureForTesting(frame, pts: time(2))

            XCTAssertEqual(sender.encoderDropsForTesting, 1)
            XCTAssertTrue(sender.captureIsWaitingForTesting, "the newer capture waits in its place")
            XCTAssertEqual(encoder.inFlight, 1)
        }
        waitForAnswers(of: encoder)

        sender.onQueueForTesting {
            XCTAssertEqual(sender.encoderDropsForTesting, 1, "the newer one was sent")
            XCTAssertFalse(sender.captureIsWaitingForTesting)
        }
    }

    /// A frame in flight when the connection drops belongs to the old
    /// connection, and so does the capture that waited behind it: nothing is
    /// encoded for a receiver that is gone.
    func testAWaitingCaptureIsNotEncodedForAConnectionThatDropped() throws {
        try EncoderTestMachine.requireHardwareEncoder(for: configuration())
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()

        sender.onQueueForTesting {
            sender.connectionReadyForTesting = true
            sender.captureForTesting(frame, pts: time(0))
            sender.needsKeyframeForTesting = true
            sender.captureForTesting(frame, pts: time(1))
            sender.scheduleReconnectForTesting()
        }
        // The answer to the frame in flight and the drop replay timer (17 ms)
        // both come within this; the redial is a second away.
        usleep(150_000)

        sender.onQueueForTesting {
            XCTAssertEqual(encoder.inFlight, 0)
            XCTAssertTrue(sender.needsKeyframeForTesting, "nothing was submitted")
        }
        stopSender()   // before the redial a reconnect schedules
    }

    /// Without a receiver the capture callback submits nothing, so nothing
    /// can wait for the encoder either.
    func testNothingWaitsWithoutAReceiver() throws {
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()

        sender.onQueueForTesting {
            sender.captureForTesting(frame, pts: time(0))
            sender.captureForTesting(frame, pts: time(1))

            XCTAssertEqual(encoder.inFlight, 0)
            XCTAssertFalse(sender.captureIsWaitingForTesting)
            XCTAssertEqual(sender.encoderDropsForTesting, 0)
        }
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
                encoder.rejectOldestFrameInFlightForTesting(status: kVTInvalidSessionErr)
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

        sender.onQueueForTesting {
            for _ in 0..<5 { sender.handlePersistentFailureForTesting(of: encoder) }
        }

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
                encoder.rejectOldestFrameInFlightForTesting(status: noErr)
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
    func testAFewDeliveredFramesDoNotRestoreTheRebuildBudget() throws {
        try EncoderTestMachine.requireHardwareEncoder(for: configuration())
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()
        try failOneFrame(of: encoder)
        sender.onQueueForTesting {
            for _ in 0..<2 { sender.handlePersistentFailureForTesting(of: encoder) }
        }

        submit(frame, times: 10, from: 1)
        sender.onQueueForTesting {
            for _ in 0..<2 { sender.handlePersistentFailureForTesting(of: encoder) }
        }

        XCTAssertEqual(logged.lines(withPrefix: "encoder failed").map { String($0.suffix(5)) },
                       ["(1/3)", "(2/3)", "(3/3)"])
        XCTAssertEqual(logged.lines(withPrefix: "video encoder unavailable").count, 1)
    }

    func testAHealthyRunRestoresTheRebuildBudget() throws {
        try EncoderTestMachine.requireHardwareEncoder(for: configuration())
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()
        try failOneFrame(of: encoder)
        sender.onQueueForTesting {
            for _ in 0..<2 { sender.handlePersistentFailureForTesting(of: encoder) }
        }

        // Room for a frame or two the encoder may skip on a loaded machine.
        submit(frame, times: MacSender.healthyFramesAfterRebuild + 40, from: 1)
        sender.onQueueForTesting { sender.handlePersistentFailureForTesting(of: encoder) }

        XCTAssertEqual(logged.lines(withPrefix: "encoder failed").map { String($0.suffix(5)) },
                       ["(1/3)", "(2/3)", "(1/3)"])
        XCTAssertEqual(logged.lines(withPrefix: "video encoder unavailable"), [])
    }

    /// The run has to be unbroken: one failed frame starts it again.
    func testAFailedFrameStartsTheHealthyRunAgain() throws {
        try EncoderTestMachine.requireHardwareEncoder(for: configuration())
        let encoder = try sender.setupEncoderForTesting(configuration())
        let frame = try buffer()
        try failOneFrame(of: encoder)
        let most = MacSender.healthyFramesAfterRebuild - 20
        sender.onQueueForTesting {
            for _ in 0..<2 { sender.handlePersistentFailureForTesting(of: encoder) }
        }

        submit(frame, times: most, from: 1)
        sender.onQueueForTesting {
            sender.encodeForTesting(frame, pts: time(most + 1))
            encoder.rejectOldestFrameInFlightForTesting(status: kVTInvalidSessionErr)
        }
        submit(frame, times: most, from: most + 2)
        sender.onQueueForTesting { sender.handlePersistentFailureForTesting(of: encoder) }

        XCTAssertEqual(logged.lines(withPrefix: "encoder failed").map { String($0.suffix(5)) },
                       ["(1/3)", "(2/3)", "(3/3)"])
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
            encoder.rejectOldestFrameInFlightForTesting(status: kVTInvalidSessionErr)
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
                               size: PixelSize = PixelSize(width: 640, height: 360),
                               framesPerSecond: Int = 60) -> VideoStreamConfiguration {
        VideoStreamConfiguration(codec: codec, encodedSize: size, bitrate: 6_000_000,
                                 framesPerSecond: framesPerSecond)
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
    private func failOneFrame(of encoder: VideoEncoder) throws {
        let frame = try buffer()
        sender.onQueueForTesting {
            sender.encodeForTesting(frame, pts: time(0))
            encoder.rejectOldestFrameInFlightForTesting(status: kVTInvalidSessionErr)
        }
        sender.onQueueForTesting {}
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

    /// Returns once the encoder has answered every frame and no capture
    /// waits for it any more, and says whether a capture was ever seen
    /// waiting behind a free encoder on the way: that is one left to the
    /// drop replay timer. Each look is a turn of the sender's queue, so it
    /// never sees the middle of the turn that frees the encoder.
    @discardableResult
    private func waitForAnswers(of encoder: VideoEncoder) -> Bool {
        var leftWaitingBehindAFreeEncoder = false
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline {
            let (inFlight, waiting) = sender.onQueueForTesting {
                (encoder.inFlight, sender.captureIsWaitingForTesting)
            }
            if inFlight == 0, waiting { leftWaitingBehindAFreeEncoder = true }
            if inFlight == 0, !waiting { break }
            usleep(200)
        }
        sender.onQueueForTesting {}
        sender.onQueueForTesting {}
        return leftWaitingBehindAFreeEncoder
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
