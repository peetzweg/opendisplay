// Mac sound on the iPad (Shared/MediaControls.swift has the wire contract).
//
// The receiver listens on its own TCP port (main + 2) for the sender's audio
// connection, deframes it, and plays it through AVAudioEngine with a small
// jitter buffer. iOS only: the Mac receiver gets an inert stub with the same
// interface, so StreamReceiver (compiled into both) needs no #if around the calls.
//
//   TCP :9002 -> deframe -> AudioBlockHeader + s16le -> ring (float) -> AVAudioSourceNode
//
// Threading: everything but the render callback runs on `audioQueue`. The
// render callback shares only the ring with it, under an unfair lock that the
// render side only ever *tries* to take: if the producer holds it, that
// callback plays silence instead of waiting.

import Foundation

#if os(iOS)
import Network
import AVFoundation
import os

/// Interleaved stereo float ring buffer plus the jitter-buffer policy.
private final class AudioRing {
    static let channels = MediaControls.channels
    private static let rate = MediaControls.sampleRate
    private let capacity = 48_000   // 1 s: far above maxFrames + one block
    /// Largest block `append` takes (it converts into `scratch` first).
    static let maxBlockFrames = 2400

    /// The jitter buffer's window. On the cable 40...80 ms; on Wi-Fi, whose
    /// bursts outlasted 40 ms (2026-12-03: ~20 underruns and trims per 5 s
    /// while the video's e2e95 spiked to 0.4-0.6 s), twice that.
    private var targetFrames = MediaControls.targetQueuedMs * rate / 1000
    private var maxFrames = MediaControls.maxQueuedMs * rate / 1000

    private let lock: UnsafeMutablePointer<os_unfair_lock>
    private let samples: UnsafeMutablePointer<Float>
    /// Producer-only (the audio queue): a block is converted here outside
    /// the lock, so the render thread's critical section is a plain copy.
    private let scratch: UnsafeMutablePointer<Float>
    private var readIndex = 0
    private var queued = 0          // frames
    // Output starts only once `targetFrames` are queued, again after every underrun.
    private var started = false
    private var underruns = 0
    private var trims = 0

    init() {
        lock = .allocate(capacity: 1)
        lock.initialize(to: os_unfair_lock())
        samples = .allocate(capacity: capacity * Self.channels)
        samples.initialize(repeating: 0, count: capacity * Self.channels)
        scratch = .allocate(capacity: Self.maxBlockFrames * Self.channels)
        scratch.initialize(repeating: 0, count: Self.maxBlockFrames * Self.channels)
    }

    deinit {
        samples.deallocate()
        scratch.deallocate()
        lock.deallocate()
    }

    /// Wi-Fi gets a deeper buffer than the cable (see `targetFrames`).
    func setProfile(wifi: Bool) {
        let factor = wifi ? 2 : 1
        os_unfair_lock_lock(lock); defer { os_unfair_lock_unlock(lock) }
        targetFrames = factor * MediaControls.targetQueuedMs * Self.rate / 1000
        maxFrames = factor * MediaControls.maxQueuedMs * Self.rate / 1000
    }

    func reset(clearCounters: Bool) {
        os_unfair_lock_lock(lock); defer { os_unfair_lock_unlock(lock) }
        readIndex = 0; queued = 0; started = false
        if clearCounters { underruns = 0; trims = 0 }
    }

    /// Queued ms, underruns, trims.
    func snapshot() -> (queuedMs: Int, underruns: Int, trims: Int) {
        os_unfair_lock_lock(lock); defer { os_unfair_lock_unlock(lock) }
        return (queued * 1000 / Self.rate, underruns, trims)
    }

