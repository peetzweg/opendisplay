import AppKit
import CoreGraphics
import Darwin
import Foundation

/// Sends an iPad's raw multi-touch into a Chrome tab as TRUSTED touch events
/// through the Chrome DevTools Protocol, so web pages behave as on a
/// touchscreen. Design and failure modes T1-T10:
/// tools/hz120/touch-passthrough/PLAN.md.
///
/// Chrome must run with `--remote-debugging-port=<port>` (default 9222, or
/// the UserDefaults integer `chromeDebugPort`). The bridge polls that port,
/// connects to the browser target, attaches to every page with flattened
/// sessions and turns touch emulation on, then (a) publishes the on-screen
/// viewport of the frontmost debug-Chrome tab and the windows covering it,
/// and (b) injects touch frames with `Input.dispatchTouchEvent`.
///
/// Security (T10): it only ever connects to 127.0.0.1, whatever host Chrome
/// advertises in `webSocketDebuggerUrl`.
///
/// Known v1 limit (PLAN T1): the viewport is derived from the window bounds
/// and the page's innerWidth/innerHeight, assuming it is left-aligned and
/// bottom-aligned in the window (so the browser chrome is all above it: tab
/// strip, toolbar, bookmarks bar). A right side panel or right-docked
/// DevTools shrink innerWidth and are handled (the viewport simply covers
/// less), but DevTools docked at the bottom or left, or a left side panel,
/// move the viewport and break this assumption.
final class ChromeTouchBridge {
    static let shared = ChromeTouchBridge()

    struct TouchPoint {
        let id: Int
        /// Global CG points (top-left origin of the main display).
        let location: CGPoint
        /// Contact radius in points.
        let radius: CGFloat
        /// 0...1.
        let force: Double
    }

    // MARK: Public state

    private let lock = NSLock()
    private var _connected = false
    private var _regions: RegionSnapshot?
    private var _onRegionsChanged: (() -> Void)?

    var isConnected: Bool {
        lock.lock(); defer { lock.unlock() }
        return _connected
    }

    /// Called on the main queue when the regions may have changed.
    var onRegionsChanged: (() -> Void)? {
        get { lock.lock(); defer { lock.unlock() }; return _onRegionsChanged }
        set { lock.lock(); _onRegionsChanged = newValue; lock.unlock() }
    }

    /// Touchable area on `displayID`, global CG coordinates. Returns the last
    /// computed snapshot, so it is cheap and callable from any thread.
    func regions(on displayID: CGDirectDisplayID) -> (include: [CGRect], exclude: [CGRect]) {
        lock.lock()
        let snap = _regions
        lock.unlock()
        guard let snap, let viewport = snap.viewport else { return ([], []) }
        let display = CGDisplayBounds(displayID)
        func clip(_ r: CGRect) -> CGRect? {
            let i = r.intersection(display)
            return (i.isNull || i.width <= 0 || i.height <= 0) ? nil : i
        }
        let include = clip(viewport).map { [$0] } ?? []
        // Covering windows only matter where there is something to cover.
        let exclude = include.isEmpty ? [] : snap.exclude.compactMap(clip)
        return (include, exclude)
    }

    // MARK: Private types

    private struct RegionSnapshot {
        var viewport: CGRect?         // clipped to the window
        var origin: CGPoint           // unclipped viewport origin, for CSS conversion
        var exclude: [CGRect]
        var windowNumber: Int
        var ownerPID: pid_t
        var sessionId: String
        var scale: Double
        var dpr: Double
        var url: String

        /// Everything rounded to 1 pt, for change detection.
        var key: [Int] {
            func r(_ rect: CGRect) -> [Int] {
                [Int(rect.minX.rounded()), Int(rect.minY.rounded()),
                 Int(rect.width.rounded()), Int(rect.height.rounded())]
            }
            return [windowNumber] + (viewport.map(r) ?? []) + [-1] + exclude.flatMap(r)
        }
    }

    private struct CGWin {
        let number: Int
        let pid: pid_t
        let owner: String
        let layer: Int
        let alpha: Double
        let bounds: CGRect
    }

    private struct Geometry {
        var visible = false
        var iw = 0.0, ih = 0.0, dpr = 1.0
        var haveViewport = false
        var windowId: Int?
        var bounds: CGRect?
        var windowState = ""
    }

