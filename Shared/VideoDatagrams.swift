import Foundation
import CryptoKit
import Network

enum DatagramVideo {
    static let key = "experimentalVideoDatagrams"
    static var enabled: Bool { UserDefaults.standard.bool(forKey: key) }

    static func peer(_ path: NWPath) -> NWInterface? {
        guard path.availableInterfaces.count == 1,
              let link = path.availableInterfaces.first,
              link.name.hasPrefix("awdl") || link.name.hasPrefix("llw") else { return nil }
        return link
    }
}

/// A failed path stays on TCP. Reprobe on a subsequent stats report, never
/// by interrupting the display session or spinning an independent timer.
struct WirelessRetry {
    private var due: TimeInterval = 0
    private var delay: TimeInterval = 5
    mutating func failed(at now: TimeInterval) {
        due = now + delay
        delay = min(60, delay * 2)
    }
    func allowed(at now: TimeInterval) -> Bool { now >= due }
}

/// Large deltas can consume dozens of datagrams, and alternating between
/// TCP payloads and UDP tickets can stall the ordered decoder on one loss.
/// Re-enter UDP only after several consecutive small frames.
struct WirelessFramePath {
    private var remaining = 0
    mutating func useDatagrams(bytes: Int) -> Bool {
        if bytes > 32_000 { remaining = 8; return false }
        if remaining > 0 {
            remaining = bytes <= 20_000 ? remaining - 1 : 8
        }
        return remaining == 0
    }
}

/// A fresh key is sent over the existing TCP channel. This binds datagrams
/// to that channel, it does not authenticate the TCP peer. Never log keys.
/// One AES-GCM box per frame. Header: seq (4), sealed length (2), part (1).
/// Only a matching in-order TCP ticket can admit video into the decoder.
struct VideoPackets {
    static let stride = 1160
    static let maxFrame = 60_000
    static let window = 12
    let key: SymmetricKey

    init() { key = SymmetricKey(size: .bits256) }
    init?(secret: String) {
        guard let data = Data(base64Encoded: secret), data.count == 32 else { return nil }
        key = SymmetricKey(data: data)
    }
    var secret: String { key.withUnsafeBytes { Data($0).base64EncodedString() } }

    func packets(_ data: Data, sequence: UInt32) -> [Data]? {
        guard !data.isEmpty, data.count <= Self.maxFrame else { return nil }
        var header = withUnsafeBytes(of: sequence.bigEndian) { Data($0) }
        guard let box = try? AES.GCM.seal(data, using: key, authenticating: header),
              let sealed = box.combined else { return nil }
        withUnsafeBytes(of: UInt16(sealed.count).bigEndian) { header.append(contentsOf: $0) }
        return (0..<((sealed.count + Self.stride - 1) / Self.stride)).map { i in
            var part = header
            part.append(UInt8(i))
            let start = i * Self.stride
            part.append(sealed[start..<min(start + Self.stride, sealed.count)])
            return part
        }
    }

    private struct Assembly {
        let length: Int
        var pieces = [Int: Data]()
    }
    private var pending = [UInt32: Assembly]()

    mutating func discard(_ sequence: UInt32) { pending[sequence] = nil }

    mutating func accept(_ packet: Data, floor: UInt32) -> (UInt32, Data)? {
        guard packet.count > 7, packet.count <= Self.stride + 7 else { return nil }
        let (seq, size, index) = packet.withUnsafeBytes { b in
            (UInt32(bigEndian: b.loadUnaligned(as: UInt32.self)),
             Int(UInt16(bigEndian: b.loadUnaligned(fromByteOffset: 4, as: UInt16.self))), Int(b[6]))
        }
        guard seq >= floor, seq - floor < Self.window,
              size > 28, size <= Self.maxFrame + 28,
              packet.count - 7 == min(Self.stride, size - index * Self.stride) else { return nil }
        if pending[seq] == nil { pending[seq] = Assembly(length: size) }
        guard pending[seq]?.length == size, pending[seq]?.pieces[index] == nil else { return nil }
        pending[seq]?.pieces[index] = Data(packet.dropFirst(7))
        let count = (size + Self.stride - 1) / Self.stride
        guard pending[seq]?.pieces.count == count,
              let assembly = pending.removeValue(forKey: seq) else { return nil }
        var sealed = Data(capacity: size)
        for i in 0..<count {
            guard let part = assembly.pieces[i] else { return nil }
            sealed.append(part)
        }
        guard let box = try? AES.GCM.SealedBox(combined: sealed),
              let clear = try? AES.GCM.open(box, using: key, authenticating: packet.prefix(4)) else { return nil }
        return (seq, clear)
    }
}