    /// Appends `frames` of interleaved s16le stereo, converting to float.
    /// Over `maxFrames` queued, the oldest audio is dropped down to
    /// `targetFrames` (never a full flush), so latency can't creep.
    func append(_ raw: UnsafeRawBufferPointer, frames: Int) {
        let frames = min(frames, Self.maxBlockFrames)
        let count = frames * Self.channels
        // Convert before taking the lock: the render thread used to find it
        // held during this loop and play a slice of silence (an audible,
        // uncounted click every few seconds, 2026-12-03).
        for i in 0..<count {
            let s = Int16(littleEndian: raw.loadUnaligned(fromByteOffset: i * 2, as: Int16.self))
            scratch[i] = Float(s) / 32768
        }
        os_unfair_lock_lock(lock); defer { os_unfair_lock_unlock(lock) }
        if queued + frames > maxFrames {
            let drop = min(queued, queued + frames - targetFrames)
            if drop > 0 {
                readIndex = (readIndex + drop) % capacity
                queued -= drop
                trims += 1
            }
        }
        // Copy in at most two runs (the ring may wrap once).
        let write = (readIndex + queued) % capacity
        let first = min(frames, capacity - write)
        (samples + write * Self.channels).update(from: scratch, count: first * Self.channels)
        if first < frames {
            samples.update(from: scratch + first * Self.channels, count: (frames - first) * Self.channels)
        }
        queued += frames
    }

    /// Audio render callback: never allocates; waits only for a short copy
    /// under the ring's lock.
    func render(frames: Int, into abl: UnsafeMutablePointer<AudioBufferList>) -> OSStatus {
        let list = UnsafeMutableAudioBufferListPointer(abl)
        guard list.count >= 2,
              let left = list[0].mData?.assumingMemoryBound(to: Float.self),
              let right = list[1].mData?.assumingMemoryBound(to: Float.self) else {
            for buffer in list { if let data = buffer.mData { memset(data, 0, Int(buffer.mDataByteSize)) } }
            return noErr
        }
        var filled = 0
        // A blocking lock, not trylock: every critical section on it is a
        // short copy, so the wait is microseconds, and os_unfair_lock donates
        // priority to the holder. trylock turned each collision into silence.
        os_unfair_lock_lock(lock)
        do {
            if !started, queued >= targetFrames { started = true }
            if started {
                filled = min(queued, frames)
                var read = readIndex
                for i in 0..<filled {
                    left[i] = samples[read * Self.channels]
                    right[i] = samples[read * Self.channels + 1]
                    read += 1
                    if read == capacity { read = 0 }
                }
                readIndex = read
                queued -= filled
                if filled < frames { underruns += 1; started = false }
            }
            os_unfair_lock_unlock(lock)
        }
        if filled < frames {
            memset(left + filled, 0, (frames - filled) * MemoryLayout<Float>.size)
            memset(right + filled, 0, (frames - filled) * MemoryLayout<Float>.size)
        }
        return noErr
    }
}

final class AudioPlayback {
    /// Called on the audio queue when the port offer appears or is withdrawn;
    /// the receiver re-sends hello.
    var onAvailabilityChange: (() -> Void)?

    private let audioQueue = DispatchQueue(label: "receiver.audio")
    private let ring = AudioRing()

    // Offer in hello: set once the listener is ready (read from other queues).
    private let offerLock = NSLock()
    private var offer: (port: UInt16, token: String)?
    /// `hello.audioPort` / `hello.audioToken`; nil until the listener is ready.
    var announcement: (port: UInt16, token: String)? {
        offerLock.lock(); defer { offerLock.unlock() }
        return offer
    }
    private func setOffer(_ value: (port: UInt16, token: String)?) {
        offerLock.lock(); offer = value; offerLock.unlock()
    }

    // Audio-queue state.
    private final class Peer {
        let conn: NWConnection
        var buffer = Data()
        var authed = false
        var closed = false
        init(_ conn: NWConnection) { self.conn = conn }
    }
    private var listener: NWListener?
    private var listenerPort: UInt16 = 0
    private var token = ""
    private var candidates: [Peer] = []
    private var current: Peer?
    private var lastSequence: UInt32?
    private var blocks = 0
    private var gaps = 0
    private var loggedFirstBlock = false
    private var paused = false
    private var lastBlockAt: UInt64 = 0
    private var idleTimer: DispatchSourceTimer?
    private var sessionActive = false
    private var engine: AVAudioEngine?
    private var configObserver: NSObjectProtocol?
    private var interruptionObserver: NSObjectProtocol?
    private var lastOutputFailure: UInt64 = 0

