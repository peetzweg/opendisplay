// VideoEncoder — one VideoToolbox compression session, from creation to
// invalidation.
//
// An encoder owns exactly one session for its whole life: the throwing init
// creates, configures and prepares it, `invalidate()` ends it, and `deinit`
// ends whatever was not. A stream that needs another session (new size, new
// codec, capture restart) makes a new encoder and invalidates the old one,
// so a session nobody will invalidate cannot exist. That matters: a session
// that is only released stays alive in VTEncoderXPCService with its buffers
// (~170 MB at 2048x1536) until the app quits (#474).
//
// What VideoToolbox is told about a session is plain data here (the encoder
// specifications to try, the properties to set), so the tests can pin it:
// a change to the stream's encoder settings is then always a deliberate one.
//
// Threading: every method may be called from any thread. One lock guards
// everything that changes after init, and the session is only used with it
// held, so a submit, a bitrate change and invalidation never overlap inside
// VideoToolbox. Two rules keep that free of deadlocks:
//
//   1. The VideoToolbox output handler takes no lock: it converts the frame
//      and hops to `outputQueue`. VideoToolbox may run it inline under a
//      submit, and it holds later submits back while a handler has not
//      returned (measured: the fourth submit behind a blocked handler blocks
//      with it). A handler waiting for the lock a submit holds would never
//      get it.
//   2. `VTCompressionSessionInvalidate` runs after the lock is released,
//      once the encoder is marked invalidated under it: from then on no
//      other call reaches the session. It blocks until VideoToolbox has
//      emitted the frames in flight and their handlers have returned
//      (measured 10-60 ms on Apple silicon, macOS 27), which must not stall
//      readers of `inFlight`.
//
// Completions and `onPersistentFailure` run on `outputQueue`, never under
// the lock.

import CoreMedia
import Foundation
import VideoToolbox

/// The receiver presents immediately. These timestamps are used only by
/// VideoToolbox for rate control. Keep cadence through 30–120 fps, but do
/// not let a still desktop bank seconds of unused bits for a scene change.
/// Capture, admission, input and latency measurements use their real clocks.
struct EncoderMediaTime {
    private var lastSource: CMTime?
    private var lastOutput: CMTime?

    mutating func next(_ time: CMTime, fps: Int, h264: Bool) -> CMTime {
        guard h264, fps > 60, fps <= 240, time.isNumeric else { return time }
        defer { lastSource = time }
        guard let previous = lastSource, let output = lastOutput else {
            lastOutput = time
            return time
        }
        let delta = CMTimeSubtract(time, previous)
        let frame = CMTime(value: 1, timescale: CMTimeScale(fps))
        let maximum = CMTime(value: 4, timescale: CMTimeScale(fps))
        let step = delta.isNumeric && delta > .zero ? min(delta, maximum) : frame
        // Use a common high-resolution scale even when source PTS and
        // replay ticks have different timescales.
        let next = CMTimeAdd(CMTimeConvertScale(output, timescale: 1_000_000_000, method: .default),
                             CMTimeConvertScale(step, timescale: 1_000_000_000, method: .default))
        lastOutput = next
        return next
    }
}

final class VideoEncoder {

    /// One encoded frame, ready for the wire.
    struct EncodedFrame {
        /// Annex B: NAL units behind 00 00 00 01 start codes. A keyframe
        /// starts with its parameter sets (H.264: SPS, PPS; HEVC: VPS, SPS,
        /// PPS), so a receiver can start decoding at any keyframe.
        let data: Data
        /// Wall clock at submit and once the frame was ready to send, for
        /// the receiver's latency telemetry.
        let submittedAt: Date
        let emittedAt: Date
        /// Submit to VideoToolbox's answer, on a monotonic clock. Nothing
        /// reads it yet: it is the input of the encoder budget in the 120 Hz
        /// work, which has to measure while streaming because one Mac varies
        /// a lot from session to session (5K on an M1 Pro: 41 ms, then
        /// 22 ms).
        let encodeDuration: TimeInterval
    }

