import Foundation
import QuartzCore

/// iPad-side bookkeeping for the Pencil-to-glass probe (Shared/PencilProbe.swift).
/// Debug tooling: with no `-pencilProbe` launch argument `mode` is `.off`, and
/// the receiver never touches the rest.
///
/// Called from main (the generator), the receiver's `queue` (presented
/// bookkeeping) and the decoder / Metal threads, so all state sits behind one
/// lock. NSLock rather than OSAllocatedUnfairLock: Shared also builds for
/// macOS 12.
final class PencilProbeTracker {
    enum Mode: String {
        case off, synthetic, real
    }

    let mode: Mode
    var isOn: Bool { mode != .off }

    /// What the iPad knows about a real Pencil sample (`-pencilProbe real`).
    struct PenSample {
        let phase: String
        /// Normalised position (0...1, as on the wire).
        let x: Double
        let y: Double
        /// `UITouch.timestamp`: when UIKit measured (or, if `predicted`,
        /// expects) the sample.
        let touchTime: TimeInterval
        let predicted: Bool
        /// Whether prediction was on for this sample's stroke.
        let strokePredicts: Bool
    }

    private struct Sample {
        let seq: UInt64
        let id: UInt16
        /// Start of the sample's latency: its touch time for a real sample,
        /// else the time it was sent.
        let sentAt: CFTimeInterval
        let sentWallMs: Double
        let predicted: Bool
        let strokePredicts: Bool
    }

    private struct Point {
        let t: TimeInterval
        let x: Double
        let y: Double
    }

    private let lock = NSLock()
    private static let maxOutstanding = 4096
    private static let maxShown = 256

    private var nextSeq: UInt64 = 0
    private var outstanding: [Sample] = []

    // Decode side.
    private var canvasSeen = false
    private var consecutiveUnreadable = 0
    /// captureMs of a frame that shows a sample id -> that id, until presented.
    private var shown: [Double: UInt16] = [:]
    private var shownOrder: [Double] = []

    // 5 s window.
    private var sent = 0
    private var matched = 0
    private var lost = 0
    private var unread = 0
    private var violations = 0
    private var penToGlass: [Double] = []
    private var sendToCapture: [Double] = []
    /// Sent->glass of only the newest sample each presented frame credited.
    private var newestToGlass: [Double] = []
    private var realDropped = 0

    // Real mode: delivery delay and the prediction A/B / error measures.
    private static let maxHistory = 512
    private static let maxPendingPredicted = 64
    private static let maxErrors = 8192
    private var deliver: [Double] = []
    private var glassPredOn: [Double] = []
    private var glassPredOff: [Double] = []
    /// The newest sample each presented frame shows, split by its stroke's
    /// prediction: how far the drawn tip trails the pen, which is what
    /// prediction changes (per-sample latency of the real samples doesn't).
    private var newestPredOn: [Double] = []
    private var newestPredOff: [Double] = []
    /// How far ahead of the newest real sample each prediction reached (ms).
    private var predAhead: [Double] = []
    private var predErrors: [Double] = []
    /// Real pen-down samples of the current stroke, in time order.
    private var history: [Point] = []
    /// Predicted samples still waiting for a real sample past their time.
    private var pendingPredicted: [Point] = []
    /// Size of the video view in points (set by the view; errors are in pt).
    private var pointSize = CGSize.zero
    private let alternates = PencilProbe.predictAlternates

    init() {
        let raw = UserDefaults.standard.string(forKey: PencilProbe.defaultsKey)
        mode = raw.flatMap { Mode(rawValue: $0.lowercased()) } ?? .off
    }

    /// Records a Pencil sample about to be sent and returns its wire id
    /// (low 16 bits of a monotonic sequence, skipping 0).
    func register(sentAt: CFTimeInterval, sentWallMs: Double, pen: PenSample? = nil) -> UInt16 {
        lock.lock(); defer { lock.unlock() }
        nextSeq += 1
        var id = UInt16(truncatingIfNeeded: nextSeq)
        if id == PencilProbe.readyID {
            nextSeq += 1
            id = UInt16(truncatingIfNeeded: nextSeq)
        }
        outstanding.append(Sample(seq: nextSeq, id: id, sentAt: pen?.touchTime ?? sentAt,
                                  sentWallMs: sentWallMs, predicted: pen?.predicted ?? false,
                                  strokePredicts: pen?.strokePredicts ?? false))
        sent += 1
        if let pen { notePen(pen, sentAt: sentAt) }
        if outstanding.count > Self.maxOutstanding {
            let drop = outstanding.count - Self.maxOutstanding
            outstanding.removeFirst(drop)
            lost += drop
        }
        return id
    }

    /// The video view's size in points, for the prediction error.
    func setPointSize(_ size: CGSize) {
        lock.lock(); defer { lock.unlock() }
        pointSize = size
    }

