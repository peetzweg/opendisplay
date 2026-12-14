import XCTest

/// How the push shows: the glass drop's shapes (PortalDrop), the lip before
/// macOS 26 (PortalBellLook), and the spring both move on.
final class PortalPushLipTests: XCTestCase {
    private func state(nearness: Double, pushing: Bool = false, last: TimeInterval = 0,
                       amount: Double = 0) -> PortalEdgeDetector.PushState {
        PortalEdgeDetector.PushState(edge: .top, along: 0.5,
                                     distance: (1 - nearness) * PortalEdgeDetector.nearDistance,
                                     pushing: pushing, start: 0, last: last, amount: amount)
    }

    // MARK: - The glass drop

    private let tip = CGPoint(x: 400, y: 10)

    func testNothingShowsFarFromTheEdge() {
        let drop = PortalDrop.near(0, push: 0, swellAt: 400, tip: tip, on: .top)

        XCTAssertTrue(drop.isEmpty)
        let frames = drop.frames(on: .top, in: CGSize(width: 1000, height: 72))
        XCTAssertEqual(frames.swell, .zero)
        XCTAssertEqual(frames.bead, .zero)
    }

    func testTheSwellComesFirstAndTheBeadJoinsIt() {
        let early = PortalDrop.near(0.15, push: 0, swellAt: 400, tip: tip, on: .top)
        let half = PortalDrop.near(0.5, push: 0, swellAt: 400, tip: tip, on: .top)
        let on = PortalDrop.near(1, push: 0, swellAt: 400, tip: tip, on: .top)

        XCTAssertGreaterThan(early.swellRadius, 0)
        XCTAssertEqual(early.beadRadius, 0)
        XCTAssertGreaterThan(half.beadRadius, 0)
        XCTAssertLessThan(half.swellRadius, on.swellRadius)
        XCTAssertLessThan(half.beadRadius, on.beadRadius)
        // Nearer, the glass runs together from further apart.
        XCTAssertLessThan(half.spacing, on.spacing)
    }

    func testThePushFillsTheDrop() {
        let resting = PortalDrop.near(1, push: 0, swellAt: 400, tip: tip, on: .top)
        let pushed = PortalDrop.near(1, push: 1, swellAt: 400, tip: tip, on: .top)

        XCTAssertGreaterThan(pushed.swellRadius, resting.swellRadius)
        XCTAssertGreaterThan(pushed.beadRadius, resting.beadRadius)
    }

    func testTheBeadSitsUnderTheArrowOnEveryEdge() {
        let size = CGSize(width: 72, height: 900)
        // On the right edge, 10 points in and 300 down: the bead is under
        // the arrow's body, down from the tip and towards the display.
        let right = PortalDrop.near(1, push: 0, swellAt: 300, tip: CGPoint(x: 300, y: 10), on: .right)
        let bead = right.frames(on: .right, in: size).bead
        XCTAssertEqual(bead.midX, size.width - 10 + 2, accuracy: 0.001)
        XCTAssertEqual(bead.midY, size.height - 300 - 3, accuracy: 0.001)

        let top = PortalDrop.near(1, push: 0, swellAt: 400, tip: tip, on: .top)
        let topBead = top.frames(on: .top, in: CGSize(width: 1000, height: 72)).bead
        XCTAssertEqual(topBead.midX, 402, accuracy: 0.001)
        XCTAssertEqual(topBead.midY, 72 - 13, accuracy: 0.001)
    }

    func testTheSwellLiesAlongTheEdgeMostlyBeyondIt() {
        let drop = PortalDrop.near(1, push: 0, swellAt: 300, tip: nil, on: .left)
        let swell = drop.frames(on: .left, in: CGSize(width: 72, height: 900)).swell

        // Along a side edge it stands upright ...
        XCTAssertGreaterThan(swell.height, swell.width)
        XCTAssertEqual(swell.midY, 900 - 300, accuracy: 0.001)
        // ... and less than half of it is inside the display.
        XCTAssertGreaterThan(swell.maxX, 0)
        XCTAssertLessThan(swell.maxX, swell.width / 2)
    }

