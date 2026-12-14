import XCTest

/// The sender's rules for when a push at an edge of the virtual display
/// goes through to the receiving Mac's desktop (PROTOCOL.md 6.8).
final class PortalEdgeDetectorTests: XCTestCase {
    /// A virtual display above the built-in one, as macOS arranges it.
    private let bounds = CGRect(x: -400, y: -1440, width: 2560, height: 1440)
    private let builtIn = CGRect(x: 0, y: 0, width: 1512, height: 982)
    private var top: CGPoint { CGPoint(x: 900, y: bounds.minY) }
    private var right: CGPoint { CGPoint(x: bounds.maxX - 1, y: -700) }

    private func detector(_ edges: Set<PortalWire.Edge> = Set(PortalWire.Edge.allCases)) -> PortalEdgeDetector {
        var detector = PortalEdgeDetector()
        detector.edges = edges
        return detector
    }

    /// Only the two displays exist.
    private func isDesktop(_ point: CGPoint) -> Bool {
        bounds.contains(point) || builtIn.contains(point)
    }

    /// Moves of `dx`/`dy` every 8 ms at `point`; the edge crossed and when.
    private func push(_ detector: inout PortalEdgeDetector, at point: CGPoint, dx: Double = 0,
                      dy: Double = 0, moves: Int, from start: TimeInterval = 0)
        -> (edge: PortalWire.Edge, at: TimeInterval)? {
        for step in 0..<moves {
            let now = start + Double(step) * 0.008
            if let edge = detector.crossing(at: point, dx: dx, dy: dy, in: bounds, now: now,
                                            isDesktop: isDesktop) {
                return (edge, now)
            }
        }
        return nil
    }

    func testNothingCrossesWithoutAnOffer() {
        var detector = detector([])

        XCTAssertNil(push(&detector, at: right, dx: 5, moves: 100))
    }

    func testASidePushCrossesAfterAMoment() {
        var detector = detector()

        let crossed = push(&detector, at: right, dx: 3, moves: 100)

        XCTAssertEqual(crossed?.edge, .right)
        XCTAssertEqual(crossed?.at ?? 0, PortalEdgeDetector.sidePush.duration, accuracy: 0.01)
    }

    func testEachOuterEdgeCrosses() {
        var detector = detector()

        XCTAssertEqual(push(&detector, at: CGPoint(x: bounds.minX, y: -700), dx: -3, moves: 100)?.edge, .left)
        // The part of the bottom edge that hangs past the built-in display.
        XCTAssertEqual(push(&detector, at: CGPoint(x: 2000, y: bounds.maxY - 1), dy: 3, moves: 100)?.edge, .bottom)
        XCTAssertEqual(push(&detector, at: top, dy: -3, moves: 100)?.edge, .top)
    }

    /// Going for a scroll bar or the Dock: the pointer hits the edge,
    /// overshoots for a few moves and stops.
    func testAThrowAtASideEdgeDoesNotCross() {
        var detector = detector()

        XCTAssertNil(push(&detector, at: right, dx: 40, moves: 8))
    }

    func testAnEdgeThatIsNotOfferedStaysShut() {
        var detector = detector([.left])

        XCTAssertNil(push(&detector, at: right, dx: 3, moves: 100))
    }

    func testMovingAlongAnEdgeOrInTheMiddleDoesNotCross() {
        var detector = detector()

        XCTAssertNil(push(&detector, at: right, dy: 8, moves: 100))
        XCTAssertNil(push(&detector, at: CGPoint(x: 900, y: -700), dx: 30, moves: 100))
    }

    func testTheEdgeTowardsAnotherDisplayBelongsToThatDisplay() {
        var detector = detector()

        // Straight down from here is the built-in display.
        XCTAssertNil(push(&detector, at: CGPoint(x: 700, y: bounds.maxY - 1), dy: 3, moves: 100))
    }

    /// Revealing the Dock is a push at the bottom too.
    func testTheBottomAsksForALongerPush() {
        var detector = detector()
        let bottom = CGPoint(x: 2000, y: bounds.maxY - 1)

        let crossed = push(&detector, at: bottom, dy: 2, moves: 100)

        XCTAssertEqual(crossed?.edge, .bottom)
        XCTAssertGreaterThanOrEqual(crossed?.at ?? 0, PortalEdgeDetector.firmPush.duration)
    }

    func testTheTopAsksForALongerPush() {
        var detector = detector()

        // 80 ms of overshoot at the menu bar, then the hand stops.
        XCTAssertNil(push(&detector, at: top, dy: -30, moves: 10))

        var pushed = self.detector()
        let crossed = push(&pushed, at: top, dy: -2, moves: 100)
        XCTAssertEqual(crossed?.edge, .top)
        XCTAssertGreaterThanOrEqual(crossed?.at ?? 0, PortalEdgeDetector.firmPush.duration)
    }

    /// The bug the first version had: a real hand's push has sideways-only
    /// moves in it, and treating those as a retreat meant it never crossed.
    func testARaggedPushStillCrosses() {
        var detector = detector()
        var crossed: PortalWire.Edge?

        for step in 0..<80 where crossed == nil {
            let sideways = step % 3 == 0
            crossed = detector.crossing(at: top, dx: sideways ? 2 : 0, dy: sideways ? 0 : -2,
                                        in: bounds, now: Double(step) * 0.008, isDesktop: isDesktop)
        }

        XCTAssertEqual(crossed, .top)
    }

