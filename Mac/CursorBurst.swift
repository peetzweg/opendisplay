import AppKit

/// WindowServer can deliver several distinct mouse positions at once during
/// shake-to-locate. Replay only a short, current segment, never a FIFO backlog.
struct CursorBurst {
    private var path: [CGPoint] = []
    private var began = 0.0
    private var duration = 0.0
    private var drawn: CGPoint?
    private var lastChange = -1.0
    private var lastActual: CGPoint?
    private var direction = CGPoint.zero
    private var lastSlowUpdate = -1.0
    private var lastBatch = -1.0
    private var batchPeriod = 0.0
    private(set) var bursts = 0

    mutating func next(_ actual: CGPoint, points: [CGPoint], at now: Double,
                       dragging: Bool, bounds: CGRect) -> CGPoint? {
        guard !dragging else {
            path.removeAll()
            drawn = nil
            lastActual = nil
            lastBatch = -1
            batchPeriod = 0
            lastSlowUpdate = -1
            return nil
        }
        if lastActual != actual {
            let dt = now - lastChange
            let old = lastActual
            lastActual = actual
            lastChange = now
            let deadline = began + duration
            let continuing = !path.isEmpty && dt < 0.011 && deadline > now + 0.003
            let unfinished = continuing ? path : []
            path.removeAll(keepingCapacity: true)
            defer { if path.isEmpty { drawn = actual } }
            guard let old, let start = drawn, bounds.contains(start), dt > 0, dt < 0.045
            else { direction = .zero; return nil }
            let delta = CGPoint(x: actual.x - old.x, y: actual.y - old.y)
            let previous = direction
            direction = delta
            let distance = hypot(delta.x, delta.y)
            // Keep pacing through a short transition back to individually
            // delivered moves. A steady device never enters this window.
            let recovering = lastBatch >= 0 && now - lastSlowUpdate < 0.040 && batchPeriod >= 0.013
            if dt >= 0.011 { lastSlowUpdate = now }
            guard continuing || dt >= 0.011 || recovering,
                  distance >= 0.25, distance < 240,
                  previous.x * delta.x + previous.y * delta.y > 0 else {
                lastBatch = -1
                return nil
            }
            // Never replay a point behind the current direction or on another display.
            let dx = actual.x - start.x, dy = actual.y - start.y
            let length = dx * dx + dy * dy
            guard length >= 0.75 * 0.75 else { return nil }
            var candidate = [start]
            var progress = 0.0
            for p in (unfinished + points.suffix(6)) where p != actual && bounds.contains(p) {
                let along = (p.x - start.x) * dx + (p.y - start.y) * dy
                let across = abs((p.x - start.x) * dy - (p.y - start.y) * dx)
                if along > progress, along < length, across < length * 0.35 {
                    candidate.append(p)
                    progress = along
                }
            }
            // A late event tap may miss the sampler tick that saw the
            // endpoint. Bridge the observed segment instead of jumping.
            guard candidate.count > 1 || continuing || recovering ||
                  (dt >= 0.016 && (points.isEmpty || points.contains(actual))) else { return nil }
            path = [start] + candidate.dropFirst().suffix(6) + [actual]
            began = now - 0.004
            if continuing {
                // A second piece of the same batch must neither snap straight
                // to its endpoint nor extend the original playback deadline.
                duration = deadline - began
            } else {
                let interval = now - lastBatch
                let period = interval > 0.011 && interval < 0.045 ? interval : dt
                batchPeriod = interval > 0 && interval < 0.045
                    ? batchPeriod * 0.45 + period * 0.55 : period
                lastBatch = now
                duration = min(0.028, max(dt, batchPeriod, recovering ? 0.016 : 0))
                bursts += 1
            }
        }
        guard path.count > 1 else { return nil }
        let t = (now - began) / duration
        guard t >= 0, t < 1 else {
            path.removeAll(keepingCapacity: true)
            drawn = actual
            return actual
        }
        // Advance by distance, so clustered event locations within a
        // burst cannot compress most of the motion into a single frame.
        var span = 0.0
        for i in 1..<path.count {
            span += hypot(path[i].x - path[i-1].x, path[i].y - path[i-1].y)
        }
        var remaining = span * t
        var p = actual
        for i in 1..<path.count {
            let a = path[i-1], b = path[i]
            let dx = b.x - a.x, dy = b.y - a.y
            let length = hypot(dx, dy)
            if length > 0, remaining <= length {
                p = CGPoint(x: a.x + dx * remaining / length, y: a.y + dy * remaining / length)
                break
            }
            remaining -= length
        }
        drawn = p
        return p
    }
}

extension SenderTransport {
    func cursorOptions(wifi: Bool, smoothing: Bool, wireless: Bool, separate: Bool) -> CursorPipeline {
        switch self {
        case .usb: return CursorPipeline(trackSources: separate, smoothMotion: smoothing)
        case .tcp: return CursorPipeline(smoothMotion: wifi && smoothing && wireless)
        case .accessory: return CursorPipeline()
        }
    }
}
