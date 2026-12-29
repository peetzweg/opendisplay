import Foundation

// Screen Sharing drops digitizer input briefly after host pointer activity.
// Commit to one output path per tap. Never retry a forwarded touch.
struct TapRouter {
    enum Output: Equatable { case native, wait, click, discard }
    private var candidate: (point: TouchContact, time: TimeInterval)?

    // Pass only frames validated by TouchSequence.
    mutating func route(_ frame: [TouchContact], now: TimeInterval, pointerAge: TimeInterval,
                        width: Double, height: Double) -> Output {
        guard frame.count == 1, let p = frame.first else {
            candidate = nil
            return .native
        }
        // The agent ignores touch for about two seconds after a pointer
        // report. Allow half a second for event clock granularity.
        if p.phase == .down && pointerAge < 2.5 {
            candidate = (p, now)
            return .wait
        }
        guard let start = candidate else { return .native }
        let distance = hypot((p.x - start.point.x) * width, (p.y - start.point.y) * height)
        if p.phase == .held && distance <= 10 && now - start.time <= 0.35 { return .wait }
        candidate = nil
        if p.phase == .held { return .native }
        guard p.phase == .up, distance <= 10, now - start.time <= 0.35 else { return .discard }
        return .click
    }
}
