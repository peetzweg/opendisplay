// The local control interface (CONTROL.md): a Unix socket in this user's
// Application Support folder, one JSON object per line, for brightness apps
// and scripts. It lists the connected devices and sets a device's backlight.
//
// ControlService is the main-actor side (who is connected, the state
// pushed to every client); ControlSocket is the socket,
// confined to its own queue so a slow or stuck client never holds up the
// main thread or a session.

import Darwin
import Foundation

@MainActor
final class ControlService {
    /// The devices to list.
    var displays: () -> [ControlDisplay] = { [] }
    /// A client's `set` for a device id; level already in 0…1.
    var onSet: (_ deviceID: String, _ level: Double) -> Void = { _, _ in }

    private var names: [Int: String] = [:]
    private var socket: ControlSocket?
    private var lastState: [ControlDisplay]?
    private var pushScheduled = false

    func start() {
        guard socket == nil, let path = ControlSocket.defaultPath() else { return }
        let socket = ControlSocket(path: path)
        socket.onRequest = { [weak self] client, request in
            MainActor.assumeIsolated { self?.handle(request, from: client) }
        }
        socket.onGone = { [weak self] client in
            MainActor.assumeIsolated { self?.gone(client) }
        }
        let app = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        guard socket.start(welcome: ControlLine.welcome(app: "OpenDisplay", version: app)) else { return }
        self.socket = socket
        lastState = nil
        changed()
    }

    /// At quit: the socket file goes with the app.
    func stop() {
        socket?.stop()
        socket = nil
    }

    /// Something a client sees may have changed. The state is built once
    /// per main-queue turn and sent only when it differs from the last one.
    func changed() {
        guard socket != nil, !pushScheduled else { return }
        pushScheduled = true
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated { self?.push() }
        }
    }

    private func push() {
        pushScheduled = false
        guard let socket else { return }
        let state = displays()
        guard state != lastState else { return }
        lastState = state
        socket.publish(ControlLine.state(state))
    }

    private func handle(_ request: ControlRequest, from client: Int) {
        switch request {
        case .hello(_, let name):
            names[client] = name.isEmpty ? "client \(client)" : name
            Log.info("control: \(names[client] ?? "") connected")
        case .set(let id, let level):
            onSet(id, level)
        }
    }

    private func gone(_ client: Int) {
        guard let name = names.removeValue(forKey: client) else { return }
        Log.info("control: \(name) disconnected")
    }
}

/// The listening socket and its clients, all on one serial queue. Events go
/// to the main queue in order; lines to clients are written without
/// blocking, and a client that is behind gets only the newest state.
final class ControlSocket {
    var onRequest: (_ client: Int, ControlRequest) -> Void = { _, _ in }
    var onGone: (_ client: Int) -> Void = { _ in }

    private let path: String
    private let queue = DispatchQueue(label: "sender.control")
    private var listenFD: Int32 = -1
    private var acceptSource: DispatchSourceRead?
    private var clients: [Int: Client] = [:]
    private var nextClient = 1
    private var welcome = Data()
    private var latestState: Data?

    private final class Client {
        let id: Int
        let fd: Int32
        var reader: DispatchSourceRead?
        var writer: DispatchSourceWrite?
        var lines = ControlLineBuffer()
        var greeted = false
        var outbox = Data()
        var pendingState: Data?

        init(id: Int, fd: Int32) {
            self.id = id
            self.fd = fd
        }
    }

    init(path: String) {
        self.path = path
    }

    /// `~/Library/Application Support/OpenDisplay/control.sock`, or
    /// `control-dev.sock` for the Debug app, which can run next to the
    /// release one. Nil when the folder cannot be made private.
    static func defaultPath() -> String? {
        guard let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
        else { return nil }
        let folder = support.appendingPathComponent("OpenDisplay", isDirectory: true)
        do {
            try FileManager.default.createDirectory(
                at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
            // Only this user may reach the socket, whatever made the folder.
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.path)
        } catch {
            Log.info("control: no private folder for the socket (\(error.localizedDescription)), not listening")
            return nil
        }
        let debug = Bundle.main.bundleIdentifier?.hasSuffix(".debug") ?? false
        return folder.appendingPathComponent(debug ? "control-dev.sock" : "control.sock").path
    }

    private var shownPath: String {
        (path as NSString).abbreviatingWithTildeInPath
    }