// One ordered queue for TCP video and datagram tickets. A late packet can
// never overtake an earlier reference frame. Bounded even if UDP disappears.
struct VideoDelivery {
    enum Item { case ticket(UInt32), reliable(Data) }
    private var queue = [Item]()
    private var ready = [UInt32: Data]()
    private(set) var floor: UInt32 = 1
    private var last: UInt32 = 0
    var waiting: Bool { !queue.isEmpty }
    var full: Bool { queue.count >= VideoPackets.window }
    mutating func append(_ item: Item) -> Bool {
        guard !full else { return false }
        if case .ticket(let seq) = item {
            guard seq == last + 1, seq < UInt32.max else { return false }
            last = seq
        }
        queue.append(item)
        return true
    }
    mutating func insert(_ data: Data, at seq: UInt32) {
        guard seq >= floor, seq - floor < VideoPackets.window else { return }
        ready[seq] = data
    }
    mutating func take() -> Data? {
        guard let head = queue.first else { return nil }
        let frame: Data
        switch head {
        case .ticket(let seq):
            guard let payload = ready.removeValue(forKey: seq) else { return nil }
            frame = payload
            floor += 1
        case .reliable(let data): frame = data
        }
        queue.removeFirst()
        return frame
    }
}

final class VideoDownlink {
    private let queue: DispatchQueue
    private var packets = VideoPackets()
    private var delivery = VideoDelivery()
    private var listener: NWListener?
    private var flow: NWConnection?
    private var watch: UInt32?
    var waiting: Bool { delivery.waiting }
    private var repairs = 0
    private var lastRepair: TimeInterval = 0
    private(set) var received = 0
    private(set) var failed = false
    var control: (([String: Any]) -> Void)?
    var decode: ((Data) -> Void)?
    var traffic: ((Int) -> Void)?

    init(queue: DispatchQueue) { self.queue = queue }

    func start(host: NWEndpoint.Host, peer: Bool) throws {
        let params = NWParameters.udp
        params.includePeerToPeer = peer
        params.serviceClass = .interactiveVideo
        let server = try NWListener(using: params)
        listener = server
        server.stateUpdateHandler = { [weak self, weak server] state in
            guard let self, let server, self.listener === server else { return }
            switch state {
            case .ready:
                if let port = server.port {
                    self.control?(["type":"wvPort", "port":Int(port.rawValue), "secret":self.packets.secret])
                }
            case .failed: self.fail()
            default: break
            }
        }
        server.newConnectionHandler = { [weak self, weak server] conn in
            guard let self, let server, self.listener === server, self.flow == nil,
                  case .hostPort(let address, _) = conn.endpoint, address == host else {
                conn.cancel()
                return
            }
            self.flow = conn
            conn.start(queue: self.queue)
            self.receive(conn, probing: true)
        }
        server.start(queue: queue)
        queue.asyncAfter(deadline: .now() + 3) { [weak self] in
            if self?.flow == nil { self?.fail() }
        }
    }

    private func receive(_ conn: NWConnection, probing: Bool) {
        conn.receiveMessage { [weak self, weak conn] data, _, _, error in
            guard let self, let conn, self.flow === conn else { return }
            guard error == nil, let data else { self.fail(); return }
            let result = self.packets.accept(data, floor: probing ? 0 : self.delivery.floor)
            if probing {
                guard let (seq, contents) = result, seq == 0, contents == Data([1]) else {
                    self.fail()
                    return
                }
                self.control?(["type":"wvReady"])
            } else if let (seq, frame) = result {
                self.received += 1
                self.traffic?(frame.count)
                self.delivery.insert(frame, at: seq)
                self.drain()
            }
            self.receive(conn, probing: false)
        }
    }

