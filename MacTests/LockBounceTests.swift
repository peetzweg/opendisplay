import XCTest

final class LockBounceTests: XCTestCase {
    private let t0: TimeInterval = 1_000

    func testNoLockMeansNoBounce() {
        let bounce = LockBounce()
        XCTAssertFalse(bounce.isBounce(at: t0))
    }

    func testActivationRightAfterLockIsABounce() {
        // Field log, iOS 27: lock signal, then .active 0.16 s later.
        var bounce = LockBounce()
        bounce.deviceWillLock(at: t0)
        XCTAssertTrue(bounce.isBounce(at: t0 + 0.16))
    }

    func testActivationAfterTheWindowIsARealReturn() {
        var bounce = LockBounce()
        bounce.deviceWillLock(at: t0)
        XCTAssertFalse(bounce.isBounce(at: t0 + LockBounce.window + 0.01))
    }

    func testRecheckLandsAtTheEndOfTheWindow() {
        var bounce = LockBounce()
        bounce.deviceWillLock(at: t0)
        XCTAssertEqual(bounce.recheckAfter(at: t0 + 0.16), LockBounce.window - 0.16, accuracy: 0.001)
        XCTAssertEqual(bounce.recheckAfter(at: t0 + 9), 0)
    }

    func testAReturnEndsTheLock() {
        var bounce = LockBounce()
        bounce.deviceWillLock(at: t0)
        bounce.didReturn()
        XCTAssertFalse(bounce.isBounce(at: t0 + 0.1))
        XCTAssertNil(bounce.lockedAt)
    }

    func testTimeBeforeTheLockIsNeverABounce() {
        // Defensive: a timestamp earlier than the lock never filters a return
        // and never schedules a recheck longer than the window.
        var bounce = LockBounce()
        bounce.deviceWillLock(at: t0)
        XCTAssertFalse(bounce.isBounce(at: t0 - 3600))
        XCTAssertLessThanOrEqual(bounce.recheckAfter(at: t0 - 3600), LockBounce.window)
    }
}
