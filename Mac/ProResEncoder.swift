// ProRes encoder (Shared/ProResStream.swift): the everyday "Low-latency
// Pencil" setting, plus debug experiments.
//
// One VTCompressionSession for one profile, in `hw` mode (the ProRes engine,
// AppleProResHW) or, in debug builds only, `sw` mode (VideoToolbox's software
// encoder, with its IOKit proof). MacSender feeds it the capture's 420v
// buffers in place of the HEVC encoder's, and falls back to HEVC on the first
// error from here.
import Foundation
import CoreMedia
import CoreVideo
import VideoToolbox
#if DEBUG
import IOKit
#endif

/// The durable crash guard for the everyday setting. A file, not a
/// `UserDefaults` key: defaults are cached and written back lazily, so a
/// kernel panic right after the encoder opened could lose the flag; this file
/// is flushed to the disk (F_FULLFSYNC) before the encoder session is made.
/// Found at the next launch, it means the last ProRes session did not end
/// cleanly, and the setting is switched off (`recoverAtLaunch`).
enum ProResSessionMarker {
    private static let lock = NSLock()
    private static var holders = 0

    static var url: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory() + "/Library/Application Support")
        let app = Bundle.main.bundleIdentifier ?? "OpenDisplay"
        return base.appendingPathComponent(app, isDirectory: true)
            .appendingPathComponent("prores-session-active")
    }

    /// One claim per live ProRes encoder; the file exists while any is held.
    /// Throws if the file cannot be made durable: no marker, no encoder.
    final class Claim {
        private var released = false
        fileprivate init() {}
        /// Idempotent. Call after the encoder session is invalidated.
        func release() {
            lock.lock(); defer { lock.unlock() }
            guard !released else { return }
            released = true
            holders = max(0, holders - 1)
            if holders == 0 { try? FileManager.default.removeItem(at: url) }
        }
    }

    static func claim() throws -> Claim {
        lock.lock(); defer { lock.unlock() }
        if holders == 0 { try writeDurably() }
        holders += 1
        return Claim()
    }

    private static func writeDurably() throws {
        let file = url
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(),
                                                withIntermediateDirectories: true)
        let fd = open(file.path, O_WRONLY | O_CREAT | O_TRUNC, 0o600)
        guard fd >= 0 else { throw posixError("open") }
        defer { close(fd) }
        let body = Array("\(Date().timeIntervalSince1970) pid \(getpid())\n".utf8)
        guard write(fd, body, body.count) == body.count else { throw posixError("write") }
        // F_FULLFSYNC asks the drive to empty its cache too; plain fsync
        // does not on macOS.
        guard fcntl(fd, F_FULLFSYNC) != -1 else { throw posixError("F_FULLFSYNC") }
        // And the directory entry, so the file itself survives a power cut.
        let dir = open(file.deletingLastPathComponent().path, O_RDONLY)
        if dir >= 0 { _ = fcntl(dir, F_FULLFSYNC); close(dir) }
    }

    private static func posixError(_ what: String) -> ProResEncoder.SetupError {
        ProResEncoder.SetupError(description: "crash-guard marker \(what) failed: \(String(cString: strerror(errno)))")
    }

    /// At launch, before any session: true when the last ProRes session left
    /// its marker behind. The marker is deleted either way.
    static func recoverAtLaunch() -> Bool {
        let existed = FileManager.default.fileExists(atPath: url.path)
        if existed { try? FileManager.default.removeItem(at: url) }
        return existed
    }

    /// At app termination: every session ends with the process.
    static func clear() {
        lock.lock(); defer { lock.unlock() }
        holders = 0
        try? FileManager.default.removeItem(at: url)
    }
}

final class ProResEncoder {
    enum Mode: String {
        case hw
        #if DEBUG
        case sw
        #endif
    }

    struct Frame {
        let data: Data
        let submittedAt: Date
        let emittedAt: Date
    }

    enum EncodeError: Error, CustomStringConvertible {
        case rejected(OSStatus)
        case unreadable
        /// The software proof failed after the first output (debug `sw` only).
        case proofFailed(String)

        var description: String {
            switch self {
            case .rejected(let status): return "VideoToolbox rejected the frame (OSStatus \(status))"
            case .unreadable: return "no data in the encoded sample"
            case .proofFailed(let why): return why
            }
        }
    }