    func enqueue(_ item: VideoDelivery.Item) {
        guard !failed else { return }
        guard delivery.append(item) else { fail(); return }
        drain()
    }

    func repair(_ data: Data, sequence: UInt32) {
        guard !failed, sequence == watch, sequence == delivery.floor else { return }
        let now = ProcessInfo.processInfo.systemUptime
        repairs = now - lastRepair < 2 ? repairs + 1 : 1
        lastRepair = now
        packets.discard(sequence)
        delivery.insert(data, at: sequence)
        drain()
        if repairs >= 3 { fail() }
    }

    private func drain() {
        while delivery.waiting {
            let previous = delivery.floor
            guard let payload = delivery.take() else { break }
            if delivery.floor != previous { packets.discard(previous) }
            decode?(payload)
        }
        let seq = delivery.floor
        guard delivery.waiting else { watch = nil; return }
        guard watch != seq else { return }
        watch = seq
        queue.asyncAfter(deadline: .now() + .milliseconds(24)) { [weak self] in
            guard let self, self.watch == seq, self.delivery.floor == seq else { return }
            self.control?(["type":"wvRepair", "seq":seq])
            self.queue.asyncAfter(deadline: .now() + .milliseconds(65)) { [weak self] in
                if self?.delivery.floor == seq { self?.fail() }
            }
        }
    }

    func fail() {
        guard !failed else { return }
        stop()
        control?(["type":"wvStop"])
    }
    func stop() {
        failed = true
        watch = nil
        flow?.cancel()
        flow = nil
        listener?.cancel()
        listener = nil
        delivery = VideoDelivery()
    }
    deinit { stop() }
}

/// All methods and callbacks on sender.video. Pending datagrams are bounded
/// separately from TCP so a busy wireless link cannot build a long tail.
final class VideoUplink {
    private let packets: VideoPackets
    private let socket: NWConnection
    private var sequence: UInt32 = 0
    private var cache = [UInt32: Data]()
    private var inFlight = 0
    private(set) var ready = false
    private(set) var sent = 0
    private(set) var repairs = 0
    var fallback: (() -> Void)?

    init(host: NWEndpoint.Host, port: NWEndpoint.Port, secret: VideoPackets, peer: NWInterface?) {
        packets = secret
        let params = NWParameters.udp
        params.serviceClass = .interactiveVideo
        params.includePeerToPeer = peer != nil
        params.requiredInterface = peer
        params.preferNoProxies = true
        socket = NWConnection(host: host, port: port, using: params)
    }

    func start(_ queue: DispatchQueue) {
        socket.stateUpdateHandler = { [weak self] state in
            guard let self else { return }
            switch state {
            case .ready:
                if let probe = self.packets.packets(Data([1]), sequence: 0)?.first {
                    self.socket.send(content: probe, completion: .contentProcessed { [weak self] error in
                        if error != nil { self?.fallback?() }
                    })
                }
            case .failed: self.fallback?()
            default: break
            }
        }
        socket.start(queue: queue)
        queue.asyncAfter(deadline: .now() + 2) { [weak self] in
            if self?.ready == false { self?.fallback?() }
        }
    }
    func confirm() { ready = true }
    func send(_ data: Data) -> UInt32? {
        guard ready, inFlight < 3, sequence < UInt32.max - 1,
              let parts = packets.packets(data, sequence: sequence + 1) else { return nil }
        sequence += 1
        cache[sequence] = data
        if sequence > 16 { cache[sequence - 16] = nil }
        sent += 1
        inFlight += 1
        socket.batch {
            for part in parts.dropLast() {
                socket.send(content: part, completion: .idempotent)
            }
            socket.send(content: parts.last, completion: .contentProcessed { [weak self] error in
                guard let self else { return }
                self.inFlight -= 1
                if error != nil { self.fallback?() }
            })
        }
        return sequence
    }
    func repair(_ seq: UInt32) -> Data? {
        guard ready, let payload = cache.removeValue(forKey: seq) else { return nil }
        repairs += 1
        var data = Data("ODR1".utf8)
        withUnsafeBytes(of: seq.bigEndian) { data.append(contentsOf: $0) }
        data.append(payload)
        return data
    }
    func stop() {
        ready = false
        fallback = nil
        socket.cancel()
    }
    deinit { stop() }
}
