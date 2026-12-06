import Foundation

/// Mac side of the USB link test (Shared/LinkTest.swift, `-linkTest YES`).
/// Sends filler frames, no video and no encoder, and times what the cable
/// does with them. For each size in `LinkTest.sizes`: a paced phase (the
/// 120/s a stream needs) and a burst phase (the ceiling).
///
/// Everything here runs on the runner's own serial queue. The connection is
/// reached through `send`, which MacSender implements on its own `queue`, so
/// ordering against any other send stays the same as for video.
///
/// With `-linkTestFrames <dir>` it sends real pre-encoded frames instead (read
/// from disk; nothing is encoded here): per profile, a paced phase only, and
/// the iPad reports how long it took to decode each.
final class LinkTestRunner {
    /// Hands one payload to the live connection (4-byte length framing added
    /// by the owner); calls back with `.contentProcessed`'s error, or an error
    /// at once if there is no ready connection.
    typealias Send = (Data, @escaping (Error?) -> Void) -> Void

    /// An unanswered frame is given up on after this long.
    private static let ackTimeoutMs = 5_000.0

    private struct Record {
        let sendMs: Double
        var processedMs: Double?
        var ackMs: Double?
        var rcvMs: Double?
        var frameBytes = 0
        var dec: Double?
        var decNative: Double?
        var decErr: Int?
        var lost = false
        var resolved: Bool { ackMs != nil || lost }
    }

    private enum Kind { case paced, burst }

    private let q = DispatchQueue(label: "linktest.runner")
    private let send: Send
    private var running = false
    private var timer: DispatchSourceTimer?

    private var records: [Int: Record] = [:]
    private var nextSeq = 0

    // Current phase.
    private var kind: Kind = .paced
    private var size = 0
    private var sizeIndex = 0
    private var phaseSeqs: [Int] = []
    private var skipped = 0
    private var outstanding = 0
    private var backlogMax = 0
    private var firstSendMs = 0.0
    private var lastAckMs = 0.0
    private var ticks = 0

    // Real-frame mode: the profiles with their frame files loaded, and where
    // the current one is.
    private var real: [(profile: LinkTest.FrameSet.Profile, frames: [Data])]?
    private var profileIndex = 0

    init(send: @escaping Send) { self.send = send }

    /// Starts the whole test after `delay` seconds. Once per runner.
    func start(after delay: TimeInterval) {
        q.asyncAfter(deadline: .now() + delay) {
            guard !self.running else { return }
            if let dir = UserDefaults.standard.string(forKey: LinkTest.framesDirKey) {
                self.startReal(dir: dir)
                return
            }
            self.running = true
            Log.info("link test: starting, sizes \(LinkTest.sizes.map { $0 / 1000 }) KB, paced \(LinkTest.pacedFrames) frames at \(Int(LinkTest.pacedRate))/s, burst \(LinkTest.burstFrames) frames (backlog cap \(LinkTest.maxBacklog))")
            self.sizeIndex = 0
            self.beginPhase(.paced)
        }
    }

    /// Loads `frames.json` and the frame files, then runs the real-frame phases.
    private func startReal(dir: String) {
        let url = URL(fileURLWithPath: dir, isDirectory: true).standardizedFileURL
        let hint = "check the path, and that this app may read it (it is not App Sandboxed, but a folder under ~/Documents or ~/Desktop can be blocked by macOS file access privacy: grant it, or copy the frames to /tmp)"
        let set: LinkTest.FrameSet
        do {
            let manifest = try Data(contentsOf: url.appendingPathComponent("frames.json"))
            set = try JSONDecoder().decode(LinkTest.FrameSet.self, from: manifest)
        } catch {
            Log.info("link test: aborted (cannot read \(url.path)/frames.json: \(error.localizedDescription); \(hint))")
            return
        }
        var loaded: [(profile: LinkTest.FrameSet.Profile, frames: [Data])] = []
        for profile in set.profiles {
            var frames: [Data] = []
            for name in profile.files {
                do {
                    frames.append(try Data(contentsOf: url.appendingPathComponent(name)))
                } catch {
                    Log.info("link test: aborted (cannot read \(name) of profile \(profile.name): \(error.localizedDescription); \(hint))")
                    return
                }
            }
            guard !frames.isEmpty else {
                Log.info("link test: aborted (profile \(profile.name) lists no frames)")
                return
            }
            loaded.append((profile, frames))
        }
        guard !loaded.isEmpty else {
            Log.info("link test: aborted (\(url.path)/frames.json lists no profiles)")
            return
        }
        real = loaded
        running = true
        let summary = loaded.map { "\($0.profile.name) \($0.frames.count) frames" }.joined(separator: ", ")
        Log.info("link test: starting real frames from \(url.path): \(summary); \(LinkTest.realFramesPerProfile) per profile, paced \(Int(LinkTest.pacedRate))/s (backlog cap \(LinkTest.maxBacklog))")
        profileIndex = 0
        beginPhase(.paced)
    }