    enum Submission: Equatable {
        /// VideoToolbox took the frame. Its completion runs exactly once.
        case submitted
        /// `maxInFlight` frames are in flight already. Nothing was submitted.
        case busy
        /// The encoder was invalidated. Nothing was submitted.
        case invalidated
        /// VideoToolbox refused the frame.
        case failed(OSStatus)
    }

    enum EncodeError: Error, Equatable {
        /// VideoToolbox answered with an error, or with no error and no
        /// frame (what it does above the H.264 level's pixel rate).
        case rejected(OSStatus)
        /// A frame came back without bytes that could be read.
        case unreadable
        /// The encoder was invalidated while the frame was in flight.
        case invalidated
    }

    typealias Completion = (Result<EncodedFrame, EncodeError>) -> Void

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

    /// Failed frames in a row, with no success between, that make a failure
    /// persistent: half a second at 60 fps.
    static let persistentFailureThreshold = 30

    /// Counts failed frames in a row. A session can be created and then
    /// reject every frame, which no other counter shows: the receiver just
    /// stays black.
    struct FailureRun {
        private var length = 0

        /// Returns true once per run, on the frame that makes it
        /// `persistentFailureThreshold` long.
        mutating func record(succeeded: Bool) -> Bool {
            length = succeeded ? 0 : length + 1
            return length == VideoEncoder.persistentFailureThreshold
        }
    }

    let configuration: VideoStreamConfiguration
    let rateControl: RateControl
    /// How many frames may be in flight at once; `encode` answers `.busy`
    /// beyond it.
    let maxInFlight: Int

    private let outputQueue: DispatchQueue
    private let onPersistentFailure: (VideoEncoder) -> Void
    private let log: (String) -> Void
    private let lock = NSLock()
    /// Guarded by `lock`: reach it through `withState` only.
    private var state: State

    private struct State {
        let session: VTCompressionSession
        var mediaTime = EncoderMediaTime()
        var isInvalidated = false
        /// Frames VideoToolbox still owes an answer for. A completion leaves
        /// this table exactly once, under the lock, and only then runs.
        var pending: [UInt64: PendingFrame] = [:]
        var nextFrameID: UInt64 = 0
        /// The pending frames that count against `maxInFlight`.
        var inFlight = 0
        var failureRun = FailureRun()
        /// What the most recent failed frame was answered with. `noErr` for
        /// a frame VideoToolbox skipped without an error.
        var lastFailureStatus: OSStatus = noErr
        // Encode failures repeat every frame once the session goes bad;
        // throttle the log to one line a second and carry the count.
        var submitFailureLog = ThrottledLogPolicy<OSStatus>()
        // Same for VideoToolbox rejecting a frame it had accepted; separate
        // policy so "submit failed" and "output rejected" stay distinguishable.
        var outputFailureLog = ThrottledLogPolicy<OSStatus>()

        /// Take frame `id` out of the pending table, releasing its slot. Nil
        /// when it was answered already.
        mutating func settle(_ id: UInt64) -> Completion? {
            guard let frame = pending.removeValue(forKey: id) else { return nil }
            if frame.holdsSlot { inFlight -= 1 }
            return frame.completion
        }

        mutating func noteFailure(_ status: OSStatus, kind: FailureKind) -> FollowUps {
            let now = ProcessInfo.processInfo.systemUptime
            var followUps = FollowUps()
            lastFailureStatus = status
            followUps.persistentFailure = failureRun.record(succeeded: false)
            switch kind {
            case .submit:
                followUps.log = (kind, submitFailureLog.record(status, at: now))
            case .output:
                followUps.log = (kind, outputFailureLog.record(status, at: now))
            }
            return followUps
        }

        mutating func flushFailureLog(_ kind: FailureKind) -> ThrottledLogPolicy<OSStatus>.Report? {
            let now = ProcessInfo.processInfo.systemUptime
            switch kind {
            case .submit:
                return submitFailureLog.flush(at: now)
            case .output:
                return outputFailureLog.flush(at: now)
            }
        }

