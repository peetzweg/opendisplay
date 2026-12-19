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
        XCTAssertEqual(crossed?.at ?? 0, PortalEdgeDetector.pushRule.duration, accuracy: 0.01)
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

    func testTheBottomTakesTheSamePush() {
        var detector = detector()
        let bottom = CGPoint(x: 2000, y: bounds.maxY - 1)

        let crossed = push(&detector, at: bottom, dy: 2, moves: 100)

        XCTAssertEqual(crossed?.edge, .bottom)
        XCTAssertEqual(crossed?.at ?? 0, PortalEdgeDetector.pushRule.duration, accuracy: 0.01)
    }

    func testAThrowAtTheMenuBarStays() {
        var detector = detector()

        // 72 ms of overshoot at the menu bar, then the hand stops.
        XCTAssertNil(push(&detector, at: top, dy: -30, moves: 10))
        // Long enough later, the next push starts over.
        XCTAssertNil(detector.crossing(at: top, dx: 0, dy: -3, in: bounds, now: 0.072 + 0.3,
                                       isDesktop: isDesktop))

        var pushed = self.detector()
        let crossed = push(&pushed, at: top, dy: -2, moves: 100)
        XCTAssertEqual(crossed?.edge, .top)
        XCTAssertEqual(crossed?.at ?? 0, PortalEdgeDetector.pushRule.duration, accuracy: 0.01)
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

        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 10))
        XCTAssertNil(push(&detector, at: top, dy: 1, moves: 1, from: 0.08))
        // Pushing again right away: the 100 ms count from here.
        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 10, from: 0.088))
        XCTAssertEqual(push(&detector, at: top, dy: -2, moves: 10, from: 0.168)?.edge, .top)
    }

    func testAPauseStartsThePushOver() {
        var detector = detector()

        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 10))
        let resumed = 0.072 + PortalEdgeDetector.pushPause + 0.05
        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 10, from: resumed))
    }

    func testLeavingTheEdgeStartsThePushOver() {
        var detector = detector()

        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 10))
        XCTAssertNil(push(&detector, at: CGPoint(x: 900, y: -1400), dy: 5, moves: 1, from: 0.08))
        XCTAssertNil(push(&detector, at: top, dy: -2, moves: 10, from: 0.088))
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
        XCTAssertEqual(push?.nearness, 1)
        XCTAssertEqual(push?.pushing, false)
        XCTAssertEqual(push?.progress(at: 0) ?? -1, 0)
    }

    func testApproachingAnOpenEdgeSaysHowNear() {
        var detector = detector()
        let far = PortalEdgeDetector.nearDistance

        _ = detector.crossing(at: CGPoint(x: top.x, y: top.y + far + 1), dx: 0, dy: -5,
                              in: bounds, now: 0, isDesktop: isDesktop)
        XCTAssertNil(detector.push)

        _ = detector.crossing(at: CGPoint(x: top.x, y: top.y + far / 4), dx: 0, dy: -5,
                              in: bounds, now: 0.008, isDesktop: isDesktop)
        XCTAssertEqual(detector.push?.edge, .top)
        XCTAssertEqual(detector.push?.distance ?? 0, far / 4, accuracy: 0.0001)
        XCTAssertEqual(detector.push?.nearness ?? 0, 0.75, accuracy: 0.0001)
        XCTAssertEqual(detector.push?.pushing, false)
    }

    func testAnEdgeThatClosesForgetsThePointerNearIt() {
        var detector = detector()
        _ = detector.crossing(at: CGPoint(x: bounds.minX + 4, y: -700), dx: -1, dy: 0,
                              in: bounds, now: 0, isDesktop: isDesktop)
        XCTAssertEqual(detector.push?.edge, .left)

        detector.edges = [.left, .top]
        XCTAssertEqual(detector.push?.edge, .left)

        // The receiver went full screen: only the top leads out now.
        detector.edges = [.top]
        XCTAssertNil(detector.push)
    }

    func testAForgottenPointerIsNearNothingUntilItMoves() {
        var detector = detector()
        _ = detector.crossing(at: CGPoint(x: top.x, y: top.y + 4), dx: 0, dy: -5,
                              in: bounds, now: 0, isDesktop: isDesktop)
        XCTAssertNotNil(detector.push)

        detector.forgetPointer()
        XCTAssertNil(detector.push)

        _ = detector.crossing(at: CGPoint(x: top.x, y: top.y + 4), dx: 0, dy: -1,
                              in: bounds, now: 0.008, isDesktop: isDesktop)
        XCTAssertEqual(detector.push?.edge, .top)
    }

    func testTheNearestOpenEdgeWins() {
        var detector = detector()
        // 10 points from the right edge, 20 from the top.
        let point = CGPoint(x: bounds.maxX - 11, y: bounds.minY + 20)

        _ = detector.crossing(at: point, dx: 1, dy: 0, in: bounds, now: 0, isDesktop: isDesktop)

        XCTAssertEqual(detector.push?.edge, .right)
        XCTAssertEqual(detector.push?.along ?? 0, 20 / bounds.height, accuracy: 0.0001)
        XCTAssertEqual(detector.push?.distance ?? 0, 10, accuracy: 0.0001)
    }

    func testProgressBuildsUntilThePushGoesThrough() {
        var detector = detector()

        // 0 ... 0.064 s, short of the full time.
        XCTAssertNil(push(&detector, at: top, dy: -3, moves: 9))
        let progress = detector.push?.progress(at: 0.064) ?? 0
        XCTAssertEqual(progress, 0.064 / PortalEdgeDetector.pushRule.duration, accuracy: 0.01)

        let crossed = push(&detector, at: top, dy: -3, moves: 10, from: 0.072)
        XCTAssertEqual(crossed?.edge, .top)
        XCTAssertEqual(detector.push?.pushing, false)
    }

    func testTooLittleTravelHoldsProgressBack() {
        var detector = detector()

        // A crawl: a tenth of a point per move.
        XCTAssertNil(push(&detector, at: top, dy: -0.1, moves: 20))

        let push = detector.push
        XCTAssertEqual(push?.progress(at: 0.152) ?? 0,
                       push.map { $0.amount / PortalEdgeDetector.pushRule.travel } ?? -1, accuracy: 0.0001)
        XCTAssertLessThan(push?.progress(at: 0.152) ?? 1, 0.6)
    }

    func testProgressFallsAwayWhenTheHandPauses() {
        var detector = detector()
        XCTAssertNil(push(&detector, at: top, dy: -3, moves: 8))
        let last = 7 * 0.008

        XCTAssertGreaterThan(detector.push?.progress(at: last) ?? 0, 0)
        // Resting does not make it grow ...
        XCTAssertEqual(detector.push?.progress(at: last + 0.05) ?? -1,
                       detector.push?.progress(at: last) ?? 0)
        // ... and a hand that let go shows nothing.
        XCTAssertEqual(detector.push?.progress(at: last + PortalEdgeDetector.letGo + 0.01) ?? -1, 0)
    }

    func testLeavingTheEdgeLeavesNothingToShow() {
        var detector = detector()
        XCTAssertNil(push(&detector, at: top, dy: -3, moves: 8))

        _ = detector.crossing(at: CGPoint(x: top.x, y: top.y + 200), dx: 0, dy: 200, in: bounds,
                              now: 0.2, isDesktop: isDesktop)

        XCTAssertNil(detector.push)
    }

    func testAnEdgeTowardsOurOwnDisplayShowsNothing() {
        var detector = detector()
        // The bottom edge above the built-in display.
        let bottom = CGPoint(x: 500, y: bounds.maxY - 1)

        XCTAssertNil(push(&detector, at: bottom, dy: 3, moves: 30))

        XCTAssertNil(detector.push)
    }
}