    /// Binds and listens. False, with a log line, when the path is too long,
    /// another copy of the app already serves it, or the socket fails.
    func start(welcome: Data) -> Bool {
        self.welcome = welcome
        var address = sockaddr_un()
        let capacity = MemoryLayout.size(ofValue: address.sun_path)
        guard path.utf8.count < capacity else {
            Log.info("control: socket path longer than \(capacity - 1) bytes (\(shownPath)), not listening")
            return false
        }
        address.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &address.sun_path) { raw in
            raw.copyBytes(from: path.utf8)
            raw[path.utf8.count] = 0
        }
        address.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)

        if FileManager.default.fileExists(atPath: path) {
            if Self.answers(&address) {
                Log.info("control: another OpenDisplay already serves \(shownPath), not listening")
                return false
            }
            unlink(path)   // left by a copy that did not quit cleanly
        }

        let fd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else {
            Log.info("control: socket() failed (errno \(errno)), not listening")
            return false
        }
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard bound == 0, chmod(path, 0o600) == 0, listen(fd, 8) == 0 else {
            Log.info("control: cannot listen on \(shownPath) (errno \(errno))")
            close(fd)
            unlink(path)
            return false
        }
        Self.configure(fd)
        listenFD = fd
        let source = DispatchSource.makeReadSource(fileDescriptor: fd, queue: queue)
        source.setEventHandler { [weak self] in self?.acceptAll() }
        source.setCancelHandler { close(fd) }
        source.resume()
        acceptSource = source
        Log.info("control: listening on \(shownPath)")
        return true
    }

    /// Closes everything and removes the socket file.
    func stop() {
        unlink(path)
        queue.sync {
            acceptSource?.cancel()
            acceptSource = nil
            for client in Array(clients.values) { drop(client, tell: false) }
        }
    }

    /// The newest state, for every client that has said hello and for the
    /// ones that will.
    func publish(_ state: Data) {
        queue.async {
            self.latestState = state
            for client in self.clients.values where client.greeted {
                client.pendingState = state
                self.flush(client)
            }
        }
    }

    // MARK: - On the queue

    private static func answers(_ address: inout sockaddr_un) -> Bool {
        let probe = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard probe >= 0 else { return false }
        defer { close(probe) }
        let result = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(probe, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        return result == 0
    }

    /// Non-blocking, not inherited by child processes, and a write to a
    /// closed peer returns EPIPE instead of killing the app with SIGPIPE.
    private static func configure(_ fd: Int32) {
        _ = fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_NONBLOCK)
        _ = fcntl(fd, F_SETFD, FD_CLOEXEC)
        var on: Int32 = 1
        _ = setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
    }

    private func acceptAll() {
        while true {
            let fd = accept(listenFD, nil, nil)
            guard fd >= 0 else { return }   // EAGAIN: none left
            guard clients.count < ControlProtocol.maxClients else {
                close(fd)
                continue
            }
            Self.configure(fd)
            let client = Client(id: nextClient, fd: fd)
            nextClient += 1
            clients[client.id] = client
            let reader = DispatchSource.makeReadSource(fileDescriptor: fd, queue: queue)
            reader.setEventHandler { [weak self, weak client] in
                guard let self, let client else { return }
                self.read(client)
            }
            reader.resume()
            client.reader = reader
        }
    }

    private func read(_ client: Client) {
        var buffer = [UInt8](repeating: 0, count: 4096)
        let count = Darwin.read(client.fd, &buffer, buffer.count)
        if count < 0, errno == EAGAIN || errno == EINTR { return }
        guard count > 0, let lines = client.lines.append(Data(buffer[0..<count])) else {
            drop(client, tell: true)   // closed, failed, or a line past the limit
            return
        }
        for line in lines {
            guard let request = ControlRequest(line: line) else { continue }
            if case .hello = request {
                guard !client.greeted else { continue }
                client.greeted = true
                client.outbox.append(welcome)
                client.pendingState = latestState
            } else if !client.greeted {
                continue   // hello comes first
            }
            let id = client.id
            let onRequest = self.onRequest
            DispatchQueue.main.async { onRequest(id, request) }
        }
        flush(client)
    }

    /// Writes what the client can take now. The rest waits for the socket to
    /// drain; a newer state replaces one still waiting.
    private func flush(_ client: Client) {
        while true {
            if client.outbox.isEmpty, let state = client.pendingState {
                client.outbox = state
                client.pendingState = nil
            }
            guard !client.outbox.isEmpty else { break }
            let written = client.outbox.withUnsafeBytes { write(client.fd, $0.baseAddress, $0.count) }
            if written > 0 {
                client.outbox.removeFirst(written)
            } else if written < 0, errno == EAGAIN || errno == EINTR {
                guard client.writer == nil else { return }
                let writer = DispatchSource.makeWriteSource(fileDescriptor: client.fd, queue: queue)
                writer.setEventHandler { [weak self, weak client] in
                    guard let self, let client else { return }
                    self.flush(client)
                }
                writer.resume()
                client.writer = writer
                return
            } else {
                drop(client, tell: true)
                return
            }
        }
        client.writer?.cancel()
        client.writer = nil
    }

    /// The descriptor is closed once both of its sources are cancelled.
    private func drop(_ client: Client, tell: Bool) {
        guard clients.removeValue(forKey: client.id) != nil else { return }
        let fd = client.fd
        let group = DispatchGroup()
        for source in [client.reader as DispatchSourceProtocol?, client.writer as DispatchSourceProtocol?] {
            guard let source else { continue }
            group.enter()
            source.setCancelHandler { group.leave() }
            source.cancel()
        }
        client.reader = nil
        client.writer = nil
        group.notify(queue: queue) { close(fd) }
        if tell {
            let id = client.id
            let onGone = self.onGone
            DispatchQueue.main.async { onGone(id) }
        }
    }
}
