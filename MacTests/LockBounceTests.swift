import XCTest

final class LockBounceTests: XCTestCase {
    private let t0 = Date(timeIntervalSince1970: 1_000)

    func testNoLockMeansNoBounce() {
        let bounce = LockBounce()
        XCTAssertFalse(bounce.isBounce(at: t0))
    }

    func testActivationRightAfterLockIsABounce() {
        // Field log, iOS 27: lock signal, then .active 0.14 s later.
        var bounce = LockBounce()
        bounce.deviceWillLock(at: t0)
        XCTAssertTrue(bounce.isBounce(at: t0.addingTimeInterval(0.14)))
    }

    func testActivationAfterTheWindowIsARealReturn() {
        var bounce = LockBounce()
        bounce.deviceWillLock(at: t0)
        XCTAssertFalse(bounce.isBounce(at: t0.addingTimeInterval(LockBounce.window + 0.01)))
    }

    func testRecheckLandsAtTheEndOfTheWindow() {
        var bounce = LockBounce()
        bounce.deviceWillLock(at: t0)
        XCTAssertEqual(bounce.recheckAfter(at: t0.addingTimeInterval(0.14)),
                       LockBounce.window - 0.14, accuracy: 0.001)
        XCTAssertEqual(bounce.recheckAfter(at: t0.addingTimeInterval(9)), 0)
    }

    func testAReturnEndsTheLock() {
        var bounce = LockBounce()
        bounce.deviceWillLock(at: t0)
        bounce.didReturn()
        XCTAssertFalse(bounce.isBounce(at: t0.addingTimeInterval(0.1)))
        XCTAssertNil(bounce.lockedAt)
    }
}
