import AVFoundation
import CoreAudio
import Foundation
import Network

// Mac sound to the iPad (Shared/MediaControls.swift). Reads the loopback
// input of the "iPad (OpenDisplay)" Core Audio device (tools/audio-driver),
// and sends it to the receiver's audio port over its own TCP connection, so
// sound never waits behind a video frame on the main connection.

/// How the audio connection reaches the receiver: the same way the main one does.
enum AudioDial: Equatable {
    case usb(udid: String?)           // usbmuxd connect to the audio port
    case tcp(host: NWEndpoint.Host)   // the host the main connection reached
}

/// Fixed-size queue of ready-to-send wire frames (length prefix, header,
/// samples). The IO thread fills slots in place and only takes the lock to
/// publish, so it never allocates. When more than `maxQueued` blocks are
/// waiting the oldest is dropped, which bounds latency to ~200 ms.
private final class AudioBlockRing {
    static let payloadBytes = AudioBlockHeader.size
        + MediaControls.framesPerBlock * MediaControls.channels * MemoryLayout<Int16>.size
    static let frameBytes = 4 + payloadBytes
    static let capacity = 64
    static let maxQueued = 40   // 200 ms of 5 ms blocks

    private let storage: UnsafeMutableRawPointer
    private let lock: UnsafeMutablePointer<os_unfair_lock>
    private var head = 0
    private var count = 0
    private var droppedTotal: UInt64 = 0
    private var silentRun = 0
    /// Short silent runs (1-4 blocks, 5-20 ms) between sound: in steady
    /// playback that's a dropout in the loopback itself, not in the
    /// network, so a glitch heard on the iPad with this at 0 is downstream.
    private var shortGapsTotal: UInt64 = 0
    private var heardSound = false

    init() {
        storage = .allocate(byteCount: Self.capacity * Self.frameBytes, alignment: 16)
        storage.initializeMemory(as: UInt8.self, repeating: 0, count: Self.capacity * Self.frameBytes)
        for i in 0..<Self.capacity {
            storage.storeBytes(of: UInt32(Self.payloadBytes).bigEndian,
                               toByteOffset: i * Self.frameBytes, as: UInt32.self)
        }
        lock = .allocate(capacity: 1)
        lock.initialize(to: os_unfair_lock())
    }

    deinit {
        storage.deallocate()
        lock.deallocate()
    }

    func slot(_ index: Int) -> UnsafeMutableRawPointer {
        storage + index * Self.frameBytes
    }

    /// Producer only. The slot at the tail never overlaps a published one:
    /// the queue holds at most `maxQueued` of `capacity`.
    func publish(silent: Bool) {
        os_unfair_lock_lock(lock)
        if count >= Self.maxQueued {
            head = (head + 1) % Self.capacity
            count -= 1
            droppedTotal += 1
        }
        count += 1
        if !silent, (1...4).contains(silentRun), heardSound { shortGapsTotal += 1 }
        if !silent { heardSound = true }
        silentRun = silent ? silentRun + 1 : 0
        os_unfair_lock_unlock(lock)
    }

    /// Takes up to `maxBlocks` of the oldest frames as one buffer.
    func take(maxBlocks: Int) -> (data: Data, blocks: Int)? {
        os_unfair_lock_lock(lock)
        defer { os_unfair_lock_unlock(lock) }
        let n = min(count, maxBlocks)
        guard n > 0 else { return nil }
        var data = Data(count: n * Self.frameBytes)
        data.withUnsafeMutableBytes { dest in
            for i in 0..<n {
                let src = storage + ((head + i) % Self.capacity) * Self.frameBytes
                (dest.baseAddress! + i * Self.frameBytes).copyMemory(from: src, byteCount: Self.frameBytes)
            }
        }
        head = (head + n) % Self.capacity
        count -= n
        return (data, n)
    }

    /// Forget what is queued (a fresh connection starts from now, not from
    /// audio captured while it was down).
    func clear() {
        os_unfair_lock_lock(lock)
        head = (head + count) % Self.capacity
        count = 0
        silentRun = 0
        heardSound = false
        os_unfair_lock_unlock(lock)
    }

    func stats() -> (queued: Int, dropped: UInt64, silentBlocks: Int, shortGaps: UInt64) {
        os_unfair_lock_lock(lock)
        defer { os_unfair_lock_unlock(lock) }
        return (count, droppedTotal, silentRun, shortGapsTotal)
    }
}