    enum Submission {
        case submitted
        case busy
        case invalidated
        case failed(OSStatus)
    }

    struct SetupError: Error, CustomStringConvertible {
        let description: String
    }

    typealias Completion = (Result<Frame, EncodeError>) -> Void

    let mode: Mode
    let profile: ProResStream.Profile
    let width: Int
    let height: Int
    let maxInFlight: Int

    private let outputQueue: DispatchQueue
    private let session: VTCompressionSession
    private let marker: ProResSessionMarker.Claim
    private let lock = NSLock()
    private var invalidated = false
    private var inFlightCount = 0
    private var firstOutputSeen = false
    #if DEBUG
    /// Every ProRes client that existed before this session, software mode
    /// only: the proof that "sw" never touched AppleProResHW.
    private let baseline: [UInt64: String]?
    #endif

    // Per stats window (reset on every line).
    private var encodeMs: [Double] = []
    private var sizes: [Int] = []
    private var oversizeDropped = 0
    private var busyDropped = 0
    private var errors = 0
    private var statsTimer: DispatchSourceTimer?

    var inFlight: Int {
        lock.lock(); defer { lock.unlock() }
        return inFlightCount
    }

    init(mode: Mode, profile: ProResStream.Profile, width: Int, height: Int,
         maxInFlight: Int, outputQueue: DispatchQueue) throws {
        self.mode = mode
        self.profile = profile
        self.width = width
        self.height = height
        self.maxInFlight = maxInFlight
        self.outputQueue = outputQueue

        // Durable before the engine is touched (the AppleAVE2 panics today
        // came from the HEVC engine; this guards the ProRes one the same way).
        let claim = try ProResSessionMarker.claim()
        marker = claim

        #if DEBUG
        // Before the session exists, or a client it opens would be in the
        // baseline and the check could never fire.
        if mode == .sw {
            guard let clients = Self.mediaEngineClients() else {
                claim.release()
                throw SetupError(description: "cannot query IOKit for media-engine clients")
            }
            baseline = clients
        } else {
            baseline = nil
        }
        let encoderID = mode == .hw ? profile.hardwareEncoderID : profile.softwareEncoderID
        let hardware = mode == .hw
        #else
        let encoderID = profile.hardwareEncoderID
        let hardware = true
        #endif

        let codec: CMVideoCodecType
        switch profile.name {
        case "proxy": codec = kCMVideoCodecType_AppleProRes422Proxy
        case "422": codec = kCMVideoCodecType_AppleProRes422
        default: codec = kCMVideoCodecType_AppleProRes422LT
        }
        let spec: [CFString: Any] = [
            kVTVideoEncoderSpecification_EncoderID: encoderID,
            kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: hardware,
        ]
        // The capture's own format, so no conversion happens before the encoder.
        let sourceAttributes: [CFString: Any] = [
            kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        ]
        var created: VTCompressionSession?
        let status = VTCompressionSessionCreate(
            allocator: nil, width: Int32(width), height: Int32(height), codecType: codec,
            encoderSpecification: spec as CFDictionary,
            imageBufferAttributes: sourceAttributes as CFDictionary,
            compressedDataAllocator: nil, outputCallback: nil, refcon: nil,
            compressionSessionOut: &created)
        guard status == noErr, let created else {
            claim.release()   // no session exists to run `invalidate` for us
            throw SetupError(description: "VTCompressionSessionCreate failed (OSStatus \(status))")
        }
        session = created

        // Intra-only: the software encoder answers -12900 for reordering.
        for (key, value) in [(kVTCompressionPropertyKey_RealTime, kCFBooleanTrue),
                             (kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse)] {
            let result = VTSessionSetProperty(created, key: key, value: value)
            if result != noErr && result != kVTPropertyNotSupportedErr {
                VTCompressionSessionInvalidate(created)
                throw SetupError(description: "setting \(key) failed (OSStatus \(result))")
            }
        }
        let prepared = VTCompressionSessionPrepareToEncodeFrames(created)
        guard prepared == noErr else {
            VTCompressionSessionInvalidate(created)
            throw SetupError(description: "PrepareToEncodeFrames failed (OSStatus \(prepared))")
        }

        if hardware {
            guard Self.readBool(created, kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder) == true else {
                VTCompressionSessionInvalidate(created)
                throw SetupError(description: "hardware requested but not in use")
            }
        }
        #if DEBUG
        if !hardware, let why = proResClientProblem(when: "after prepare") {
            VTCompressionSessionInvalidate(created)
            throw SetupError(description: why)
        }
        #endif
        startStats()
    }