    func testPullingBackStartsThePushOver() {
        var detector = detector()

        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 25))
        XCTAssertNil(push(&detector, at: top, dy: 1, moves: 1, from: 0.2))
        // Pushing again right away: the 250 ms count from here.
        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 25, from: 0.21))
        XCTAssertEqual(push(&detector, at: top, dy: -2, moves: 25, from: 0.41)?.edge, .top)
    }

    func testAPauseStartsThePushOver() {
        var detector = detector()

        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 25))
        let resumed = 0.2 + PortalEdgeDetector.pushPause + 0.05
        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 25, from: resumed))
    }

    func testLeavingTheEdgeStartsThePushOver() {
        var detector = detector()

        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 25))
        XCTAssertNil(push(&detector, at: CGPoint(x: 900, y: -1400), dy: 5, moves: 1, from: 0.2))
        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 25, from: 0.21))
    }

    func testNormalizedAndLanding() {
        let point = PortalEdgeDetector.normalized(CGPoint(x: bounds.midX, y: bounds.minY), in: bounds)
        XCTAssertEqual(point.x, 0.5, accuracy: 0.0001)
        XCTAssertEqual(point.y, 0, accuracy: 0.0001)

        // Coming back at an edge lands just inside it, not on it.
        let landing = PortalEdgeDetector.landing(CGPoint(x: 1, y: 0), in: bounds)
        XCTAssertEqual(landing, CGPoint(x: bounds.maxX - 3, y: bounds.minY + 2))
        XCTAssertNil(PortalEdgeDetector.landing(CGPoint(x: 0.5, y: 0.5), in: .zero))
    }
    // MARK: - The push as it builds (PortalPushLip)

    func testRestingOnAnOpenEdgeSaysWhereWithoutAPush() {
        var detector = detector()

        _ = detector.crossing(at: top, dx: 4, dy: 0, in: bounds, now: 0, isDesktop: isDesktop)

        let push = detector.push
        XCTAssertEqual(push?.edge, .top)
        XCTAssertEqual(push?.along ?? 0, (top.x - bounds.minX) / bounds.width, accuracy: 0.0001)
        XCTAssertEqual(push?.pushing, false)
        XCTAssertEqual(push?.progress(at: 0) ?? -1, 0)
    }

    func testAThrowThatOnlySettlesShowsNoProgress() {
        var detector = detector()

        XCTAssertNil(push(&detector, at: top, dy: -6, moves: 11))

        XCTAssertEqual(detector.push?.pushing, true)
        XCTAssertEqual(detector.push?.progress(at: 0.08) ?? -1, 0)
    }

    func testProgressBuildsUntilThePushGoesThrough() {
        var detector = detector()

        // 0 ... 0.232 s: past the settle, short of the full time.
        XCTAssertNil(push(&detector, at: top, dy: -3, moves: 30))
        let progress = detector.push?.progress(at: 0.232) ?? 0
        let rule = PortalEdgeDetector.firmPush
        XCTAssertEqual(progress, (0.232 - rule.settle) / (rule.duration - rule.settle), accuracy: 0.01)

        let crossed = push(&detector, at: top, dy: -3, moves: 10, from: 0.24)
        XCTAssertEqual(crossed?.edge, .top)
        XCTAssertEqual(detector.push?.pushing, false)
    }

    func testTooLittleTravelHoldsProgressBack() {
        var detector = detector()

        // A crawl: a fifth of a point per move.
        XCTAssertNil(push(&detector, at: top, dy: -0.2, moves: 40))

        let push = detector.push
        XCTAssertEqual(push?.progress(at: 0.312) ?? 0,
                       push.map { $0.amount / PortalEdgeDetector.firmPush.travel } ?? -1, accuracy: 0.0001)
        XCTAssertLessThan(push?.progress(at: 0.312) ?? 1, 0.5)
    }

    func testProgressFallsAwayWhenTheHandPauses() {
        var detector = detector()
        XCTAssertNil(push(&detector, at: top, dy: -3, moves: 25))
        let last = 24 * 0.008

        XCTAssertGreaterThan(detector.push?.progress(at: last) ?? 0, 0)
        // Resting does not make it grow ...
        XCTAssertEqual(detector.push?.progress(at: last + 0.05) ?? -1,
                       detector.push?.progress(at: last) ?? 0)
        // ... and a hand that let go shows nothing.
        XCTAssertEqual(detector.push?.progress(at: last + PortalEdgeDetector.letGo + 0.01) ?? -1, 0)
    }

    func testLeavingTheEdgeLeavesNothingToShow() {
        var detector = detector()
        XCTAssertNil(push(&detector, at: top, dy: -3, moves: 20))

        _ = detector.crossing(at: CGPoint(x: top.x, y: top.y + 40), dx: 0, dy: 40, in: bounds,
                              now: 0.2, isDesktop: isDesktop)

        XCTAssertNil(detector.push)
    }

    func testAnEdgeTowardsOurOwnDisplayShowsNothing() {
        var detector = detector()
        // The bottom edge above the built-in display.
        let bottom = CGPoint(x: 500, y: bounds.maxY - 1)

        XCTAssertNil(push(&detector, at: bottom, dy: 3, moves: 20))

        XCTAssertNil(detector.push)
    }
}