    func testGoingThroughDrawsTheBeadInAndDrainsTheSwell() {
        let from = PortalDrop.near(1, push: 1, swellAt: 380, tip: tip, on: .top)

        XCTAssertEqual(PortalDrop.drawnIn(from: from, at: 0, reduceMotion: false), from)
        let middle = PortalDrop.drawnIn(from: from, at: 0.5, reduceMotion: false)
        XCTAssertLessThan(middle.bead.y + middle.beadRadius, 0, "the bead is beyond the edge")
        XCTAssertLessThan(middle.swellRadius, from.swellRadius)
        XCTAssertGreaterThan(middle.swellCenter, from.swellCenter, "the swell follows the bead")
        let end = PortalDrop.drawnIn(from: from, at: 1, reduceMotion: false)
        XCTAssertEqual(end.swellRadius, 0, accuracy: 0.001)
        XCTAssertEqual(end.opacity, 0, accuracy: 0.001)

        // Reduce Motion: it only fades.
        let still = PortalDrop.drawnIn(from: from, at: 0.5, reduceMotion: true)
        XCTAssertEqual(still.swellRadius, from.swellRadius)
        XCTAssertEqual(still.bead, from.bead)
        XCTAssertEqual(still.opacity, 0.5, accuracy: 0.001)
    }

    // MARK: - The lip before macOS 26

    func testItEmergesAsThePointerNearsTheEdge() {
        let far = PortalBellLook.target(for: state(nearness: 0), at: 0)
        let half = PortalBellLook.target(for: state(nearness: 0.5), at: 0)
        let on = PortalBellLook.target(for: state(nearness: 1), at: 0)

        XCTAssertEqual(far, 0)
        XCTAssertGreaterThan(half, 0)
        XCTAssertLessThan(half, on)
        XCTAssertEqual(on, PortalBellLook.nearShare)
    }

    func testThePushGrowsItTheRestOfTheWay() {
        let rule = PortalEdgeDetector.pushRule
        let halfway = state(nearness: 1, pushing: true, last: rule.duration / 2, amount: rule.travel)
        let through = state(nearness: 1, pushing: true, last: rule.duration, amount: rule.travel)

        let middle = PortalBellLook.target(for: halfway, at: rule.duration / 2)
        XCTAssertGreaterThan(middle, PortalBellLook.nearShare)
        XCTAssertLessThan(middle, 1)
        XCTAssertEqual(PortalBellLook.target(for: through, at: rule.duration), 1, accuracy: 0.0001)
        // Let go: back to what being on the edge shows.
        XCTAssertEqual(PortalBellLook.target(for: halfway, at: 1), PortalBellLook.nearShare)
    }

    // MARK: - The spring

    private func run(_ spring: inout LipSpring, to target: Double, for seconds: Double) -> Double {
        var peak = spring.value
        for _ in 0..<Int(seconds * 120) {
            spring.step(to: target, dt: 1.0 / 120)
            peak = max(peak, spring.value)
        }
        return peak
    }

    func testCriticallyDampedSettlesWithoutOvershoot() {
        var spring = LipSpring(response: 0.2, damping: 1)

        let peak = run(&spring, to: 1, for: 1)

        XCTAssertLessThanOrEqual(peak, 1.0001)
        XCTAssertTrue(spring.settled(at: 1))
    }

    func testTheLipsSpringOvershootsALittleAndSettles() {
        var spring = LipSpring(response: 0.2, damping: 0.72)

        let peak = run(&spring, to: 1, for: 1)

        XCTAssertGreaterThan(peak, 1.01)
        XCTAssertLessThan(peak, 1.1)
        XCTAssertTrue(spring.settled(at: 1))
    }

    func testItSettlesWithinAboutAThirdOfASecond() {
        var spring = LipSpring(value: 1, response: 0.1, damping: 0.8)

        _ = run(&spring, to: PortalBellLook.nearShare, for: 0.35)

        XCTAssertTrue(spring.settled(at: PortalBellLook.nearShare))
    }

    func testTheDropsNearnessSpringSettlesWithinAboutHalfASecond() {
        var spring = LipSpring(response: 0.13, damping: 0.62)

        _ = run(&spring, to: 1, for: 0.5)

        XCTAssertTrue(spring.settled(at: 1))
    }

    func testALongFrameDoesNotBlowUp() {
        var spring = LipSpring(response: 0.2, damping: 0.72)

        spring.step(to: 1, dt: 1.0 / 30)

        XCTAssertTrue(spring.value.isFinite)
        XCTAssertLessThan(abs(spring.value), 2)
    }
}