    deinit { invalidate() }

    func encode(_ pixelBuffer: CVPixelBuffer, pts: CMTime, completion: @escaping Completion) -> Submission {
        lock.lock()
        if invalidated { lock.unlock(); return .invalidated }
        if inFlightCount >= maxInFlight { lock.unlock(); return .busy }
        inFlightCount += 1
        lock.unlock()

        let submittedAt = Date()
        let status = VTCompressionSessionEncodeFrame(
            session, imageBuffer: pixelBuffer, presentationTimeStamp: pts,
            duration: .invalid, frameProperties: nil, infoFlagsOut: nil
        ) { [weak self] status, _, sampleBuffer in
            // A VideoToolbox thread (or inline, before the submit returns).
            self?.output(status: status, sampleBuffer: sampleBuffer,
                         submittedAt: submittedAt, completion: completion)
        }
        guard status == noErr else {
            // VideoToolbox does not call the handler for a refused frame.
            lock.lock()
            inFlightCount -= 1
            errors += 1
            lock.unlock()
            return .failed(status)
        }
        return .submitted
    }

    /// MacSender skipped a capture because all slots were taken.
    func noteBusyDrop() {
        lock.lock(); busyDropped += 1; lock.unlock()
    }

    /// MacSender dropped a frame for being over `ProResStream.maxFrameBytes`.
    /// Returns how many in a row, so the caller can give up on ProRes rather
    /// than freeze the picture on content that is too busy for the cable.
    @discardableResult
    func noteOversizeDrop() -> Int {
        lock.lock(); defer { lock.unlock() }
        oversizeDropped += 1
        oversizeInARow += 1
        return oversizeInARow
    }

    /// MacSender sent a frame: the oversize run, if any, is over.
    func noteSent() {
        lock.lock(); oversizeInARow = 0; lock.unlock()
    }
    private var oversizeInARow = 0

    func invalidate() {
        lock.lock()
        guard !invalidated else { lock.unlock(); return }
        invalidated = true
        let timer = statsTimer
        statsTimer = nil
        lock.unlock()
        timer?.cancel()
        VTCompressionSessionInvalidate(session)
        marker.release()
    }

    // MARK: - Output

    private func output(status: OSStatus, sampleBuffer: CMSampleBuffer?, submittedAt: Date,
                        completion: @escaping Completion) {
        let emittedAt = Date()
        var result: Result<Frame, EncodeError>
        if status != noErr || sampleBuffer == nil {
            result = .failure(.rejected(status))
        } else if let data = Self.bytes(of: sampleBuffer!) {
            result = .success(Frame(data: data, submittedAt: submittedAt, emittedAt: emittedAt))
        } else {
            result = .failure(.unreadable)
        }

        lock.lock()
        let first = !firstOutputSeen
        if case .success = result { firstOutputSeen = true }
        lock.unlock()
        #if DEBUG
        // The first frame is the moment a software encoder would open the
        // engine's client, if it were going to.
        if first, case .success = result, mode == .sw,
           let why = proResClientProblem(when: "after the first output") {
            result = .failure(.proofFailed(why))
        }
        #else
        _ = first
        #endif

        lock.lock()
        switch result {
        case .success(let frame):
            encodeMs.append(frame.emittedAt.timeIntervalSince(frame.submittedAt) * 1000)
            sizes.append(frame.data.count)
        case .failure:
            errors += 1
        }
        lock.unlock()

        // In flight until `outputQueue` has the frame, like the HEVC encoder.
        outputQueue.async { [weak self] in
            guard let self else { return }
            self.lock.lock()
            let dead = self.invalidated
            self.inFlightCount -= 1
            self.lock.unlock()
            if !dead { completion(result) }
        }
    }