    /// Caller holds the lock.
    private func notePen(_ pen: PenSample, sentAt: CFTimeInterval) {
        if !pen.predicted {
            // UITouch.timestamp is seconds since boot, the same base as
            // CACurrentMediaTime (both mach absolute time, neither counts
            // sleep), so this is how long UIKit took to hand the sample over.
            // A few ms is expected; negative or hundreds of ms means the base
            // is wrong.
            deliver.append((sentAt - pen.touchTime) * 1000)
        }
        let point = Point(t: pen.touchTime, x: pen.x, y: pen.y)
        if pen.predicted {
            if let last = history.last { predAhead.append((pen.touchTime - last.t) * 1000) }
            pendingPredicted.append(point)
            if pendingPredicted.count > Self.maxPendingPredicted { pendingPredicted.removeFirst() }
            return
        }
        if pen.phase == "down" {
            // A new stroke: nothing from the last one brackets its samples.
            history.removeAll(keepingCapacity: true)
            pendingPredicted.removeAll(keepingCapacity: true)
        }
        history.append(point)
        if history.count > Self.maxHistory { history.removeFirst(history.count - Self.maxHistory) }
        resolvePredicted()
        if pen.phase == "up" { pendingPredicted.removeAll(keepingCapacity: true) }
    }

    /// Caller holds the lock. Scores each predicted sample that real samples
    /// now bracket: distance (pt) between where it was predicted and where the
    /// pen really was at that time, interpolated between the two real samples.
    private func resolvePredicted() {
        guard let newest = history.last, pointSize.width > 0 else { return }
        var still: [Point] = []
        for p in pendingPredicted {
            guard p.t <= newest.t else { still.append(p); continue }
            // First real sample at or after the predicted time; the one before it.
            guard let bi = history.firstIndex(where: { $0.t >= p.t }), bi > 0 || history[0].t == p.t else { continue }
            let b = history[bi]
            let a = bi > 0 ? history[bi - 1] : b
            let f = b.t > a.t ? (p.t - a.t) / (b.t - a.t) : 0
            let tx = a.x + (b.x - a.x) * f
            let ty = a.y + (b.y - a.y) * f
            let dx = (p.x - tx) * Double(pointSize.width)
            let dy = (p.y - ty) * Double(pointSize.height)
            if predErrors.count < Self.maxErrors { predErrors.append((dx * dx + dy * dy).squareRoot()) }
        }
        pendingPredicted = still
    }

    /// Once per decoded frame, with the barcode read from it (nil = unreadable).
    func noteDecoded(id: UInt16?, captureMs: Double?) {
        lock.lock(); defer { lock.unlock() }
        guard let id else {
            unread += 1
            consecutiveUnreadable += 1
            return
        }
        consecutiveUnreadable = 0
        canvasSeen = true
        // Every frame showing a sample id is remembered, not only the first
        // one: the renderer drops a frame that a newer one replaces before it
        // is drawn, and the next frame with the same id must still credit the
        // sample. A frame whose id was already credited finds nothing left.
        guard id != PencilProbe.readyID, let captureMs else { return }
        shown[captureMs] = id
        shownOrder.append(captureMs)
        if shownOrder.count > Self.maxShown {
            shown.removeValue(forKey: shownOrder.removeFirst())
        }
    }

    /// Called when a frame reaches the glass. `presentedTime` is on the iPad's
    /// CACurrentMediaTime base, like `sentAt`; `presentedWallMs` is the same
    /// instant in iPad wall-clock ms; `clockOffsetMs` is Mac wall minus iPad
    /// wall (nil until synced).
    func notePresented(presentedTime: CFTimeInterval, captureMs: Double,
                       presentedWallMs: Double, clockOffsetMs: Double?) {
        lock.lock(); defer { lock.unlock() }
        guard let id = shown.removeValue(forKey: captureMs) else { return }
        if let i = shownOrder.firstIndex(of: captureMs) { shownOrder.remove(at: i) }
        guard let newest = outstanding.lastIndex(where: { $0.id == id }) else { return }

        // Every sample up to the one this frame shows is on the glass now. The
        // ones whose own frame was skipped are the slow ones; crediting them
        // here keeps them in the distribution.
        for sample in outstanding[...newest] {
            let ms = (presentedTime - sample.sentAt) * 1000
            penToGlass.append(ms)
            if alternates {
                if sample.strokePredicts { glassPredOn.append(ms) } else { glassPredOff.append(ms) }
            }
        }
        matched += newest + 1
        let sample = outstanding[newest]
        newestToGlass.append((presentedTime - sample.sentAt) * 1000)
        if alternates {
            let ms = (presentedTime - sample.sentAt) * 1000
            if sample.strokePredicts { newestPredOn.append(ms) } else { newestPredOff.append(ms) }
        }
        outstanding.removeFirst(newest + 1)

        if let offset = clockOffsetMs {
            // Approximate: the two wall clocks agree to ~1 ms.
            sendToCapture.append(captureMs - (sample.sentWallMs + offset))
            // Pen-to-glass can never beat capture-to-glass for the same frame.
            let penMs = (presentedTime - sample.sentAt) * 1000
            let captureToGlass = presentedWallMs + offset - captureMs
            // (A predicted sample starts at a time that hasn't happened yet.)
            if !sample.predicted, penMs < captureToGlass - 2 { violations += 1 }
        }
    }