        /// Mark the encoder invalidated and hand out what is left to finish
        /// outside the lock. Nil when it already was.
        mutating func beginTeardown() -> Teardown? {
            guard !isInvalidated else { return nil }
            isInvalidated = true
            let abandoned = pending.sorted { $0.key < $1.key }.map { $0.value.completion }
            pending.removeAll()
            inFlight = 0
            // Failures the throttle still holds would otherwise go unreported:
            // their flush finds an encoder that is gone.
            var reports: [(kind: FailureKind, report: ThrottledLogPolicy<OSStatus>.Report)] = []
            if let report = flushFailureLog(.submit) { reports.append((.submit, report)) }
            if let report = flushFailureLog(.output) { reports.append((.output, report)) }
            return Teardown(session: session, abandoned: abandoned, reports: reports)
        }
    }

    private struct PendingFrame {
        let completion: Completion
        var holdsSlot: Bool
    }

    private enum FailureKind {
        case submit, output
    }

    /// What a state change asks for once the lock is released.
    private struct FollowUps {
        var log: (kind: FailureKind, action: ThrottledLogPolicy<OSStatus>.Action)?
        var persistentFailure = false
    }

    private struct Teardown {
        let session: VTCompressionSession
        let abandoned: [Completion]
        let reports: [(kind: FailureKind, report: ThrottledLogPolicy<OSStatus>.Report)]
    }

    /// Create, configure and prepare the session.
    ///
    /// - Parameters:
    ///   - bitrate: Average bitrate, when it is not the configuration's.
    ///   - lowLatencyRateControl: Ask for low-latency rate control first
    ///     (see `specifications`).
    ///   - maxInFlight: Frames allowed in flight at once.
    ///   - outputQueue: A serial queue for completions and
    ///     `onPersistentFailure`. A frame stops counting as in flight in the
    ///     same turn of this queue in which its completion runs, so a sender
    ///     that hands the frame to its socket there never shows a gap
    ///     between "encoding" and "sending".
    ///   - log: Where the encoder's log lines go; the tests collect them.
    ///   - onPersistentFailure: Called once each time
    ///     `persistentFailureThreshold` frames in a row have failed. Not
    ///     called for an invalidated encoder.
    convenience init(configuration: VideoStreamConfiguration,
                     bitrate: Int? = nil,
                     lowLatencyRateControl: Bool = true,
                     maxInFlight: Int = 1,
                     outputQueue: DispatchQueue,
                     log: @escaping (String) -> Void = { Log.info($0) },
                     onPersistentFailure: @escaping (VideoEncoder) -> Void = { _ in }) throws {
        try self.init(configuration: configuration, bitrate: bitrate,
                      attempts: Self.specifications(codec: configuration.codec,
                                                    lowLatency: lowLatencyRateControl),
                      lowLatencyRateControl: lowLatencyRateControl, maxInFlight: maxInFlight,
                      outputQueue: outputQueue, log: log, onPersistentFailure: onPersistentFailure)
    }

    /// `attempts`: the encoder specifications to try, in order.
    private init(configuration: VideoStreamConfiguration,
                 bitrate: Int?,
                 attempts: [[CFString: Any]],
                 lowLatencyRateControl: Bool,
                 maxInFlight: Int,
                 outputQueue: DispatchQueue,
                 log: @escaping (String) -> Void,
                 onPersistentFailure: @escaping (VideoEncoder) -> Void) throws {
        let made = try Self.makeSession(for: configuration,
                                        bitrate: bitrate ?? configuration.bitrate,
                                        attempts: attempts,
                                        lowLatency: lowLatencyRateControl, log: log)
        self.configuration = configuration
        self.rateControl = made.rateControl
        self.maxInFlight = max(1, maxInFlight)
        self.outputQueue = outputQueue
        self.log = log
        self.onPersistentFailure = onPersistentFailure
        self.state = State(session: made.session)
    }

    deinit {
        // The backstop: an encoder that is dropped without `invalidate()`
        // still ends its session, and still answers its frames in flight.
        invalidate()
    }

    // MARK: - Encoding

    /// Frames in flight: submitted, and not yet handed to their completion.
    var inFlight: Int { withState { $0.inFlight } }

    var isInvalidated: Bool { withState { $0.isInvalidated } }