/// Runs on the Core Audio IO thread: converts to s16le, slices into
/// `framesPerBlock` blocks, stamps headers, publishes. No allocation, no
/// logging, and the lock is held only to move two indices.
private final class AudioProducer {
    private let ring: AudioBlockRing
    private let wake: DispatchSourceUserDataAdd
    private var tail = 0
    private var fill = 0
    private var sequence: UInt32 = 0
    private var blockMs: UInt32 = 0
    private var blockSilent = true

    private static let silenceThreshold: Float = 1.0 / 32768.0

    init(ring: AudioBlockRing, wake: DispatchSourceUserDataAdd) {
        self.ring = ring
        self.wake = wake
    }

    /// Only while the IOProc is stopped.
    func reset() {
        fill = 0
        blockSilent = true
    }

    func process(_ list: UnsafePointer<AudioBufferList>) {
        let buffers = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: list))
        guard buffers.count > 0, let first = buffers[0].mData else { return }
        let ch0 = max(Int(buffers[0].mNumberChannels), 1)
        let frames = Int(buffers[0].mDataByteSize) / (MemoryLayout<Float>.size * ch0)
        guard frames > 0 else { return }
        let a = first.assumingMemoryBound(to: Float.self)
        // Interleaved stereo in one buffer, or one buffer per channel.
        let b: UnsafeMutablePointer<Float>?
        let ch1: Int
        if buffers.count >= 2, let second = buffers[1].mData {
            b = second.assumingMemoryBound(to: Float.self)
            ch1 = max(Int(buffers[1].mNumberChannels), 1)
        } else {
            b = nil
            ch1 = 0
        }
        let nowMs = Double(clock_gettime_nsec_np(CLOCK_REALTIME)) / 1_000_000
        var published = false
        for i in 0..<frames {
            let l = a[i * ch0]
            let r: Float = b.map { $0[i * ch1] } ?? (ch0 > 1 ? a[i * ch0 + 1] : l)
            if fill == 0 {
                // The sample landed about (frames - i) frames before now.
                let ms = nowMs - Double(frames - i) * 1000 / Double(MediaControls.sampleRate)
                blockMs = UInt32(truncatingIfNeeded: Int64(ms))
            }
            if abs(l) > Self.silenceThreshold || abs(r) > Self.silenceThreshold { blockSilent = false }
            let samples = ring.slot(tail).advanced(by: 4 + AudioBlockHeader.size)
                .assumingMemoryBound(to: Int16.self)
            samples[fill * 2] = Self.s16(l).littleEndian
            samples[fill * 2 + 1] = Self.s16(r).littleEndian
            fill += 1
            if fill == MediaControls.framesPerBlock {
                finishBlock()
                published = true
            }
        }
        if published { wake.add(data: 1) }
    }

    private func finishBlock() {
        // Same layout as AudioBlockHeader.encoded(), stored in place.
        let slot = ring.slot(tail)
        slot.storeBytes(of: AudioBlockHeader.magic.littleEndian, toByteOffset: 4, as: UInt32.self)
        slot.storeBytes(of: sequence.littleEndian, toByteOffset: 8, as: UInt32.self)
        slot.storeBytes(of: UInt32(MediaControls.framesPerBlock).littleEndian, toByteOffset: 12, as: UInt32.self)
        slot.storeBytes(of: blockMs.littleEndian, toByteOffset: 16, as: UInt32.self)
        sequence &+= 1
        ring.publish(silent: blockSilent)
        tail = (tail + 1) % AudioBlockRing.capacity
        fill = 0
        blockSilent = true
    }

    @inline(__always)
    private static func s16(_ f: Float) -> Int16 {
        if f.isNaN { return 0 }
        return Int16((min(max(f, -1), 1) * 32767).rounded())
    }
}

/// One session's sound: the audio connection to its receiver, and the capture
/// of the loopback device that feeds it. Safe to call from any thread.
final class AudioForwarder: @unchecked Sendable {
    private let label: String
    private let queue: DispatchQueue
    private let ioQueue: DispatchQueue
    private let ring = AudioBlockRing()
    private let wake: DispatchSourceUserDataAdd
    private let producer: AudioProducer