    private static let maxFrameBytes = 1 << 16
    private static let maxBlockFrames = 2400
    private static let idleNanos: UInt64 = 2_000_000_000

    // MARK: Lifecycle

    /// Starts listening on `port` (idempotent for the same port; a new
    /// start makes a fresh token).
    func start(port: UInt16) {
        audioQueue.async {
            if self.listener != nil, self.listenerPort == port { return }
            self.stopOnQueue(reason: "restart")
            self.listenerPort = port
            self.token = Self.makeToken()
            let tcp = NWProtocolTCP.Options()
            tcp.noDelay = true
            let params = NWParameters(tls: nil, tcp: tcp)
            params.allowLocalEndpointReuse = true
            let nw: NWListener
            do {
                nw = try NWListener(using: params, on: NWEndpoint.Port(rawValue: port)!)
            } catch {
                Log.info("audio: listener failed on tcp :\(port): \(error) (no sound)")
                return
            }
            self.listener = nw
            let token = self.token
            nw.newConnectionHandler = { [weak self] conn in
                guard let self, self.listener === nw else { conn.cancel(); return }
                self.accept(conn)
            }
            nw.stateUpdateHandler = { [weak self] state in
                guard let self, self.listener === nw else { return }
                switch state {
                case .ready:
                    Log.info("audio: listener ready on tcp :\(port)")
                    self.setOffer((port, token))
                    self.onAvailabilityChange?()
                case .failed(let error):
                    Log.info("audio: listener failed: \(error) (no sound)")
                    self.stopOnQueue(reason: "listener failed")
                    self.onAvailabilityChange?()
                default: break
                }
            }
            nw.start(queue: self.audioQueue)
            let timer = DispatchSource.makeTimerSource(queue: self.audioQueue)
            timer.schedule(deadline: .now() + 0.5, repeating: 0.5)
            timer.setEventHandler { [weak self] in self?.idleCheck() }
            timer.resume()
            self.idleTimer = timer
        }
    }

    /// Stops the listener, the connection and the engine.
    func stop() {
        audioQueue.async { self.stopOnQueue(reason: "receiver stopped") }
    }

    /// The app left the foreground: stop output and drop incoming audio
    /// (the video stream is paused too); the connection stays.
    /// The main connection's transport: Wi-Fi gets a deeper jitter buffer.
    func setNetworkProfile(wifi: Bool) {
        ring.setProfile(wifi: wifi)
    }

    func setPaused(_ value: Bool) {
        audioQueue.async {
            guard value != self.paused else { return }
            self.paused = value
            if value { self.deactivateOutput(reason: "backgrounded") }
        }
    }

    /// Fields for the 5 s `stats` message; nil when no audio connection is live.
    func statsFields() -> [String: Any]? {
        audioQueue.sync {
            guard current != nil else { return nil }
            let r = ring.snapshot()
            return ["audioQ": r.queuedMs, "audioUnder": r.underruns, "audioTrim": r.trims,
                    "audioGaps": gaps, "audioBlocks": blocks]
        }
    }

    private func stopOnQueue(reason: String) {
        let hadListener = listener != nil
        listener?.cancel(); listener = nil
        idleTimer?.cancel(); idleTimer = nil
        setOffer(nil)
        for peer in candidates { drop(peer, reason) }
        if let current { drop(current, reason) }
        deactivateOutput(reason: reason)
        if hadListener { Log.info("audio: listener stopped (\(reason))") }
    }

    private static func makeToken() -> String {
        var generator = SystemRandomNumberGenerator()
        return (0..<16).map { _ in String(format: "%02x", UInt8.random(in: 0...255, using: &generator)) }.joined()
    }

    // MARK: Connections