    /// The status of the most recent failed frame; `noErr` when VideoToolbox
    /// skipped it without an error (rate control, the H.264 level's pixel
    /// rate) or when no frame has failed. Tells a dead session from a
    /// session that is only skipping.
    var lastFailureStatus: OSStatus { withState { $0.lastFailureStatus } }

    /// Submit one frame. `completion` runs on `outputQueue`, exactly once,
    /// if and only if this returns `.submitted`; the frame counts as in
    /// flight until then. `forceKeyframe` makes this frame a keyframe,
    /// whatever buffer it is (a captured frame, a replayed one, a blank).
    @discardableResult
    func encode(_ pixelBuffer: CVPixelBuffer, pts: CMTime, forceKeyframe: Bool = false,
                completion: @escaping Completion) -> Submission {
        var followUps = FollowUps()
        let submission: Submission = withState { state in
            guard !state.isInvalidated else { return .invalidated }
            guard state.inFlight < maxInFlight else { return .busy }
            let id = state.nextFrameID
            state.nextFrameID &+= 1
            state.pending[id] = PendingFrame(completion: completion, holdsSlot: true)
            state.inFlight += 1
            let queue = outputQueue
            var mediaTime = state.mediaTime
            let codingTime = mediaTime.next(pts, fps: configuration.framesPerSecond,
                                            h264: configuration.codec == VideoStreamConfiguration.h264Codec)
            let submittedAt = Date()
            let submittedUptime = ProcessInfo.processInfo.systemUptime
            let status = VTCompressionSessionEncodeFrame(
                state.session,
                imageBuffer: pixelBuffer,
                presentationTimeStamp: codingTime,
                duration: .invalid,
                frameProperties: forceKeyframe ? Self.forceKeyframeProperties : nil,
                infoFlagsOut: nil
            ) { [weak self] status, _, sampleBuffer in
                // On a VideoToolbox thread, or inline before the submit
                // returns: no lock here (rule 1 above).
                let encodeDuration = ProcessInfo.processInfo.systemUptime - submittedUptime
                let result = VideoEncoder.result(status: status, sampleBuffer: sampleBuffer,
                                                 submittedAt: submittedAt, encodeDuration: encodeDuration)
                queue.async { self?.deliver(result, forFrame: id) }
            }
            guard status != noErr else {
                state.mediaTime = mediaTime
                return .submitted
            }
            // VideoToolbox does not call the handler for a frame it refused,
            // so the frame is answered here, by the return value.
            _ = state.settle(id)
            followUps = state.noteFailure(status, kind: .submit)
            return .failed(status)
        }
        perform(followUps)
        return submission
    }

    /// Stop counting the frames now in flight against `maxInFlight`. They
    /// still complete. For a reconnect: their output belongs to the old
    /// connection and the sender drops it, so the new peer's first frame
    /// (its keyframe) must not wait behind them.
    func forgetInFlight() {
        withState { state in
            for id in state.pending.keys {
                state.pending[id]?.holdsSlot = false
            }
            state.inFlight = 0
        }
    }

    /// Change the session's average bitrate. No effect once invalidated.
    func setBitrate(_ bitrate: Int) {
        guard bitrate > 0 else { return }
        withState { state in
            guard !state.isInvalidated else { return }
            VTSessionSetProperty(state.session, key: kVTCompressionPropertyKey_AverageBitRate,
                                 value: bitrate as CFNumber)
        }
    }

    /// End the session. Idempotent. `encode` answers `.invalidated` from now
    /// on, `inFlight` is 0, and every frame still in flight gets
    /// `.failure(.invalidated)`.
    ///
    /// VideoToolbox emits the frames in flight while it invalidates
    /// (measured, not documented). Nothing here depends on it: those frames
    /// are answered from the pending table before the call, and their late
    /// output is dropped.
    func invalidate() {
        guard let teardown = withState({ $0.beginTeardown() }) else { return }
        for entry in teardown.reports {
            report(entry.report, entry.kind)
        }
        let abandoned = teardown.abandoned
        if !abandoned.isEmpty {
            outputQueue.async {
                for completion in abandoned {
                    completion(.failure(.invalidated))
                }
            }
        }
        VTCompressionSessionInvalidate(teardown.session)
    }