    // Everything below lives on `queue`.
    private var dial: AudioDial?
    private var port: UInt16 = 0
    private var token = ""
    private var stopped = false
    private var watching = false

    private var connection: NWConnection?
    private var connectionReady = false
    private var connecting = false
    private var attempt = 0
    private var backoff = AudioForwarder.initialBackoff
    private var reconnectWork: DispatchWorkItem?
    private var sending = false
    private var sentBlocks: UInt64 = 0

    private var deviceID = AudioObjectID(kAudioObjectUnknown)
    private var ioProc: AudioDeviceIOProcID?
    private var runningListener: AudioObjectPropertyListenerBlock?
    private var devicesListener: AudioObjectPropertyListenerBlock?
    private var restartListener: AudioObjectPropertyListenerBlock?
    private var statsTimer: DispatchSourceTimer?
    private var tick = 0
    private var silenceLimitTicks = AudioForwarder.firstSilenceLimit
    private var retryAfterIdle = Date.distantPast
    private var micRequested = false
    // macOS 14.2+: which other process is playing to the device, from the
    // HAL's process objects (see `playingProcessName`).
    private var processListener: AudioObjectPropertyListenerBlock?
    private var perProcessListeners: [AudioObjectID: AudioObjectPropertyListenerBlock] = [:]
    private var playerName: String?
    private var stopGrace: DispatchWorkItem?
    /// Rides over the gap between tracks before the IOProc is stopped.
    private static let stopGraceSeconds = 1.0
    private static var usesProcessState: Bool {
        if #available(macOS 14.2, *) { return true }
        return false
    }

    private static let initialBackoff = 0.25
    private static let maxBackoff = 5.0
    /// Our own IOProc keeps the device "running somewhere", so a Mac that
    /// stopped playing can't be told from one still playing by that property
    /// alone. Digital silence this long stops the IOProc; it is looked at
    /// again every `idleRetry` for a shorter spell.
    private static let firstSilenceLimit = 10
    private static let reprobeSilenceLimit = 2
    private static let idleRetry = 2.0

    private static var loggedMissing = false
    private static var loggedDenied = false

    init(label: String) {
        self.label = label
        queue = DispatchQueue(label: "audio.forwarder.\(label)")
        ioQueue = DispatchQueue(label: "audio.io.\(label)", qos: .userInteractive)
        wake = DispatchSource.makeUserDataAddSource(queue: queue)
        producer = AudioProducer(ring: ring, wake: wake)
        wake.setEventHandler { [weak self] in self?.pump() }
        wake.resume()
    }

    deinit {
        wake.cancel()
    }

    /// The receiver's hello named an audio port: (re)target the connection.
    /// Calling again with the same values changes nothing.
    func update(dial newDial: AudioDial, port newPort: UInt16, token newToken: String) {
        queue.async { [self] in
            guard !stopped else { return }
            let changed = dial != newDial || port != newPort || token != newToken
            dial = newDial
            port = newPort
            token = newToken
            if !watching {
                watching = true
                startWatchingDevices()
            }
            if changed {
                // A new token or route: the old connection can't be right any more.
                backoff = Self.initialBackoff
                dropConnection()
                connect()
            } else if connection == nil, !connecting, reconnectWork == nil {
                connect()
            }
            evaluateDevice()
        }
    }

    func stop() {
        queue.async { [self] in
            guard !stopped else { return }
            stopped = true
            stopCapture()
            stopWatchingDevices()
            reconnectWork?.cancel()
            reconnectWork = nil
            dropConnection()
        }
    }

    // MARK: - Connection

    private func connect() {
        guard !stopped, let dial, port > 0, connection == nil, !connecting else { return }
        attempt += 1
        let thisAttempt = attempt
        connecting = true
        let port = self.port
        switch dial {
        case .usb(let udid):
            Task { [weak self] in
                do {
                    let conn = try await Usbmux.dial(udid: udid, port: port, queue: self?.queue ?? .main)
                    self?.queue.async { self?.adopt(conn, attempt: thisAttempt) }
                } catch {
                    self?.queue.async { self?.dialFailed(attempt: thisAttempt, error: error) }
                }
            }
        case .tcp(let host):
            guard let nwPort = NWEndpoint.Port(rawValue: port) else { connecting = false; return }
            let options = NWProtocolTCP.Options()
            options.noDelay = true
            let params = NWParameters(tls: nil, tcp: options)
            params.preferNoProxies = true
            let conn = NWConnection(host: host, port: nwPort, using: params)
            adopt(conn, attempt: thisAttempt)
            conn.start(queue: queue)
            queue.asyncAfter(deadline: .now() + 5) { [weak self] in
                guard let self, self.attempt == thisAttempt, self.connection === conn,
                      !self.connectionReady else { return }
                self.connectionLost(conn, reason: "dial timed out")
            }
        }
    }

