import XCTest

final class CursorSpriteStabilizerTests: XCTestCase {
    func testInitialCursorAndRealShapeChange() {
        var policy = CursorSpriteStabilizer()
        XCTAssertTrue(policy.isStable(1, at: 0))
        XCTAssertFalse(policy.isStable(2, at: 0.03))
        XCTAssertFalse(policy.isStable(2, at: 0.06))
        XCTAssertTrue(policy.isStable(2, at: 0.13))
        XCTAssertTrue(policy.isStable(2, at: 0.16))
    }

    func testAlternatingArrowAndIBeamDoesNotFlicker() {
        var policy = CursorSpriteStabilizer()
        XCTAssertTrue(policy.isStable(2, at: 0))
        for index in 1...60 {
            let shape = index % 2 == 0 ? 2 : 1
            XCTAssertEqual(policy.isStable(shape, at: Double(index) / 30), shape == 2)
        }
    }

    func testTransientShapeDoesNotPoisonLaterRealChange() {
        var policy = CursorSpriteStabilizer()
        XCTAssertTrue(policy.isStable(1, at: 0))
        XCTAssertFalse(policy.isStable(2, at: 0.01))
        XCTAssertTrue(policy.isStable(1, at: 0.07))
        XCTAssertFalse(policy.isStable(2, at: 0.1))
        XCTAssertFalse(policy.isStable(2, at: 0.17))
        XCTAssertTrue(policy.isStable(2, at: 0.2))
        XCTAssertFalse(policy.isStable(3, at: .nan))
    }

    func testUnchangedSpriteRemainsEligibleForRetryAndReconnect() {
        var policy = CursorSpriteStabilizer()
        XCTAssertTrue(policy.isStable(1, at: 0))
        XCTAssertTrue(policy.isStable(1, at: 1))
        XCTAssertTrue(policy.isStable(1, at: 2, force: true))
        XCTAssertTrue(policy.isStable(1, at: 2.01))
    }

    func testReconnectDiscardsPendingTransition() {
        var policy = CursorSpriteStabilizer()
        XCTAssertTrue(policy.isStable(1, at: 0))
        XCTAssertFalse(policy.isStable(2, at: 0.01))
        XCTAssertTrue(policy.isStable(3, at: 0.02, force: true))
        XCTAssertFalse(policy.isStable(2, at: 1))
        XCTAssertFalse(policy.isStable(2, at: 1.05))
        XCTAssertTrue(policy.isStable(2, at: 1.1))
    }
}

@available(macOS 14.0, *)
final class CursorPositionTests: XCTestCase {
    func testQuarterPointMotionSurvivesNormalizationInBothDirections() {
        for extent: Double in [834, 1194, 1920, 2560, 3840, 5120] {
            let middle = extent / 2
            for delta in [-0.25, -0.249, 0, 0.249, 0.25] {
                let next = (middle + delta) / extent
                XCTAssertEqual(MacSender.cursorMoved(from: 0.5, to: next, extent: extent),
                               abs(delta) >= 0.25)
            }
        }
    }
}