    /// On `outputQueue`: VideoToolbox answered frame `id`.
    private func deliver(_ result: Result<EncodedFrame, EncodeError>, forFrame id: UInt64) {
        var followUps = FollowUps()
        let completion: Completion? = withState { state in
            // Gone from the table: `invalidate()` answered it first.
            guard let completion = state.settle(id) else { return nil }
            if case .failure(.rejected(let status)) = result {
                // A session rejecting every frame looks healthy in all other
                // counters — the receiver just stays black. Don't be silent.
                followUps = state.noteFailure(status, kind: .output)
            } else {
                _ = state.failureRun.record(succeeded: true)
            }
            return completion
        }
        guard let completion else { return }
        perform(followUps)
        completion(result)
    }

    private func perform(_ followUps: FollowUps) {
        if let entry = followUps.log {
            switch entry.action {
            case .report(let failures):
                report(failures, entry.kind)
            case .schedule(let delay):
                // One flush per window: the policy asks for the next one
                // only after this one ran.
                let kind = entry.kind
                outputQueue.asyncAfter(deadline: .now() + delay) { [weak self] in
                    self?.flushFailureLog(kind)
                }
            case .none:
                break
            }
        }
        if followUps.persistentFailure {
            outputQueue.async { [weak self] in
                guard let self, !self.isInvalidated else { return }
                self.onPersistentFailure(self)
            }
        }
    }

    private func flushFailureLog(_ kind: FailureKind) {
        let failures = withState { $0.flushFailureLog(kind) }
        if let failures { report(failures, kind) }
    }

    private func report(_ failures: ThrottledLogPolicy<OSStatus>.Report, _ kind: FailureKind) {
        switch kind {
        case .submit:
            log("VTCompressionSessionEncodeFrame failed: \(failures.detail) (\(failures.count) since last report)")
        case .output:
            // VideoToolbox can reject a frame with noErr + a nil buffer (e.g.
            // above the H.264 level pixel-rate ceiling) — call that case out.
            let cause = failures.detail == noErr ? "nil buffer despite noErr" : "status \(failures.detail)"
            log("encoder output rejected: \(cause) (\(failures.count) since last report)")
        }
    }

    private func withState<T>(_ body: (inout State) -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body(&state)
    }

    private static let forceKeyframeProperties =
        [kVTEncodeFrameOptionKey_ForceKeyFrame: kCFBooleanTrue!] as CFDictionary

    #if DEBUG
    /// Test seam: an encoder made from these specifications instead of
    /// `specifications(codec:lowLatency:)`. A Mac with a low-latency encoder
    /// never takes the retry by itself (#133); an impossible first
    /// specification makes it.
    convenience init(configuration: VideoStreamConfiguration,
                     specificationsForTesting attempts: [[CFString: Any]],
                     outputQueue: DispatchQueue,
                     log: @escaping (String) -> Void) throws {
        try self.init(configuration: configuration, bitrate: nil, attempts: attempts,
                      lowLatencyRateControl: true, maxInFlight: 1,
                      outputQueue: outputQueue, log: log, onPersistentFailure: { _ in })
    }

    /// Test seam: the session itself, so a test can ask VideoToolbox
    /// whether it was invalidated and what its properties are. Everything
    /// else goes through the methods above, under the lock.
    var sessionForTesting: VTCompressionSession { withState { $0.session } }

    /// Test seam: answer the oldest frame in flight the way VideoToolbox
    /// does when it rejects one (`status`, no frame), on the caller's
    /// thread. For machines whose encoder cannot be made to reject output.
    /// The test parks the output queue first, so VideoToolbox's own answer
    /// cannot get there before this one; it is dropped when it comes.
    func rejectOldestFrameInFlightForTesting(status: OSStatus) {
        guard let id = withState({ $0.pending.keys.min() }) else { return }
        deliver(.failure(.rejected(status)), forFrame: id)
    }
    #endif