    private static func bytes(of sample: CMSampleBuffer) -> Data? {
        guard let block = CMSampleBufferGetDataBuffer(sample) else { return nil }
        let length = CMBlockBufferGetDataLength(block)
        guard length > 0 else { return nil }
        var data = Data(count: length)
        let copied = data.withUnsafeMutableBytes { raw -> OSStatus in
            guard let base = raw.baseAddress else { return -1 }
            return CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: length, destination: base)
        }
        return copied == noErr ? data : nil
    }

    // MARK: - Stats

    private func startStats() {
        let timer = DispatchSource.makeTimerSource(queue: DispatchQueue(label: "prores.stats"))
        timer.schedule(deadline: .now() + 5, repeating: 5)
        timer.setEventHandler { [weak self] in self?.logStats() }
        lock.lock(); statsTimer = timer; lock.unlock()
        timer.resume()
    }

    private func logStats() {
        lock.lock()
        let times = encodeMs.sorted(), sizeList = sizes
        let oversize = oversizeDropped, busy = busyDropped, errs = errors
        encodeMs.removeAll(keepingCapacity: true)
        sizes.removeAll(keepingCapacity: true)
        oversizeDropped = 0; busyDropped = 0; errors = 0
        lock.unlock()
        guard !times.isEmpty || oversize + busy + errs > 0 else { return }
        func percentile(_ p: Double) -> Double {
            times.isEmpty ? 0 : times[min(times.count - 1, Int(Double(times.count) * p))]
        }
        let mean = sizeList.isEmpty ? 0 : sizeList.reduce(0, +) / sizeList.count / 1024
        let largest = (sizeList.max() ?? 0) / 1024
        Log.info("prores: \(mode.rawValue) \(profile.name) frames \(times.count), encode p50 \(String(format: "%.1f", percentile(0.5))) p95 \(String(format: "%.1f", percentile(0.95))) ms, size mean \(mean) max \(largest) KB, oversize dropped \(oversize), busy dropped \(busy), errors \(errs)")
    }

    #if DEBUG
    // MARK: - IOKit proof (same check as tools/hz120/prores-bench.swift)

    /// A reason string if the software encoder opened a ProRes-engine client.
    /// The client belongs to VTEncoderXPCService, not this app, so this looks
    /// for any AppleProResHW client that was not there at the baseline. The
    /// HEVC encoder's AppleAVE2Driver clients are expected and ignored.
    private func proResClientProblem(when: String) -> String? {
        guard let baseline else { return nil }
        guard let now = Self.mediaEngineClients() else {
            return "cannot query IOKit for media-engine clients \(when)"
        }
        let new = now.filter { baseline[$0.key] == nil && $0.value.hasPrefix("AppleProResHW") }.map(\.value)
        guard new.isEmpty else {
            return "software requested but a ProRes-engine client appeared \(when) (\(new.joined(separator: "; ")))"
        }
        return nil
    }

    private static func mediaEngineClients() -> [UInt64: String]? {
        var found: [UInt64: String] = [:]
        for driver in ["AppleProResHW", "AppleAVE2Driver"] {
            var services: io_iterator_t = 0
            guard IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching(driver), &services) == KERN_SUCCESS else { return nil }
            defer { IOObjectRelease(services) }
            var service = IOIteratorNext(services)
            while service != 0 {
                var children: io_iterator_t = 0
                if IORegistryEntryGetChildIterator(service, kIOServicePlane, &children) == KERN_SUCCESS {
                    var child = IOIteratorNext(children)
                    while child != 0 {
                        var entryID: UInt64 = 0
                        IORegistryEntryGetRegistryEntryID(child, &entryID)
                        let creator = IORegistryEntryCreateCFProperty(child, "IOUserClientCreator" as CFString,
                                                                      kCFAllocatorDefault, 0)?.takeRetainedValue() as? String
                        found[entryID] = "\(driver): \(creator ?? "unknown creator")"
                        IOObjectRelease(child)
                        child = IOIteratorNext(children)
                    }
                    IOObjectRelease(children)
                }
                IOObjectRelease(service)
                service = IOIteratorNext(services)
            }
        }
        return found
    }

    #endif

    private static func readBool(_ session: VTSession, _ key: CFString) -> Bool? {
        var value: CFTypeRef?
        let status = withUnsafeMutablePointer(to: &value) {
            VTSessionCopyProperty(session, key: key, allocator: nil, valueOut: UnsafeMutableRawPointer($0))
        }
        guard status == noErr, let value, CFGetTypeID(value) == CFBooleanGetTypeID() else { return nil }
        return CFBooleanGetValue((value as! CFBoolean))
    }
}
