import XCTest

/// How much of the push lip shows, and the spring it moves on (PortalPushLip).
final class PortalPushLipTests: XCTestCase {
    private func state(nearness: Double, pushing: Bool = false, last: TimeInterval = 0,
                       amount: Double = 0) -> PortalEdgeDetector.PushState {
        PortalEdgeDetector.PushState(edge: .top, along: 0.5, nearness: nearness, pushing: pushing,
                                     start: 0, last: last, amount: amount)
    }

    func testItEmergesAsThePointerNearsTheEdge() {
        let far = PortalPushLip.target(for: state(nearness: 0), at: 0)
        let half = PortalPushLip.target(for: state(nearness: 0.5), at: 0)
        let on = PortalPushLip.target(for: state(nearness: 1), at: 0)

        XCTAssertEqual(far, 0)
        XCTAssertGreaterThan(half, 0)
        XCTAssertLessThan(half, on)
        XCTAssertEqual(on, PortalPushLip.nearShare)
    }

    func testThePushGrowsItTheRestOfTheWay() {
        let rule = PortalEdgeDetector.pushRule
        let halfway = state(nearness: 1, pushing: true, last: rule.duration / 2, amount: rule.travel)
        let through = state(nearness: 1, pushing: true, last: rule.duration, amount: rule.travel)

        let middle = PortalPushLip.target(for: halfway, at: rule.duration / 2)
        XCTAssertGreaterThan(middle, PortalPushLip.nearShare)
        XCTAssertLessThan(middle, 1)
        XCTAssertEqual(PortalPushLip.target(for: through, at: rule.duration), 1, accuracy: 0.0001)
        // Let go: back to what being on the edge shows.
        XCTAssertEqual(PortalPushLip.target(for: halfway, at: 1), PortalPushLip.nearShare)
    }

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

        _ = run(&spring, to: PortalPushLip.nearShare, for: 0.35)

        XCTAssertTrue(spring.settled(at: PortalPushLip.nearShare))
    }

    func testALongFrameDoesNotBlowUp() {
        var spring = LipSpring(response: 0.2, damping: 0.72)

        spring.step(to: 1, dt: 1.0 / 30)

        XCTAssertTrue(spring.value.isFinite)
        XCTAssertLessThan(abs(spring.value), 2)
    }
}
