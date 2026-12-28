import Foundation

/// Continuously count intervals instead of reporting only the last second
/// of each five-second window. Compare elapsed times, never absolute clocks.
struct DeliveryTiming {
    private var previous: (cap: Double, sent: Double, arrival: Double)?
    private var frames = 0
    private var active = 0
    private var gaps = 0
    private var worst = 0.0
    private var extra = 0.0
    private var largest = 0
    private var cutDelay = 0.0
    private var cuts = 0
    private var sinceCut = 0.0
    private var cutGap = 0.0
    private var work = 0.0
    private var first = 0.0
    private var started: Double?
    private var previousSize = 0

    init(started: Double? = nil) { self.started = started }

    mutating func record(cap: Double?, sent: Double?, arrival: Double, bytes: Int, processing: Double) {
        if let started {
            first = max(0, arrival - started)
            self.started = nil
        }
        frames += 1
        work = max(work, processing)
        largest = max(largest, bytes)
        guard let cap, let sent, cap.isFinite, sent.isFinite else { previous = nil; return }
        defer {
            previous = (cap, sent, arrival)
            previousSize = bytes
        }
        guard let last = previous else { return }
        let source = cap - last.cap
        let elapsed = arrival - last.arrival
        let emit = sent - last.sent
        guard source >= 0, emit >= 0, elapsed >= 0 else { return }
        // A large step in encoded size approximates a cut. Measure incremental
        // transport + receiver delay even after a static screen, independently
        // of the time the source spent idle.
        if bytes >= 200_000 && bytes > previousSize * 2 {
            cuts += 1
            sinceCut = arrival + 250
            if abs(elapsed - emit) < 1000 { cutDelay = max(cutDelay, elapsed - emit) }
        }
        guard source <= 20 else { return }
        active += 1
        worst = max(worst, elapsed)
        extra = max(extra, elapsed - emit)
        if elapsed >= 25 { gaps += 1 }
        if arrival <= sinceCut { cutGap = max(cutGap, elapsed) }
    }

    mutating func report() -> [String: Int] {
        let data = ["frames":frames, "active":active, "over25":gaps, "maxGap":Int(worst.rounded()),
                    "added":Int(extra.rounded()), "large":largest, "cuts":cuts,
                    "cutAdded":Int(cutDelay.rounded()), "cutGap":Int(cutGap.rounded()),
                    "workUs":Int((work * 1000).rounded()), "firstMs":Int(first.rounded())]
        frames = 0; active = 0; gaps = 0; largest = 0; cuts = 0
        worst = 0; extra = 0; cutDelay = 0; cutGap = 0; work = 0; first = 0
        return data
    }
}