    private func adopt(_ conn: NWConnection, attempt thisAttempt: Int) {
        guard !stopped, attempt == thisAttempt else {
            conn.cancel()
            return
        }
        connection = conn
        conn.stateUpdateHandler = { [weak self] state in
            guard let self, self.connection === conn else { return }
            switch state {
            case .ready: self.becameReady(conn)
            case .failed(let error): self.connectionLost(conn, reason: "\(error)")
            case .cancelled: self.connectionLost(conn, reason: "cancelled")
            default: break
            }
        }
        // A usbmuxd pipe is already live; a fresh TCP dial reports .ready later.
        if conn.state == .ready { becameReady(conn) }
    }

    private func dialFailed(attempt failedAttempt: Int, error: Error) {
        guard attempt == failedAttempt else { return }
        connecting = false
        scheduleReconnect()
    }

    private func becameReady(_ conn: NWConnection) {
        guard connection === conn, !connectionReady else { return }
        connectionReady = true
        connecting = false
        backoff = Self.initialBackoff
        ring.clear()
        sending = true   // the hello goes first
        let hello: [String: Any] = [
            "type": MediaControls.audioHelloType,
            "rate": MediaControls.sampleRate,
            "channels": MediaControls.channels,
            "format": MediaControls.sampleFormat,
            "token": token,
        ]
        guard let json = try? JSONSerialization.data(withJSONObject: hello) else { return }
        var frame = withUnsafeBytes(of: UInt32(json.count).bigEndian) { Data($0) }
        frame.append(json)
        conn.send(content: frame, completion: .contentProcessed { [weak self] error in
            self?.queue.async {
                guard let self, self.connection === conn else { return }
                self.sending = false
                if let error { self.connectionLost(conn, reason: "\(error)") } else { self.pump() }
            }
        })
        listenForClose(conn)
    }

    /// The receiver sends nothing on this connection; a read finishing means
    /// it closed (or the path died).
    private func listenForClose(_ conn: NWConnection) {
        conn.receive(minimumIncompleteLength: 1, maximumLength: 256) { [weak self] _, _, isComplete, error in
            self?.queue.async {
                guard let self, self.connection === conn else { return }
                if let error {
                    self.connectionLost(conn, reason: "\(error)")
                } else if isComplete {
                    self.connectionLost(conn, reason: "closed by the receiver")
                } else {
                    self.listenForClose(conn)
                }
            }
        }
    }

    private func connectionLost(_ conn: NWConnection, reason: String) {
        guard connection === conn else { return }
        dropConnection()
        guard !stopped else { return }
        scheduleReconnect()
    }

    private func dropConnection() {
        let old = connection
        connection = nil
        connectionReady = false
        connecting = false
        sending = false
        attempt += 1   // callbacks of the dropped attempt are stale
        old?.stateUpdateHandler = nil
        old?.cancel()
    }

    private func scheduleReconnect() {
        guard !stopped, reconnectWork == nil else { return }
        let work = DispatchWorkItem { [weak self] in
            guard let self else { return }
            self.reconnectWork = nil
            self.connect()
        }
        reconnectWork = work
        queue.asyncAfter(deadline: .now() + backoff, execute: work)
        backoff = min(backoff * 2, Self.maxBackoff)
    }

    private func pump() {
        guard !stopped, let conn = connection, connectionReady, !sending,
              let (data, blocks) = ring.take(maxBlocks: 4) else { return }
        sending = true
        conn.send(content: data, completion: .contentProcessed { [weak self] error in
            self?.queue.async {
                guard let self, self.connection === conn else { return }
                self.sending = false
                if let error {
                    self.connectionLost(conn, reason: "\(error)")
                } else {
                    self.sentBlocks += UInt64(blocks)
                    self.pump()
                }
            }
        })
    }

    // MARK: - Device