    private func accept(_ conn: NWConnection) {
        let peer = Peer(conn)
        candidates.append(peer)
        conn.stateUpdateHandler = { [weak self, weak peer] state in
            guard let self, let peer else { return }
            switch state {
            case .failed(let error): self.drop(peer, "\(error)")
            case .cancelled: self.drop(peer, "cancelled")
            default: break
            }
        }
        conn.start(queue: audioQueue)
        receive(peer)
        // A stray connection that never says hello must not linger.
        audioQueue.asyncAfter(deadline: .now() + 5) { [weak self, weak peer] in
            guard let self, let peer, !peer.authed else { return }
            self.drop(peer, "no audioHello within 5 s")
        }
    }

    private func receive(_ peer: Peer) {
        peer.conn.receive(minimumIncompleteLength: 1, maximumLength: 1 << 16) { [weak self] data, _, complete, error in
            guard let self, !peer.closed else { return }
            if let data, !data.isEmpty {
                peer.buffer.append(data)
                self.deframe(peer)
                if peer.closed { return }
            }
            if let error { self.drop(peer, "\(error)"); return }
            if complete { self.drop(peer, "peer closed"); return }
            self.receive(peer)
        }
    }

    private func drop(_ peer: Peer, _ reason: String) {
        guard !peer.closed else { return }
        peer.closed = true
        peer.conn.cancel()
        candidates.removeAll { $0 === peer }
        if peer === current {
            current = nil
            Log.info("audio: closed (\(reason))")
        } else if peer.authed {
            // Replaced by a newer connection: already logged by the replacement.
        } else {
            Log.info("audio: rejected connection (\(reason))")
        }
    }

    // MARK: Framing

    private func deframe(_ peer: Peer) {
        while peer.buffer.count >= 4 {
            let s = peer.buffer.startIndex
            let length = Int(peer.buffer[s]) << 24 | Int(peer.buffer[s + 1]) << 16
                | Int(peer.buffer[s + 2]) << 8 | Int(peer.buffer[s + 3])
            guard length > 0, length <= Self.maxFrameBytes else {
                drop(peer, "bad frame length \(length)"); return
            }
            guard peer.buffer.count >= 4 + length else { return }
            let frame = peer.buffer.subdata(in: (s + 4)..<(s + 4 + length))
            peer.buffer.removeSubrange(s..<(s + 4 + length))
            if peer.authed { handleBlock(peer, frame) } else { handleHello(peer, frame) }
            if peer.closed { return }
        }
    }

    private func handleHello(_ peer: Peer, _ frame: Data) {
        guard let obj = try? JSONSerialization.jsonObject(with: frame) as? [String: Any],
              obj["type"] as? String == MediaControls.audioHelloType else {
            drop(peer, "first frame is not audioHello"); return
        }
        guard obj["token"] as? String == token, !token.isEmpty else { drop(peer, "token mismatch"); return }
        guard obj["rate"] as? Int == MediaControls.sampleRate,
              obj["channels"] as? Int == MediaControls.channels,
              obj["format"] as? String == MediaControls.sampleFormat else {
            drop(peer, "unexpected audio format"); return
        }
        // A newer valid connection replaces the old one.
        if let old = current { current = nil; drop(old, "replaced") }
        candidates.removeAll { $0 === peer }
        peer.authed = true
        current = peer
        ring.reset(clearCounters: true)
        lastSequence = nil; blocks = 0; gaps = 0; loggedFirstBlock = false
        Log.info("audio: connected")
    }

    private func handleBlock(_ peer: Peer, _ frame: Data) {
        guard let header = AudioBlockHeader(frame) else { drop(peer, "bad block header"); return }
        let frames = Int(header.frames)
        let payload = frame.count - AudioBlockHeader.size
        guard frames > 0, frames <= Self.maxBlockFrames,
              payload == frames * MediaControls.channels * 2 else {
            drop(peer, "bad block size (\(frames) frames, \(payload) bytes)"); return
        }
        if let last = lastSequence {
            let delta = header.sequence &- (last &+ 1)
            if delta != 0 { gaps += delta < 0x8000_0000 ? Int(delta) : 1 }
        }
        lastSequence = header.sequence
        blocks += 1
        guard !paused else { return }
        lastBlockAt = DispatchTime.now().uptimeNanoseconds
        ensureOutput()
        frame.withUnsafeBytes { raw in
            ring.append(UnsafeRawBufferPointer(rebasing: raw[AudioBlockHeader.size...]), frames: frames)
        }
        if !loggedFirstBlock {
            loggedFirstBlock = true
            Log.info("audio: first block, playing")
        }
    }