    /// A real Pencil sample kept off the wire during a synthetic run.
    func noteRealDropped() {
        lock.lock(); defer { lock.unlock() }
        realDropped += 1
    }

    /// The generator may only inject strokes while the Mac's canvas is on the stream.
    var readyToGenerate: Bool {
        lock.lock(); defer { lock.unlock() }
        return canvasSeen && consecutiveUnreadable < 10
    }

    /// The 5 s window as stats keys, then resets the window.
    func statsAndReset() -> [String: Any] {
        lock.lock(); defer { lock.unlock() }
        func r(_ v: Double) -> Double { (v * 10).rounded() / 10 }
        let mean = penToGlass.isEmpty ? 0 : penToGlass.reduce(0, +) / Double(penToGlass.count)
        // Whole 120 Hz refreshes: latency lands on this grid, so a median alone
        // can't show a sub-refresh change.
        var bins: [Int: Int] = [:]
        for ms in penToGlass { bins[Int(floor(ms / (1000.0 / 120.0))), default: 0] += 1 }
        let binText = bins.keys.sorted().map { "\($0):\(bins[$0]!)" }.joined(separator: " ")
        var out: [String: Any] = [
            "penSent": sent,
            "penMatched": matched,
            "penLost": lost,
            "penUnread": unread,
            "penViol": violations,
            "pen50": r(Self.percentile(penToGlass, 0.5)),
            "penMean": r(mean),
            "penNew50": r(Self.percentile(newestToGlass, 0.5)),
            "penBins": binText,
            "penRealDropped": realDropped,
            "pen95": r(Self.percentile(penToGlass, 0.95)),
            "penMin": r(penToGlass.min() ?? 0),
            "penMax": r(penToGlass.max() ?? 0),
            "penCap50": r(Self.percentile(sendToCapture, 0.5)),
            "penOut": outstanding.count,
            "penMode": mode.rawValue,
        ]
        if mode == .real {
            out["penDeliver50"] = r(Self.percentile(deliver, 0.5))
            out["penDeliver95"] = r(Self.percentile(deliver, 0.95))
            out["predN"] = predErrors.count
            out["predErr50"] = r(Self.percentile(predErrors, 0.5))
            out["predErr95"] = r(Self.percentile(predErrors, 0.95))
            out["predErrMax"] = r(predErrors.max() ?? 0)
            out["predAhead50"] = r(Self.percentile(predAhead, 0.5))
            out["predAhead95"] = r(Self.percentile(predAhead, 0.95))
            if alternates {
                out["penPredOn50"] = r(Self.percentile(glassPredOn, 0.5))
                out["penPredOn95"] = r(Self.percentile(glassPredOn, 0.95))
                out["penPredOnN"] = glassPredOn.count
                out["penPredOff50"] = r(Self.percentile(glassPredOff, 0.5))
                out["penPredOff95"] = r(Self.percentile(glassPredOff, 0.95))
                out["penPredOffN"] = glassPredOff.count
                out["penNewOn50"] = r(Self.percentile(newestPredOn, 0.5))
                out["penNewOn95"] = r(Self.percentile(newestPredOn, 0.95))
                out["penNewOnN"] = newestPredOn.count
                out["penNewOff50"] = r(Self.percentile(newestPredOff, 0.5))
                out["penNewOff95"] = r(Self.percentile(newestPredOff, 0.95))
                out["penNewOffN"] = newestPredOff.count
            }
        }
        sent = 0; matched = 0; lost = 0; unread = 0; violations = 0; realDropped = 0
        newestToGlass.removeAll(keepingCapacity: true)
        penToGlass.removeAll(keepingCapacity: true)
        sendToCapture.removeAll(keepingCapacity: true)
        deliver.removeAll(keepingCapacity: true)
        glassPredOn.removeAll(keepingCapacity: true)
        glassPredOff.removeAll(keepingCapacity: true)
        newestPredOn.removeAll(keepingCapacity: true)
        newestPredOff.removeAll(keepingCapacity: true)
        predAhead.removeAll(keepingCapacity: true)
        predErrors.removeAll(keepingCapacity: true)
        return out
    }

    private static func percentile(_ values: [Double], _ p: Double) -> Double {
        guard !values.isEmpty else { return 0 }
        let sorted = values.sorted()
        return sorted[min(sorted.count - 1, Int(Double(sorted.count) * p))]
    }
}