    private func lookupDevice() -> AudioObjectID {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyTranslateUIDToDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        var uid = MediaControls.deviceUID as CFString
        var device = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        let status = withUnsafeMutablePointer(to: &uid) { uidPointer in
            AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address,
                                       UInt32(MemoryLayout<CFString>.size), uidPointer, &size, &device)
        }
        return status == noErr ? device : AudioObjectID(kAudioObjectUnknown)
    }

    private func startWatchingDevices() {
        // Installing the driver later, or coreaudiod restarting, changes the
        // device list (and may renumber our device).
        let changed: AudioObjectPropertyListenerBlock = { [weak self] _, _ in self?.evaluateDevice() }
        devicesListener = changed
        restartListener = changed
        var devices = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &devices, queue, changed)
        var restarted = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyServiceRestarted,
            mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &restarted, queue, changed)
        if #available(macOS 14.2, *) {
            processListener = changed
            var processes = AudioObjectPropertyAddress(
                mSelector: kAudioHardwarePropertyProcessObjectList,
                mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
            AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &processes, queue, changed)
        }
    }

    private func stopWatchingDevices() {
        var devices = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var restarted = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyServiceRestarted,
            mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        if let devicesListener {
            AudioObjectRemovePropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &devices, queue, devicesListener)
        }
        if let restartListener {
            AudioObjectRemovePropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &restarted, queue, restartListener)
        }
        devicesListener = nil
        restartListener = nil
        if #available(macOS 14.2, *) {
            if let processListener {
                var processes = AudioObjectPropertyAddress(
                    mSelector: kAudioHardwarePropertyProcessObjectList,
                    mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
                AudioObjectRemovePropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &processes, queue, processListener)
            }
            processListener = nil
            for object in Array(perProcessListeners.keys) { removeProcessListeners(object) }
            stopGrace?.cancel()
            stopGrace = nil
        }
        removeRunningListener()
        deviceID = AudioObjectID(kAudioObjectUnknown)
    }

    private func addRunningListener(_ device: AudioObjectID) {
        let block: AudioObjectPropertyListenerBlock = { [weak self] _, _ in self?.evaluateDevice() }
        runningListener = block
        var address = Self.runningAddress
        AudioObjectAddPropertyListenerBlock(device, &address, queue, block)
    }

    private func removeRunningListener() {
        guard let runningListener, deviceID != AudioObjectID(kAudioObjectUnknown) else {
            self.runningListener = nil
            return
        }
        var address = Self.runningAddress
        AudioObjectRemovePropertyListenerBlock(deviceID, &address, queue, runningListener)
        self.runningListener = nil
    }

    private static var runningAddress: AudioObjectPropertyAddress {
        AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyDeviceIsRunningSomewhere,
            mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
    }

    private func isRunningSomewhere(_ device: AudioObjectID) -> Bool {
        var address = Self.runningAddress
        var running: UInt32 = 0
        var size = UInt32(MemoryLayout<UInt32>.size)
        let status = AudioObjectGetPropertyData(device, &address, 0, nil, &size, &running)
        return status == noErr && running != 0
    }

    /// Finds the device (it may have just appeared, vanished or been
    /// renumbered) and starts or stops the capture to match whether anything
    /// on the Mac is using it.
    private func evaluateDevice() {
        guard !stopped, watching else { return }
        let found = lookupDevice()
        if found != deviceID {
            stopCapture()
            removeRunningListener()
            deviceID = found
            if found != AudioObjectID(kAudioObjectUnknown) {
                if !Self.usesProcessState { addRunningListener(found) }
            } else if !Self.loggedMissing {
                Self.loggedMissing = true
                Log.info("audio: \"\(MediaControls.deviceName)\" isn't installed (tools/audio-driver/install.sh)")
            }
        }
        guard deviceID != AudioObjectID(kAudioObjectUnknown) else { return }
        if #available(macOS 14.2, *) {
            evaluatePlayers()
            return
        }
        let running = isRunningSomewhere(deviceID)
        if !running {
            retryAfterIdle = .distantPast   // a clean edge: start at the next play
            if ioProc != nil { stopCapture() }
        } else if ioProc == nil, Date() >= retryAfterIdle {
            startCapture()
        }
    }

    // MARK: - Who is playing (macOS 14.2+)

    /// Our own input IOProc keeps the device "running somewhere", so that
    /// property can't say whether anyone is playing. The HAL's process objects
    /// can: another process with output running on our device is a player.
    @available(macOS 14.2, *)
    private func evaluatePlayers() {
        syncProcessListeners()
        let name = playingProcessName()
        if let name {
            stopGrace?.cancel()
            stopGrace = nil
            if playerName == nil {
                Log.info("audio: \(name) is playing to \"\(MediaControls.deviceName)\"")
            }
            playerName = name
            if ioProc == nil { startCapture() }
        } else if playerName != nil || ioProc != nil {
            guard stopGrace == nil else { return }
            let work = DispatchWorkItem { [weak self] in
                guard let self else { return }
                self.stopGrace = nil
                if self.playerName != nil {
                    Log.info("audio: nothing is playing to \"\(MediaControls.deviceName)\"")
                }
                self.playerName = nil
                self.stopCapture()
            }
            stopGrace = work
            queue.asyncAfter(deadline: .now() + Self.stopGraceSeconds, execute: work)
        }
    }

    @available(macOS 14.2, *)
    private func processObjects() -> [AudioObjectID] {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyProcessObjectList,
            mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        let system = AudioObjectID(kAudioObjectSystemObject)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(system, &address, 0, nil, &size) == noErr, size > 0 else { return [] }
        var objects = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(system, &address, 0, nil, &size, &objects) == noErr else { return [] }
        return Array(objects.prefix(Int(size) / MemoryLayout<AudioObjectID>.size))
    }

    @available(macOS 14.2, *)
    private static func processAddresses() -> [AudioObjectPropertyAddress] {
        [AudioObjectPropertyAddress(mSelector: kAudioProcessPropertyIsRunningOutput,
                                    mScope: kAudioObjectPropertyScopeGlobal,
                                    mElement: kAudioObjectPropertyElementMain),
         AudioObjectPropertyAddress(mSelector: kAudioProcessPropertyDevices,
                                    mScope: kAudioObjectPropertyScopeOutput,
                                    mElement: kAudioObjectPropertyElementMain)]
    }

    /// Listeners on each process object, added and removed as the list changes.
    @available(macOS 14.2, *)
    private func syncProcessListeners() {
        let current = Set(processObjects())
        for object in Array(perProcessListeners.keys) where !current.contains(object) {
            removeProcessListeners(object)
        }
        for object in current where perProcessListeners[object] == nil {
            let block: AudioObjectPropertyListenerBlock = { [weak self] _, _ in self?.evaluateDevice() }
            perProcessListeners[object] = block
            for var address in Self.processAddresses() {
                AudioObjectAddPropertyListenerBlock(object, &address, queue, block)
            }
        }
    }

    @available(macOS 14.2, *)
    private func removeProcessListeners(_ object: AudioObjectID) {
        guard let block = perProcessListeners.removeValue(forKey: object) else { return }
        for var address in Self.processAddresses() {
            AudioObjectRemovePropertyListenerBlock(object, &address, queue, block)
        }
    }

    /// A name for some other process that is doing output on our device, or nil.
    @available(macOS 14.2, *)
    private func playingProcessName() -> String? {
        let me = getpid()
        for object in processObjects() {
            var pidAddress = AudioObjectPropertyAddress(
                mSelector: kAudioProcessPropertyPID,
                mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
            var pid: pid_t = 0
            var size = UInt32(MemoryLayout<pid_t>.size)
            guard AudioObjectGetPropertyData(object, &pidAddress, 0, nil, &size, &pid) == noErr,
                  pid != me else { continue }
            var runningAddress = Self.processAddresses()[0]
            var running: UInt32 = 0
            size = UInt32(MemoryLayout<UInt32>.size)
            guard AudioObjectGetPropertyData(object, &runningAddress, 0, nil, &size, &running) == noErr,
                  running != 0 else { continue }
            var devicesAddress = Self.processAddresses()[1]
            guard AudioObjectGetPropertyDataSize(object, &devicesAddress, 0, nil, &size) == noErr, size > 0 else { continue }
            var devices = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
            guard AudioObjectGetPropertyData(object, &devicesAddress, 0, nil, &size, &devices) == noErr,
                  devices.contains(deviceID) else { continue }
            var bundleAddress = AudioObjectPropertyAddress(
                mSelector: kAudioProcessPropertyBundleID,
                mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
            var bundle: CFString = "" as CFString
            size = UInt32(MemoryLayout<CFString>.size)
            let status = withUnsafeMutablePointer(to: &bundle) {
                AudioObjectGetPropertyData(object, &bundleAddress, 0, nil, &size, $0)
            }
            let text = status == noErr ? bundle as String : ""
            return text.isEmpty ? "pid \(pid)" : text
        }
        return nil
    }

    private func startCapture() {
        guard ioProc == nil, deviceID != AudioObjectID(kAudioObjectUnknown) else { return }
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized:
            break
        case .notDetermined:
            // The first read of an input device is what triggers macOS's
            // microphone prompt; ask now so the answer is known before reading.
            guard !micRequested else { return }
            micRequested = true
            AVCaptureDevice.requestAccess(for: .audio) { [weak self] _ in
                self?.queue.async { self?.evaluateDevice() }
            }
            return
        default:
            if !Self.loggedDenied {
                Self.loggedDenied = true
                Log.info("audio: microphone access is denied for OpenDisplay (System Settings > Privacy & Security > Microphone), so Mac sound can't be read")
            }
            return
        }
        logFormatOnce()
        producer.reset()
        ring.clear()
        var procID: AudioDeviceIOProcID?
        let producer = self.producer
        var status = AudioDeviceCreateIOProcIDWithBlock(&procID, deviceID, ioQueue) { _, input, _, _, _ in
            producer.process(input)
        }
        guard status == noErr, let procID else {
            Log.info("audio: couldn't create the IO proc (\(status))")
            return
        }
        status = AudioDeviceStart(deviceID, procID)
        guard status == noErr else {
            Log.info("audio: couldn't start reading the device (\(status))")
            AudioDeviceDestroyIOProcID(deviceID, procID)
            return
        }
        ioProc = procID
        tick = 0
        Log.info("audio: reading \"\(MediaControls.deviceName)\"")
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now() + 1, repeating: 1)
        timer.setEventHandler { [weak self] in self?.secondTick() }
        timer.resume()
        statsTimer = timer
    }

    private func stopCapture() {
        statsTimer?.cancel()
        statsTimer = nil
        guard let procID = ioProc else { return }
        ioProc = nil
        if deviceID != AudioObjectID(kAudioObjectUnknown) {
            AudioDeviceStop(deviceID, procID)
            AudioDeviceDestroyIOProcID(deviceID, procID)
        }
        Log.info("audio: stopped reading \"\(MediaControls.deviceName)\"")
    }

    private func secondTick() {
        guard ioProc != nil else { return }
        tick += 1
        let stats = ring.stats()
        let silentSeconds = stats.silentBlocks * 5 / 1000
        if !Self.usesProcessState, silentSeconds >= silenceLimitTicks {
            // Nothing audible for a while: stop reading, look again shortly.
            silenceLimitTicks = Self.reprobeSilenceLimit
            retryAfterIdle = Date().addingTimeInterval(Self.idleRetry)
            stopCapture()
            queue.asyncAfter(deadline: .now() + Self.idleRetry) { [weak self] in self?.evaluateDevice() }
            return
        }
        if stats.silentBlocks == 0 { silenceLimitTicks = Self.firstSilenceLimit }
        if tick % 5 == 0 {
            let state = connectionReady ? "ready" : (connecting ? "connecting" : "down")
            Log.info("audio: sent \(sentBlocks) blocks, dropped \(stats.dropped), queue \(stats.queued * 5) ms, short silent gaps \(stats.shortGaps), connection \(state)")
        }
    }

    private var loggedFormat = false
    private func logFormatOnce() {
        guard !loggedFormat else { return }
        loggedFormat = true
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyNominalSampleRate,
            mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var rate = Float64(0)
        var size = UInt32(MemoryLayout<Float64>.size)
        guard AudioObjectGetPropertyData(deviceID, &address, 0, nil, &size, &rate) == noErr,
              Int(rate) != MediaControls.sampleRate else { return }
        var wanted = Float64(MediaControls.sampleRate)
        if AudioObjectSetPropertyData(deviceID, &address, 0, nil, size, &wanted) != noErr {
            Log.info("audio: the device runs at \(Int(rate)) Hz, not \(MediaControls.sampleRate); the iPad will play it at the wrong pitch")
        }
    }
}