    // MARK: Output (session + engine)

    private func ensureOutput() {
        if sessionActive, engine != nil { return }
        // A failing route would otherwise retry on every 5 ms block.
        let now = DispatchTime.now().uptimeNanoseconds
        if now &- lastOutputFailure < 1_000_000_000, lastOutputFailure != 0 { return }
        if !sessionActive {
            do {
                let session = AVAudioSession.sharedInstance()
                try session.setCategory(.playback, mode: .default, options: [.mixWithOthers])
                try session.setActive(true)
                sessionActive = true
                observeInterruptions()
            } catch {
                Log.info("audio: session activation failed: \(error)")
                lastOutputFailure = now
                return
            }
        }
        if engine == nil { buildEngine() }
    }

    private func buildEngine() {
        teardownEngine()
        guard let format = AVAudioFormat(commonFormat: .pcmFormatFloat32,
                                         sampleRate: Double(MediaControls.sampleRate),
                                         channels: AVAudioChannelCount(MediaControls.channels),
                                         interleaved: false) else { return }
        let engine = AVAudioEngine()
        let ring = self.ring
        let node = AVAudioSourceNode(format: format) { _, _, frames, abl in
            ring.render(frames: Int(frames), into: abl)
        }
        engine.attach(node)
        engine.connect(node, to: engine.mainMixerNode, format: format)
        do {
            try engine.start()
        } catch {
            Log.info("audio: engine start failed: \(error)")
            lastOutputFailure = DispatchTime.now().uptimeNanoseconds
            return
        }
        self.engine = engine
        // A route change (headphones, AirPlay) stops the engine and posts this.
        configObserver = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil
        ) { [weak self, weak engine] _ in
            self?.audioQueue.async {
                guard let self, let engine, self.engine === engine else { return }
                Log.info("audio: engine configuration changed — restarting")
                self.buildEngine()
            }
        }
    }

    private func teardownEngine() {
        if let configObserver { NotificationCenter.default.removeObserver(configObserver) }
        configObserver = nil
        engine?.stop()
        engine = nil
    }

    private func observeInterruptions() {
        guard interruptionObserver == nil else { return }
        interruptionObserver = NotificationCenter.default.addObserver(
            forName: AVAudioSession.interruptionNotification, object: nil, queue: nil
        ) { [weak self] note in
            let began = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt)
                == AVAudioSession.InterruptionType.began.rawValue
            guard began else { return }   // the next block reactivates
            self?.audioQueue.async { self?.deactivateOutput(reason: "interrupted") }
        }
    }

    /// Stops the engine and releases the session. The next block brings it back.
    private func deactivateOutput(reason: String) {
        let wasOn = sessionActive || engine != nil
        teardownEngine()
        ring.reset(clearCounters: false)
        guard sessionActive else { return }
        sessionActive = false
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        if wasOn { Log.info("audio: output stopped (\(reason))") }
    }

    private func idleCheck() {
        guard sessionActive || engine != nil else { return }
        if DispatchTime.now().uptimeNanoseconds &- lastBlockAt > Self.idleNanos {
            deactivateOutput(reason: "no audio for 2 s")
        }
    }
}

#else

/// Mac receiver: no sound playback; never offers an audio port.
final class AudioPlayback {
    var onAvailabilityChange: (() -> Void)?
    var announcement: (port: UInt16, token: String)? { nil }
    func start(port: UInt16) {}
    func stop() {}
    func setPaused(_ value: Bool) {}
    func setNetworkProfile(wifi: Bool) {}
    func statsFields() -> [String: Any]? { nil }
}

#endif