    /// The iPad's answer for `seq`; `rcv` is its arrival time in the Mac's clock.
    /// `dec`, `decNative`, `decErr`: its decode report (real frames only).
    func noteAck(seq: Int, rcv: Double?, dec: Double? = nil, decNative: Double? = nil, decErr: Int? = nil) {
        let arrival = Self.nowMs()
        q.async {
            guard self.running, var rec = self.records[seq], !rec.resolved else { return }
            rec.ackMs = arrival
            rec.rcvMs = rcv
            rec.dec = dec
            rec.decNative = decNative
            rec.decErr = decErr
            self.records[seq] = rec
            self.outstanding -= 1
            self.lastAckMs = arrival
            if self.kind == .burst { self.pumpBurst() }
        }
    }

    /// The connection went away mid-test.
    func abort(_ reason: String) {
        q.async { self.abortOnQueue(reason) }
    }

    // MARK: - Phases

    private static func nowMs() -> Double { Date().timeIntervalSince1970 * 1000 }

    private func beginPhase(_ kind: Kind) {
        self.kind = kind
        size = real == nil ? LinkTest.sizes[sizeIndex] : 0
        phaseSeqs = []
        skipped = 0
        outstanding = 0
        backlogMax = 0
        ticks = 0
        firstSendMs = 0
        lastAckMs = 0
        let t = DispatchSource.makeTimerSource(queue: q)
        let interval: DispatchTimeInterval = kind == .paced
            ? .nanoseconds(Int(1_000_000_000 / LinkTest.pacedRate))
            : .milliseconds(10)
        t.schedule(deadline: .now(), repeating: interval, leeway: .microseconds(200))
        t.setEventHandler { [weak self] in self?.tick() }
        timer = t
        t.resume()
    }

    private func tick() {
        guard running else { return }
        expireLostFrames()
        switch kind {
        case .paced:
            if ticks < (real == nil ? LinkTest.pacedFrames : LinkTest.realFramesPerProfile) {
                ticks += 1
                if outstanding >= LinkTest.maxBacklog {
                    skipped += 1
                } else {
                    sendOne()
                }
            } else if outstanding == 0 {
                finishPhase()
            }
        case .burst:
            pumpBurst()
        }
    }

    private func pumpBurst() {
        guard running, kind == .burst, timer != nil else { return }
        while phaseSeqs.count < LinkTest.burstFrames, outstanding < LinkTest.maxBacklog {
            sendOne()
        }
        if phaseSeqs.count >= LinkTest.burstFrames, outstanding == 0 { finishPhase() }
    }

    private func sendOne() {
        let seq = nextSeq
        nextSeq += 1
        let sendMs = Self.nowMs()
        if phaseSeqs.isEmpty { firstSendMs = sendMs }
        records[seq] = Record(sendMs: sendMs)
        phaseSeqs.append(seq)
        outstanding += 1
        backlogMax = max(backlogMax, outstanding)
        let payload: Data
        if let real {
            let (profile, frames) = real[profileIndex]
            let frame = frames[(phaseSeqs.count - 1) % frames.count]
            records[seq]?.frameBytes = frame.count
            payload = LinkTest.makePayload(seq: seq, sendMs: sendMs, frame: frame,
                                           codec: profile.codec, width: profile.width, height: profile.height)
        } else {
            payload = LinkTest.makePayload(seq: seq, size: size, sendMs: sendMs)
        }
        send(payload) { [weak self] error in
            guard let self else { return }
            self.q.async {
                if let error {
                    self.abortOnQueue("send failed: \(error.localizedDescription)")
                } else {
                    self.records[seq]?.processedMs = Self.nowMs()
                }
            }
        }
    }

    private func expireLostFrames() {
        let now = Self.nowMs()
        for seq in phaseSeqs {
            guard var rec = records[seq], !rec.resolved, now - rec.sendMs > Self.ackTimeoutMs else { continue }
            rec.lost = true
            records[seq] = rec
            outstanding -= 1
            Log.info("link test: seq \(seq) (\(real == nil ? "\(size / 1000) KB" : real![profileIndex].profile.name)) lost, no ack in \(Int(Self.ackTimeoutMs / 1000)) s")
        }
    }