    // MARK: - What VideoToolbox is told

    /// Only for negotiated high-refresh H.264. There is no high-rate
    /// default on main. For a small target, leave enough room for an IDR.
    static func burstLimits(_ config: VideoStreamConfiguration, bitrate: Int) -> [NSNumber]? {
        guard config.framesPerSecond > 60, config.codec == VideoStreamConfiguration.h264Codec,
              bitrate > 0 else { return nil }
        return [NSNumber(value: max(750_000, bitrate / 64)), 0.1]
    }

    static func burstQP(_ config: VideoStreamConfiguration, bitrate: Int) -> Int? {
        guard burstLimits(config, bitrate: bitrate) != nil, bitrate >= 40_000_000 else { return nil }
        return config.framesPerSecond >= 100 && bitrate >= 60_000_000 ? 22 : 20
    }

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

    private static func makeSession(for configuration: VideoStreamConfiguration, bitrate: Int,
                                    attempts: [[CFString: Any]], lowLatency: Bool,
                                    log: (String) -> Void) throws -> (session: VTCompressionSession, rateControl: RateControl) {
        var created: VTCompressionSession?
        var status = noErr
        var usedFallback = false
        for (index, specification) in attempts.enumerated() {
            if index > 0 {
                log("VTCompressionSessionCreate failed with low-latency rate control (status \(status)) — retrying without an encoder specification")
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
            log("FATAL: VTCompressionSessionCreate failed (status \(status))")
            throw SetupError.sessionCreationFailed(status)
        }
        if let limits = burstLimits(configuration, bitrate: bitrate) {
            let status = VTSessionSetProperty(session, key: kVTCompressionPropertyKey_DataRateLimits,
                                              value: limits as CFArray)
            if status != noErr { log("Optional data rate limits unavailable (\(status))") }
            if let qp = burstQP(configuration, bitrate: bitrate) {
                let qpStatus = VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MinAllowedFrameQP,
                                                    value: qp as CFNumber)
                if qpStatus != noErr { log("Optional minimum QP unavailable (\(qpStatus))") }
            }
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

    // MARK: - Hardware HEVC probe

    private static let hevcProbeLock = NSLock()
    private static var hevcProbeResults: [String: Bool] = [:]

    /// Throwaway hardware HEVC session at this size, cached per size.
    static func canEncodeHEVC(_ size: PixelSize,
                              log: (String) -> Void = { Log.info($0) }) -> Bool {
        let key = "\(size.width)x\(size.height)"
        hevcProbeLock.lock()
        defer { hevcProbeLock.unlock() }
        if let known = hevcProbeResults[key] { return known }
        var session: VTCompressionSession?
        let spec = [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: kCFBooleanTrue] as CFDictionary
        let status = VTCompressionSessionCreate(
            allocator: nil, width: Int32(size.width), height: Int32(size.height),
            codecType: kCMVideoCodecType_HEVC, encoderSpecification: spec,
            imageBufferAttributes: nil, compressedDataAllocator: nil,
            outputCallback: nil, refcon: nil, compressionSessionOut: &session)
        if let session { VTCompressionSessionInvalidate(session) }
        let ok = status == noErr && session != nil
        hevcProbeResults[key] = ok
        // Logged once per size, however often the Display size captions ask.
        if !ok { log("HEVC encoder unavailable at \(key); using H.264") }
        return ok
    }

    // MARK: - VideoToolbox NALUs -> Annex B

    private static let startCode: [UInt8] = [0, 0, 0, 1]

    /// What the output handler makes of VideoToolbox's answer. Runs on the
    /// handler's thread, so the copy into Annex B stays off `outputQueue`.
    private static func result(status: OSStatus, sampleBuffer: CMSampleBuffer?, submittedAt: Date,
                               encodeDuration: TimeInterval) -> Result<EncodedFrame, EncodeError> {
        guard status == noErr, let sampleBuffer else { return .failure(.rejected(status)) }
        guard let data = annexB(from: sampleBuffer) else { return .failure(.unreadable) }
        return .success(EncodedFrame(data: data, submittedAt: submittedAt, emittedAt: Date(),
                                     encodeDuration: encodeDuration))
    }

    private static func annexB(from sample: CMSampleBuffer) -> Data? {
        guard let block = CMSampleBufferGetDataBuffer(sample) else { return nil }
        var len = 0, total = 0
        var ptr: UnsafeMutablePointer<Int8>?
        guard CMBlockBufferGetDataPointer(block, atOffset: 0,
                lengthAtOffsetOut: &len, totalLengthOut: &total,
                dataPointerOut: &ptr) == noErr, let ptr else { return nil }

        var out = Data(capacity: total + 128)
        // On keyframes, prepend decoder parameter sets from the format description.
        if isKeyframe(sample), let fmt = CMSampleBufferGetFormatDescription(sample) {
            let hevc = CMFormatDescriptionGetMediaSubType(fmt) == kCMVideoCodecType_HEVC
            for i in 0..<(hevc ? 3 : 2) {  // HEVC: VPS/SPS/PPS; H.264: SPS/PPS
                var psPtr: UnsafePointer<UInt8>?
                var psLen = 0
                let status = hevc
                    ? CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
                        fmt, parameterSetIndex: i,
                        parameterSetPointerOut: &psPtr,
                        parameterSetSizeOut: &psLen,
                        parameterSetCountOut: nil, nalUnitHeaderLengthOut: nil)
                    : CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                        fmt, parameterSetIndex: i,
                        parameterSetPointerOut: &psPtr,
                        parameterSetSizeOut: &psLen,
                        parameterSetCountOut: nil, nalUnitHeaderLengthOut: nil)
                if status == noErr,
                   let psPtr {
                    out.append(contentsOf: startCode)
                    out.append(Data(bytes: psPtr, count: psLen))
                }
            }
        }
        // Convert AVCC (4-byte length-prefixed NALUs) to Annex B start codes.
        let raw = UnsafeRawPointer(ptr)
        var offset = 0
        while offset + 4 <= total {
            var nalLen: UInt32 = 0
            memcpy(&nalLen, raw + offset, 4)
            nalLen = CFSwapInt32BigToHost(nalLen)
            offset += 4
            guard offset + Int(nalLen) <= total else { break }
            out.append(contentsOf: startCode)
            out.append(Data(bytes: raw + offset, count: Int(nalLen)))
            offset += Int(nalLen)
        }
        return out
    }

