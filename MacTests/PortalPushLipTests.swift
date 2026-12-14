import XCTest

/// The spring the push lip moves on (PortalPushLip).
final class PortalPushLipTests: XCTestCase {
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

    func testItSettlesAtTheRestingValueWithinAboutHalfASecond() {
        var spring = LipSpring(value: 1, response: 0.2, damping: 0.72)

        _ = run(&spring, to: PortalPushLip.rest, for: 0.5)

        XCTAssertTrue(spring.settled(at: PortalPushLip.rest))
    }

    func testALongFrameDoesNotBlowUp() {
        var spring = LipSpring(response: 0.2, damping: 0.72)

        spring.step(to: 1, dt: 1.0 / 30)

        XCTAssertTrue(spring.value.isFinite)
        XCTAssertLessThan(abs(spring.value), 2)
    }
}