    private final class Page {
        let targetId: String
        let sessionId: String
        var url: String
        var geometry = Geometry()
        init(targetId: String, sessionId: String, url: String) {
            self.targetId = targetId; self.sessionId = sessionId; self.url = url
        }
    }

    private struct CDPError: Error { let message: String }

    private struct Pending {
        let completion: (Result<[String: Any], CDPError>) -> Void
        let deadline: UInt64   // DispatchTime uptime nanoseconds
    }

    private struct SequenceTarget {
        let sessionId: String
        let origin: CGPoint
        let scale: Double
        let dpr: Double
    }

    private enum TouchSequence {
        case idle
        /// Rejected at its start (or cancelled): ignore frames until one has no points.
        case rejected
        case active(SequenceTarget)
    }

    /// URLSession delegate shim (the bridge itself is not an NSObject).
    private final class SocketDelegate: NSObject, URLSessionWebSocketDelegate {
        var onOpen: ((URLSessionTask) -> Void)?
        var onEnd: ((URLSessionTask, String) -> Void)?
        func urlSession(_ session: URLSession, webSocketTask: URLSessionWebSocketTask,
                        didOpenWithProtocol protocol: String?) {
            onOpen?(webSocketTask)
        }
        func urlSession(_ session: URLSession, webSocketTask: URLSessionWebSocketTask,
                        didCloseWith closeCode: URLSessionWebSocketTask.CloseCode, reason: Data?) {
            onEnd?(webSocketTask, "closed (\(closeCode.rawValue))")
        }
        func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
            onEnd?(task, error?.localizedDescription ?? "completed")
        }
    }

    // MARK: Queue-confined state

    private let queue = DispatchQueue(label: "ChromeTouchBridge")
    private let delegate = SocketDelegate()
    private lazy var wsSession: URLSession = {
        let ops = OperationQueue()
        ops.maxConcurrentOperationCount = 1
        ops.underlyingQueue = queue
        return URLSession(configuration: .ephemeral, delegate: delegate, delegateQueue: ops)
    }()
    private lazy var httpSession: URLSession = {
        let c = URLSessionConfiguration.ephemeral
        c.timeoutIntervalForRequest = 1.5
        c.requestCachePolicy = .reloadIgnoringLocalCacheData
        c.connectionProxyDictionary = [:]   // never via a system proxy
        return URLSession(configuration: c)
    }()

    private var reconnectTimer: DispatchSourceTimer?
    private var geometryTimer: DispatchSourceTimer?

    private enum ConnState { case idle, probing, connecting, connected }
    private var state: ConnState = .idle
    private var generation = 0
    private var socket: URLSessionWebSocketTask?
    private var connectedPort = 0
    private var loggedWaitingForPort = -1

    private var nextRequestID = 1
    private var pending: [Int: Pending] = [:]

    private var targets: [String: (type: String, url: String)] = [:]
    private var attaching: Set<String> = []
    private var pages: [String: Page] = [:]          // by sessionId
    private var emulationLogged: Set<String> = []    // targetIds
    private var tickInFlight = false

    private var current: RegionSnapshot?             // queue-confined copy
    private var lastTargetIdentity = ""
    private var loggedBoundsCheck = false

    private var sequence: TouchSequence = .idle
    private var previousIDs: Set<Int> = []
    private var lastPoints: [Int: TouchPoint] = [:]   // last position of each finger down

    private var lastErrorLog: UInt64 = 0
    private var suppressedErrors = 0

    private init() {}

    // MARK: Lifecycle

    /// Idempotent.
    func start() {
        queue.async { [self] in
            guard reconnectTimer == nil else { return }
            delegate.onOpen = { [weak self] task in self?.socketOpened(task) }
            delegate.onEnd = { [weak self] task, why in self?.socketEnded(task, why) }

            let r = DispatchSource.makeTimerSource(queue: queue)
            r.schedule(deadline: .now(), repeating: 2.0, leeway: .milliseconds(100))
            r.setEventHandler { [weak self] in self?.connectIfNeeded() }
            reconnectTimer = r
            r.resume()

            let g = DispatchSource.makeTimerSource(queue: queue)
            g.schedule(deadline: .now() + 0.25, repeating: 0.25, leeway: .milliseconds(20))
            g.setEventHandler { [weak self] in self?.geometryTick() }
            geometryTimer = g
            g.resume()
        }
    }

    private func configuredPort() -> Int {
        let p = UserDefaults.standard.integer(forKey: "chromeDebugPort")
        return (p > 0 && p <= 65535) ? p : 9222
    }

    private func connectIfNeeded() {
        guard state == .idle else { return }
        let port = configuredPort()
        guard let url = URL(string: "http://127.0.0.1:\(port)/json/version") else { return }
        state = .probing
        let gen = generation
        httpSession.dataTask(with: url) { [weak self] data, _, _ in
            guard let self else { return }
            self.queue.async {
                guard self.state == .probing, self.generation == gen else { return }
                guard let data,
                      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let ws = obj["webSocketDebuggerUrl"] as? String,
                      let comps = URLComponents(string: ws),
                      comps.path.hasPrefix("/devtools/browser/") else {
                    self.state = .idle
                    if self.loggedWaitingForPort != port {
                        self.loggedWaitingForPort = port
                        Log.info("chrome-touch: waiting for Chrome on 127.0.0.1:\(port) (--remote-debugging-port)")
                    }
                    return
                }
                // T10: ignore whatever host Chrome advertises; loopback only.
                var local = URLComponents()
                local.scheme = "ws"
                local.host = "127.0.0.1"
                local.port = port
                local.path = comps.path
                guard let wsURL = local.url else { self.state = .idle; return }
                self.connectedPort = port
                self.openSocket(wsURL)
            }
        }.resume()
    }

    private func openSocket(_ url: URL) {
        generation += 1
        state = .connecting
        let task = wsSession.webSocketTask(with: url)
        task.maximumMessageSize = 32 * 1024 * 1024
        socket = task
        task.resume()
        receiveLoop(task, generation)
    }

    private func socketOpened(_ task: URLSessionTask) {
        guard task === socket, state == .connecting else { return }
        let gen = generation
        send("Target.setDiscoverTargets", ["discover": true]) { [weak self] result in
            guard let self, self.generation == gen, self.state == .connecting else { return }
            switch result {
            case .failure(let e):
                Log.info("chrome-touch: setDiscoverTargets failed: \(e.message)")
                self.teardown("setDiscoverTargets failed")
            case .success:
                self.state = .connected
                self.setConnected(true)
                self.loggedWaitingForPort = -1
                Log.info("chrome-touch: connected to Chrome on 127.0.0.1:\(self.connectedPort)")
                self.send("Target.getTargets") { [weak self] result in
                    guard let self, self.generation == gen else { return }
                    if case .success(let r) = result,
                       let infos = r["targetInfos"] as? [[String: Any]] {
                        for info in infos { self.noteTarget(info) }
                    }
                }
            }
        }
    }

    private func socketEnded(_ task: URLSessionTask, _ why: String) {
        guard task === socket else { return }
        teardown(why)
    }

    private func setConnected(_ value: Bool) {
        lock.lock(); _connected = value; lock.unlock()
    }

    private func teardown(_ why: String) {
        guard state != .idle else { return }
        let wasConnected = state == .connected
        generation += 1
        state = .idle
        socket?.cancel(with: .goingAway, reason: nil)
        socket = nil
        setConnected(false)
        let failed = pending
        pending = [:]
        for (_, p) in failed { p.completion(.failure(CDPError(message: "disconnected"))) }
        targets = [:]; attaching = []; pages = [:]; emulationLogged = []
        tickInFlight = false
        lastTargetIdentity = ""
        loggedBoundsCheck = false
        if case .active = sequence { sequence = .rejected }
        previousIDs = []
        if wasConnected { Log.info("chrome-touch: disconnected from Chrome (\(why))") }
        publish(nil)
    }

    // MARK: CDP transport

    private func receiveLoop(_ task: URLSessionWebSocketTask, _ gen: Int) {
        task.receive { [weak self] result in
            guard let self else { return }
            self.queue.async {
                guard self.generation == gen, task === self.socket else { return }
                switch result {
                case .failure(let e):
                    self.teardown("receive failed: \(e.localizedDescription)")
                case .success(let message):
                    switch message {
                    case .string(let s): self.handle(Data(s.utf8))
                    case .data(let d): self.handle(d)
                    @unknown default: break
                    }
                    self.receiveLoop(task, gen)
                }
            }
        }
    }

    /// With a nil `completion`, failures are logged (throttled).
    private func send(_ method: String, _ params: [String: Any] = [:], session: String? = nil,
                      completion: ((Result<[String: Any], CDPError>) -> Void)? = nil) {
        guard let socket else {
            completion?(.failure(CDPError(message: "not connected")))
            return
        }
        let id = nextRequestID
        nextRequestID += 1
        var msg: [String: Any] = ["id": id, "method": method, "params": params]
        if let session { msg["sessionId"] = session }
        guard let data = try? JSONSerialization.data(withJSONObject: msg),
              let text = String(data: data, encoding: .utf8) else {
            completion?(.failure(CDPError(message: "encode failed")))
            return
        }
        let handler = completion ?? { [weak self] result in
            if case .failure(let e) = result { self?.logThrottled("\(method): \(e.message)") }
        }
        pending[id] = Pending(completion: handler,
                              deadline: DispatchTime.now().uptimeNanoseconds + 1_000_000_000)
        let gen = generation
        socket.send(.string(text)) { [weak self] error in
            guard let error, let self else { return }
            self.queue.async {
                guard self.generation == gen, let p = self.pending.removeValue(forKey: id) else { return }
                p.completion(.failure(CDPError(message: "send failed: \(error.localizedDescription)")))
            }
        }
    }

    private func logThrottled(_ text: String) {
        let now = DispatchTime.now().uptimeNanoseconds
        if now - lastErrorLog >= 2_000_000_000 {
            let extra = suppressedErrors > 0 ? " (+\(suppressedErrors) similar suppressed)" : ""
            suppressedErrors = 0
            lastErrorLog = now
            Log.info("chrome-touch: CDP error \(text)\(extra)")
        } else {
            suppressedErrors += 1
        }
    }

    private func sweepTimeouts() {
        guard !pending.isEmpty else { return }
        let now = DispatchTime.now().uptimeNanoseconds
        let expired = pending.filter { $0.value.deadline <= now }
        for (id, p) in expired {
            pending.removeValue(forKey: id)
            p.completion(.failure(CDPError(message: "timeout")))
        }
    }

    private func handle(_ data: Data) {
        guard let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        if let id = (obj["id"] as? NSNumber)?.intValue {
            guard let p = pending.removeValue(forKey: id) else { return }
            if let err = obj["error"] as? [String: Any] {
                p.completion(.failure(CDPError(message: (err["message"] as? String) ?? "error")))
            } else {
                p.completion(.success((obj["result"] as? [String: Any]) ?? [:]))
            }
            return
        }
        guard let method = obj["method"] as? String else { return }
        let params = (obj["params"] as? [String: Any]) ?? [:]
        switch method {
        case "Target.targetCreated", "Target.targetInfoChanged":
            if let info = params["targetInfo"] as? [String: Any] { noteTarget(info) }
        case "Target.targetDestroyed":
            if let tid = params["targetId"] as? String { targets[tid] = nil; attaching.remove(tid) }
        case "Target.attachedToTarget":
            if let sid = params["sessionId"] as? String,
               let info = params["targetInfo"] as? [String: Any],
               let tid = info["targetId"] as? String {
                noteTarget(info)
                sessionAttached(sessionId: sid, targetId: tid)
            }
        case "Target.detachedFromTarget":
            if let sid = params["sessionId"] as? String, let page = pages.removeValue(forKey: sid) {
                attaching.remove(page.targetId)
                emulationLogged.remove(page.targetId)
            }
        default: break
        }
    }

    // MARK: Targets and sessions

    private func attachable(type: String, url: String) -> Bool {
        type == "page" && !url.hasPrefix("devtools://")
    }

    private func noteTarget(_ info: [String: Any]) {
        guard let tid = info["targetId"] as? String, let type = info["type"] as? String else { return }
        let url = (info["url"] as? String) ?? ""
        targets[tid] = (type, url)
        if let page = pages.values.first(where: { $0.targetId == tid }) { page.url = url }
        guard attachable(type: type, url: url), state == .connected || state == .connecting,
              !attaching.contains(tid), !pages.values.contains(where: { $0.targetId == tid }) else { return }
        attaching.insert(tid)
        let gen = generation
        send("Target.attachToTarget", ["targetId": tid, "flatten": true]) { [weak self] result in
            guard let self, self.generation == gen else { return }
            switch result {
            case .success(let r):
                if let sid = r["sessionId"] as? String { self.sessionAttached(sessionId: sid, targetId: tid) }
            case .failure(let e):
                self.attaching.remove(tid)
                self.logThrottled("attach \(tid): \(e.message)")
            }
        }
    }

    private func sessionAttached(sessionId: String, targetId: String) {
        attaching.remove(targetId)
        guard pages[sessionId] == nil else { return }
        // A browser-level attach event can be for a non-page target.
        if let t = targets[targetId], !attachable(type: t.type, url: t.url) { return }
        let url = targets[targetId]?.url ?? ""
        pages[sessionId] = Page(targetId: targetId, sessionId: sessionId, url: url)
        let gen = generation
        send("Emulation.setTouchEmulationEnabled", ["enabled": true, "maxTouchPoints": 10],
             session: sessionId) { [weak self] result in
            guard let self, self.generation == gen else { return }
            switch result {
            case .success:
                if self.emulationLogged.insert(targetId).inserted {
                    let u = self.pages[sessionId]?.url ?? url
                    Log.info("chrome-touch: touch emulation on for \(u); reload the page if it was already open")
                }
            case .failure(let e):
                self.logThrottled("touch emulation \(url): \(e.message)")
            }
        }
    }

    // MARK: Geometry

    private static let probe = "({v:document.visibilityState,iw:innerWidth,ih:innerHeight,dpr:devicePixelRatio})"

    private func geometryTick() {
        sweepTimeouts()
        guard state == .connected, !tickInFlight else { return }
        let list = Array(pages.values)
        if list.isEmpty {
            finishTick()
            return
        }
        tickInFlight = true
        let gen = generation
        var remaining = list.count * 2
        var results: [String: Geometry] = [:]
        func done() {
            remaining -= 1
            if remaining == 0 {
                guard generation == gen else { return }
                for p in list where pages[p.sessionId] != nil {
                    p.geometry = results[p.sessionId] ?? Geometry()
                }
                tickInFlight = false
                finishTick()
            }
        }
        for page in list {
            let sid = page.sessionId
            results[sid] = Geometry()
            send("Runtime.evaluate", ["expression": Self.probe, "returnByValue": true], session: sid) { result in
                if case .success(let r) = result,
                   let res = r["result"] as? [String: Any],
                   let v = res["value"] as? [String: Any] {
                    var g = results[sid] ?? Geometry()
                    g.visible = (v["v"] as? String) == "visible"
                    g.iw = (v["iw"] as? NSNumber)?.doubleValue ?? 0
                    g.ih = (v["ih"] as? NSNumber)?.doubleValue ?? 0
                    g.dpr = (v["dpr"] as? NSNumber)?.doubleValue ?? 1
                    g.haveViewport = g.iw > 0 && g.ih > 0 && g.dpr > 0
                    results[sid] = g
                }
                done()
            }
            send("Browser.getWindowForTarget", ["targetId": page.targetId]) { result in
                if case .success(let r) = result,
                   let b = r["bounds"] as? [String: Any],
                   let l = (b["left"] as? NSNumber)?.doubleValue,
                   let t = (b["top"] as? NSNumber)?.doubleValue,
                   let w = (b["width"] as? NSNumber)?.doubleValue,
                   let h = (b["height"] as? NSNumber)?.doubleValue {
                    var g = results[sid] ?? Geometry()
                    g.windowId = (r["windowId"] as? NSNumber)?.intValue
                    g.bounds = CGRect(x: l, y: t, width: w, height: h)
                    g.windowState = (b["windowState"] as? String) ?? "normal"
                    results[sid] = g
                }
                done()
            }
        }
    }

    private func frontToBackWindows() -> [CGWin] {
        guard let raw = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                   kCGNullWindowID) as? [[String: Any]] else { return [] }
        return raw.compactMap { d in
            guard let bd = d[kCGWindowBounds as String] as? [String: Any],
                  let rect = CGRect(dictionaryRepresentation: bd as CFDictionary) else { return nil }
            return CGWin(number: (d[kCGWindowNumber as String] as? NSNumber)?.intValue ?? -1,
                         pid: pid_t((d[kCGWindowOwnerPID as String] as? NSNumber)?.intValue ?? 0),
                         owner: (d[kCGWindowOwnerName as String] as? String) ?? "",
                         layer: (d[kCGWindowLayer as String] as? NSNumber)?.intValue ?? 0,
                         alpha: (d[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 1,
                         bounds: rect)
        }
    }

    private func isChrome(_ owner: String) -> Bool {
        owner.contains("Chrome") || owner.contains("Chromium")
    }

    private func approxEqual(_ a: CGRect, _ b: CGRect, tolerance tol: CGFloat = 4) -> Bool {
        abs(a.minX - b.minX) <= tol && abs(a.minY - b.minY) <= tol
            && abs(a.width - b.width) <= tol && abs(a.height - b.height) <= tol
    }

    /// Backing pixels per point for the display under `point`. Equivalent to
    /// NSScreen.backingScaleFactor (HiDPI mode: pixel width = 2 x point
    /// width) but safe off the main thread.
    private func backingScale(at point: CGPoint) -> Double {
        var id: CGDirectDisplayID = 0
        var count: UInt32 = 0
        if CGGetDisplaysWithPoint(point, 1, &id, &count) == .success, count > 0,
           let mode = CGDisplayCopyDisplayMode(id), mode.width > 0 {
            return Double(mode.pixelWidth) / Double(mode.width)
        }
        return 2
    }

    private func finishTick() {
        let windows = frontToBackWindows()
        let me = getpid()
        let candidates = pages.values.filter {
            $0.geometry.visible && $0.geometry.haveViewport && $0.geometry.windowState != "minimized"
                && $0.geometry.bounds != nil
        }
        var snapshot: RegionSnapshot?
        search: for (index, w) in windows.enumerated() {
            guard isChrome(w.owner), w.layer == 0, w.pid != me else { continue }
            for page in candidates {
                guard let bounds = page.geometry.bounds, approxEqual(bounds, w.bounds) else { continue }
                let g = page.geometry
                let scale = backingScale(at: CGPoint(x: bounds.midX, y: bounds.midY))
                let vw = g.iw * g.dpr / scale
                let vh = g.ih * g.dpr / scale
                // Left-aligned, bottom-aligned (see the class comment).
                let viewport = CGRect(x: bounds.minX, y: bounds.minY + bounds.height - vh,
                                      width: vw, height: vh)
                let clipped = viewport.intersection(bounds)
                let exclude = windows[..<index].filter {
                    $0.layer >= 0 && $0.alpha > 0 && $0.bounds.width > 1 && $0.bounds.height > 1
                        && $0.pid != me
                }.map(\.bounds)
                snapshot = RegionSnapshot(viewport: clipped.isNull ? nil : clipped,
                                          origin: viewport.origin, exclude: exclude,
                                          windowNumber: w.number, ownerPID: w.pid,
                                          sessionId: page.sessionId, scale: scale, dpr: g.dpr,
                                          url: page.url)
                if !loggedBoundsCheck {
                    loggedBoundsCheck = true
                    Log.info("chrome-touch: CDP window bounds \(fmt(bounds)) match CG window bounds \(fmt(w.bounds)); treating CDP bounds as global CG points")
                }
                break search
            }
        }
        if snapshot == nil, !loggedBoundsCheck, !candidates.isEmpty {
            loggedBoundsCheck = true
            let cg = windows.filter { isChrome($0.owner) && $0.layer == 0 }.map { fmt($0.bounds) }
            let cdp = candidates.compactMap { $0.geometry.bounds }.map(fmt)
            Log.info("chrome-touch: no CG Chrome window matches CDP window bounds \(cdp); CG Chrome windows \(cg). Coordinate assumption wrong?")
        }
        let identity = snapshot.map { "\($0.windowNumber) \($0.sessionId)" } ?? "none"
        if identity != lastTargetIdentity {
            lastTargetIdentity = identity
            let detail = snapshot.map { "\($0.url) viewport \($0.viewport.map(fmt) ?? "-")" } ?? "none"
            Log.info("chrome-touch: target window \(detail)")
        }
        publish(snapshot)
    }

    private func fmt(_ r: CGRect) -> String {
        "(\(Int(r.minX.rounded())),\(Int(r.minY.rounded())) \(Int(r.width.rounded()))x\(Int(r.height.rounded())))"
    }

    private func publish(_ snapshot: RegionSnapshot?) {
        let changed = snapshot?.key != current?.key
        current = snapshot
        guard changed else { return }
        lock.lock()
        _regions = snapshot
        let callback = _onRegionsChanged
        lock.unlock()
        if let callback { DispatchQueue.main.async(execute: callback) }
    }

    // MARK: Touch dispatch

    /// A sequence is accepted or rejected as a whole at its first frame.
    @discardableResult
    func dispatch(phase: String, points: [TouchPoint]) -> Bool {
        queue.sync { dispatchOnQueue(phase: phase, points: points) }
    }

    private func dispatchOnQueue(phase: String, points: [TouchPoint]) -> Bool {
        if points.isEmpty {
            defer { sequence = .idle; previousIDs = []; lastPoints = [:] }
            guard case .active(let target) = sequence, pages[target.sessionId] != nil else { return false }
            sendTouch(type: phase == "cancelled" ? "touchCancel" : "touchEnd", points: [], target: target)
            return true
        }

        let target: SequenceTarget
        switch sequence {
        case .rejected:
            return false
        case .idle:
            switch acceptSequence(at: points[0].location) {
            case .failure(let reason):
                sequence = .rejected
                Log.info("chrome-touch: touch sequence rejected: \(reason.message)")
                if state == .connected, !tickInFlight { geometryTick() }   // regions were stale
                return false
            case .success(let accepted):
                target = accepted.target
                sequence = .active(accepted.target)
                previousIDs = []
                lastPoints = [:]
                let pid = accepted.pid
                DispatchQueue.main.async {
                    if NSWorkspace.shared.frontmostApplication?.processIdentifier != pid {
                        NSRunningApplication(processIdentifier: pid)?.activate()
                    }
                }
            }
        case .active(let t):
            guard pages[t.sessionId] != nil else { return false }
            target = t
        }

        if phase == "cancelled" {
            sendTouch(type: "touchCancel", points: [], target: target)
            sequence = .rejected
            previousIDs = []
            lastPoints = [:]
            return true
        }
        let ids = Set(points.map(\.id))
        // Chrome ignores fingers that are missing from a touchMove (they stay
        // down), so a finger that lifted while others stay down has to be
        // released explicitly: touchEnd listing just that finger.
        let lifted = previousIDs.subtracting(ids).sorted().compactMap { lastPoints[$0] }
        if !lifted.isEmpty { sendTouch(type: "touchEnd", points: lifted, target: target) }
        let type = ids.isSubset(of: previousIDs) ? "touchMove" : "touchStart"
        previousIDs = ids
        lastPoints = Dictionary(uniqueKeysWithValues: points.map { ($0.id, $0) })
        sendTouch(type: type, points: points, target: target)
        return true
    }

    private func sendTouch(type: String, points: [TouchPoint], target: SequenceTarget) {
        let k = target.scale / target.dpr
        let list: [[String: Any]] = points.map { p in
            let r = max(1, Double(p.radius) * k)
            return ["x": (Double(p.location.x) - Double(target.origin.x)) * k,
                    "y": (Double(p.location.y) - Double(target.origin.y)) * k,
                    "id": p.id, "radiusX": r, "radiusY": r,
                    "force": min(1, max(0, p.force))]
        }
        send("Input.dispatchTouchEvent", ["type": type, "touchPoints": list], session: target.sessionId)
    }

    /// Live check at sequence start, then fixes the target for the sequence.
    private func acceptSequence(at point: CGPoint) -> Result<(target: SequenceTarget, pid: pid_t), CDPError> {
        guard state == .connected else { return .failure(CDPError(message: "Chrome not connected")) }
        guard let snap = current, let viewport = snap.viewport else {
            return .failure(CDPError(message: "no debug-Chrome tab on screen"))
        }
        guard viewport.contains(point) else {
            return .failure(CDPError(message: "touch at (\(Int(point.x)),\(Int(point.y))) is outside the tab viewport \(fmt(viewport)) (stale regions)"))
        }
        let me = getpid()
        let top = frontToBackWindows().first {
            $0.layer >= 0 && $0.alpha > 0 && $0.pid != me && $0.bounds.width > 1 && $0.bounds.height > 1
                && $0.bounds.contains(point)
        }
        guard let top, top.number == snap.windowNumber else {
            let who = top.map { "\($0.owner) window \(fmt($0.bounds))" } ?? "nothing"
            return .failure(CDPError(message: "topmost window under the touch is \(who), not the debug-Chrome window"))
        }
        return .success((SequenceTarget(sessionId: snap.sessionId, origin: snap.origin,
                                        scale: snap.scale, dpr: snap.dpr), snap.ownerPID))
    }
}