    private static func isKeyframe(_ sample: CMSampleBuffer) -> Bool {
        guard let arr = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false),
              let dict = (arr as? [[CFString: Any]])?.first else { return true }
        return !(dict[kCMSampleAttachmentKey_NotSync] as? Bool ?? false)
    }
}

extension VideoEncoder {
    /// The one reference a sender keeps to its encoder, behind a lock: the
    /// capture queue reads it for every frame while setup, reconfiguration
    /// and stop replace it from other threads.
    ///
    /// Replacing is the only way to change it, and replacing invalidates
    /// what was there, so no path can leave a live session behind (#474).
    final class Reference {
        private let lock = NSLock()
        private var encoder: VideoEncoder?   // guarded by `lock`

        var current: VideoEncoder? {
            lock.lock()
            defer { lock.unlock() }
            return encoder
        }

        /// Put `replacement` in (nil for none) and invalidate what it
        /// replaces.
        func replace(with replacement: VideoEncoder?) {
            lock.lock()
            let retired = encoder
            encoder = replacement
            lock.unlock()
            // Outside the lock: invalidation waits for VideoToolbox, and
            // readers must not wait with it.
            if retired !== replacement { retired?.invalidate() }
        }

        /// Empty the reference and invalidate `own`, but only while `own` is
        /// still the encoder in it. For a start that failed after making
        /// its encoder: an overlapping start may have replaced it since, and
        /// that newer encoder is not this one's to end.
        func invalidate(ifCurrent own: VideoEncoder) {
            lock.lock()
            let stillCurrent = encoder === own
            if stillCurrent { encoder = nil }
            lock.unlock()
            // Replaced: whoever replaced it invalidated it.
            if stillCurrent { own.invalidate() }
        }
    }
}
