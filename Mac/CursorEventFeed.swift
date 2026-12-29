import AppKit

/// Passive, movement-only tap. The callback and teardown both run on main.
/// The sampler consumes at most six points and drops stale samples after 12 ms.
final class CursorEventFeed {
    private let lock = NSLock()
    private var pending: [Move] = []
    private var lastStamp: UInt64 = 0
    private var updated = -1.0
    struct Move {
        let point: CGPoint
        let forwarded: Bool
    }

    private var port: CFMachPort?

    func start() {
        DispatchQueue.main.async { [weak self] in
            guard let self, self.port == nil, AXIsProcessTrusted() else { return }
            let tap = CGEvent.tapCreate(tap: .cgAnnotatedSessionEventTap,
                place: .tailAppendEventTap, options: .listenOnly,
                eventsOfInterest: CGEventMask(1) << CGEventType.mouseMoved.rawValue,
                callback: { _, type, event, data in
                    if type == .mouseMoved, let data {
                        let feed = Unmanaged<CursorEventFeed>.fromOpaque(data).takeUnretainedValue()
                        feed.record(event)
                    }
                    return Unmanaged.passUnretained(event)
                }, userInfo: Unmanaged.passUnretained(self).toOpaque())
            guard let tap else { Log.info("cursor motion tap unavailable, retaining polling"); return }
            self.port = tap
            CFRunLoopAddSource(CFRunLoopGetMain(), CFMachPortCreateRunLoopSource(nil, tap, 0), .commonModes)
            Log.info("cursor motion tap active")
        }
    }

    func stop() {
        DispatchQueue.main.async { [self] in
            if let port { CFMachPortInvalidate(port) }
            port = nil
        }
    }

    func reset() {
        lock.lock()
        defer { lock.unlock() }
        pending.removeAll(keepingCapacity: true)
        updated = -1
        lastStamp = 0
    }

    private func record(_ event: CGEvent) {
        let injected = ForwardedPointer.isForwarded(event)
        append(Move(point: event.location, forwarded: injected),
               stamp: event.timestamp, now: ProcessInfo.processInfo.systemUptime)
    }

    func append(_ move: Move, stamp: UInt64, now: Double) {
        lock.lock()
        defer { lock.unlock() }
        if stamp != 0 {
            guard stamp >= lastStamp else { return }
            lastStamp = stamp
        }
        if now - updated > 0.012 { pending.removeAll(keepingCapacity: true) }
        updated = now
        if pending.count == 6 { pending.removeFirst() }
        pending.append(move)
    }

    func take(at now: Double) -> [Move] {
        lock.lock()
        defer { lock.unlock() }
        defer { pending.removeAll(keepingCapacity: true) }
        return now - updated <= 0.012 ? pending : []
    }
}

/// Owned by one sender. Only the cursor queue touches sampling state.
struct CursorPipeline {
    struct Sample {
        var position: CGPoint
        var restart = false
        var direct = false
    }

    let trackSources: Bool
    let smoothMotion: Bool
    var enabled: Bool { trackSources || smoothMotion }

    private var sources = CursorSources()
    private var burst = CursorBurst()

    init(trackSources: Bool = false, smoothMotion: Bool = false) {
        self.trackSources = trackSources
        self.smoothMotion = smoothMotion
    }

    // Keep the negotiated route and options until the next connection.
    mutating func resetMotion() {
        sources = CursorSources()
        burst = CursorBurst()
    }

    // State is replaced on reconnect, capture restart and leaving the display.
    mutating func sample(_ actual: CGPoint, moves: [CursorEventFeed.Move],
                         now: Double, bounds: CGRect) -> Sample {
        var result = Sample(position: actual)
        if trackSources {
            for move in moves {
                sources.record(move.point, forwarded: move.forwarded, at: now)
            }
            let source = sources.take(at: now)
            result.restart = source.reset
            result.direct = source.forwarded
        }
        // Source changes invalidate the previous interpolation segment.
        if result.restart { burst = CursorBurst() }
        if result.direct { return result }

        // Presentation only affects the cursor echoed to the receiver.
        if smoothMotion {
            if moves.contains(where: { $0.forwarded }) { burst = CursorBurst() }
            guard moves.last?.forwarded != true else { return result }
            let held = CGEventSource.buttonState(.combinedSessionState, button: .left)
                || CGEventSource.buttonState(.combinedSessionState, button: .right)
                || CGEventSource.buttonState(.combinedSessionState, button: .center)
            let points = moves.reversed().prefix { !$0.forwarded }.reversed().map { $0.point }
            result.position = burst.next(actual, points: points, at: now,
                                         dragging: held, bounds: bounds) ?? actual
        }
        return result
    }
}