    private func finishPhase() {
        timer?.cancel()
        timer = nil
        if real != nil { finishRealProfile(); return }
        let recs = phaseSeqs.compactMap { records[$0] }
        let acked = recs.filter { $0.ackMs != nil }
        let lost = recs.count - acked.count
        let kb = size / 1000
        let roundTrips = acked.compactMap { rec in rec.ackMs.map { $0 - rec.sendMs } }.sorted()
        switch kind {
        case .paced:
            let oneWay = acked.compactMap { rec in rec.rcvMs.map { $0 - rec.sendMs } }.sorted()
            Log.info("link test: \(kb) KB paced \(Int(LinkTest.pacedRate))/s: sent \(recs.count) skipped \(skipped) acked \(acked.count), send→ack p50 \(Self.fmt(Self.pct(roundTrips, 0.5))) p95 \(Self.fmt(Self.pct(roundTrips, 0.95))) max \(Self.fmt(roundTrips.last)) ms, one-way p50 \(Self.fmt(Self.pct(oneWay, 0.5))) ms (approx), backlog max \(backlogMax)")
            // How long the socket took to take each frame (kernel + USB queue).
            let toSocket = recs.compactMap { rec in rec.processedMs.map { $0 - rec.sendMs } }.sorted()
            Log.info("link test: \(kb) KB paced send→processed p50 \(Self.fmt(Self.pct(toSocket, 0.5))) p95 \(Self.fmt(Self.pct(toSocket, 0.95))) max \(Self.fmt(toSocket.last)) ms")
        case .burst:
            let elapsed = max(1, lastAckMs - firstSendMs)
            let mbPerSec = Double(acked.count * size) / 1_000_000 / (elapsed / 1000)
            Log.info("link test: \(kb) KB burst: \(acked.count) frames in \(Int(elapsed.rounded())) ms = \(String(format: "%.1f", mbPerSec)) MB/s (\(String(format: "%.0f", mbPerSec * 8)) Mbps), send→ack p50 \(Self.fmt(Self.pct(roundTrips, 0.5))) ms")
        }
        if lost > 0 { Log.info("link test: \(kb) KB \(kind == .paced ? "paced" : "burst"): \(lost) lost") }
        // Finished frames are not needed again (a late ack finds no record).
        for seq in phaseSeqs { records[seq] = nil }
        q.asyncAfter(deadline: .now() + 1) { [self] in
            guard running else { return }
            if kind == .paced {
                beginPhase(.burst)
            } else if sizeIndex + 1 < LinkTest.sizes.count {
                sizeIndex += 1
                beginPhase(.paced)
            } else {
                running = false
                Log.info("link test: done")
            }
        }
    }

    private func finishRealProfile() {
        guard let real else { return }
        let profile = real[profileIndex].profile
        let recs = phaseSeqs.compactMap { records[$0] }
        let acked = recs.filter { $0.ackMs != nil }
        let sizes = recs.map { Double($0.frameBytes) / 1000 }
        let meanKB = sizes.isEmpty ? 0 : sizes.reduce(0, +) / Double(sizes.count)
        let roundTrips = acked.compactMap { rec in rec.ackMs.map { $0 - rec.sendMs } }.sorted()
        let dec = acked.compactMap { $0.dec }.sorted()
        let native = acked.compactMap { $0.decNative }.sorted()
        let errors = acked.filter { $0.decErr != nil }.count
        Log.info("link test: prores \(profile.name) (\(profile.codec)) mean \(String(format: "%.0f", meanKB)) KB max \(String(format: "%.0f", sizes.max() ?? 0)) KB paced \(Int(LinkTest.pacedRate))/s: sent \(recs.count) skipped \(skipped) acked \(acked.count), send→ack p50 \(Self.fmt(Self.pct(roundTrips, 0.5))) p95 \(Self.fmt(Self.pct(roundTrips, 0.95))) max \(Self.fmt(roundTrips.last)) ms; iPad decode→420v p50 \(Self.fmt(Self.pct(dec, 0.5))) p95 \(Self.fmt(Self.pct(dec, 0.95))) ms, native p50 \(Self.fmt(Self.pct(native, 0.5))) p95 \(Self.fmt(Self.pct(native, 0.95))) ms; decode errors \(errors)")
        let lost = recs.count - acked.count
        if lost > 0 { Log.info("link test: prores \(profile.name): \(lost) lost") }
        if let code = acked.compactMap({ $0.decErr }).first { Log.info("link test: prores \(profile.name): first decode error OSStatus \(code)") }
        for seq in phaseSeqs { records[seq] = nil }
        q.asyncAfter(deadline: .now() + 1) { [self] in
            guard running else { return }
            if profileIndex + 1 < real.count {
                profileIndex += 1
                beginPhase(.paced)
            } else {
                running = false
                Log.info("link test: done")
            }
        }
    }

    private func abortOnQueue(_ reason: String) {
        guard running else { return }
        running = false
        timer?.cancel()
        timer = nil
        Log.info("link test: aborted (\(reason))")
    }

    // MARK: - Formatting

    private static func pct(_ sorted: [Double], _ p: Double) -> Double? {
        guard !sorted.isEmpty else { return nil }
        return sorted[Int((Double(sorted.count - 1) * p).rounded())]
    }

    private static func fmt(_ v: Double?) -> String {
        v.map { String(format: "%.1f", $0) } ?? "n/a"
    }
}
