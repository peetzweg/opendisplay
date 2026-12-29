import CoreMedia
import XCTest

final class HighRatePacingTests: XCTestCase {
    func testHighRateResumeDoesNotSpendTwoSlotsOnOneDisplayTick() {
        var limiter = FrameRateLimiter(framesPerSecond: 120)
        XCTAssertTrue(limiter.shouldSubmit(at: 0))
        XCTAssertTrue(limiter.shouldSubmit(at: 1.007))
        XCTAssertFalse(limiter.shouldSubmit(at: 1.0084))
        for tick in 1...240 {
            XCTAssertTrue(limiter.shouldSubmit(at: 1.007 + Double(tick) / 120))
        }
    }

    func testLateHighRateCaptureDoesNotAdmitABurst() {
        var limiter = FrameRateLimiter(framesPerSecond: 120)
        XCTAssertTrue(limiter.shouldSubmit(at: 0))
        XCTAssertTrue(limiter.shouldSubmit(at: 0.0155))
        XCTAssertFalse(limiter.shouldSubmit(at: 0.0167))
        XCTAssertTrue(limiter.shouldSubmit(at: 0.025))
    }

    func testHighRateRetryOnlyWaitsForRemainder() {
        var limiter = FrameRateLimiter(framesPerSecond: 120)
        XCTAssertTrue(limiter.shouldSubmit(at: 1))
        XCTAssertFalse(limiter.shouldSubmit(at: 1.007))
        let retry = limiter.retryDelay(at: 1.007)
        XCTAssertEqual(retry, 1.0 / 120 - 0.007, accuracy: 0.000001)
        XCTAssertTrue(limiter.shouldSubmit(at: 1.007 + retry))
        XCTAssertFalse(limiter.shouldSubmit(at: 1.009))
        XCTAssertTrue(limiter.shouldSubmit(at: 1 + 2.0 / 120))
    }

    func testRetryIsBoundedAndStandardRefreshKeepsItsOriginalPolicy() {
        var limiter = FrameRateLimiter(framesPerSecond: 120)
        XCTAssertEqual(limiter.retryDelay(at: 3), 1.0 / 120)
        XCTAssertTrue(limiter.shouldSubmit(at: 3))
        XCTAssertEqual(limiter.retryDelay(at: 3.0082), 0.0005)
        XCTAssertEqual(limiter.retryDelay(at: 4), 1.0 / 120)
        XCTAssertEqual(limiter.retryDelay(at: .nan), 1.0 / 120)
        var standard = FrameRateLimiter(framesPerSecond: 60)
        XCTAssertTrue(standard.shouldSubmit(at: 0))
        XCTAssertEqual(standard.retryDelay(at: 0.015), 1.0 / 60)
    }

    func testPendingCaptureKeepsNewestOriginalTimestampOnce() {
        var pending = PendingCapture()
        let first = CMTime(value: 400, timescale: 120)
        let second = CMTime(value: 401, timescale: 120)
        pending.replace(first, capture: 1, link: 2)
        pending.replace(second, capture: 1, link: 2)
        XCTAssertEqual(pending.take(capture: 1, link: 2), second)
        XCTAssertNil(pending.take(capture: 1, link: 2))
    }

    func testBytePressureKeepsOnlyNewestCaptureUntilTheWindowDrains() {
        var window = VideoSendWindow()
        var pending = PendingCapture()
        window.start(bytes: 900_000)
        for tick in 1...120 {
            XCTAssertTrue(window.full(highRate: true))
            pending.replace(CMTime(value: Int64(tick), timescale: 120), capture: 1, link: 2)
        }
        window.complete(bytes: 900_000, elapsed: 1)
        XCTAssertFalse(window.full(highRate: true))
        XCTAssertEqual(pending.take(capture: 1, link: 2), CMTime(value: 120, timescale: 120))
        XCTAssertNil(pending.take(capture: 1, link: 2))
    }

    func testPendingCaptureCannotCrossSessionOrCaptureRebuild() {
        var pending = PendingCapture()
        for (capture, link) in [(2, 1), (1, 2)] {
            pending.replace(.zero, capture: 1, link: 1)
            XCTAssertNil(pending.take(capture: UInt64(capture), link: UInt64(link)))
            XCTAssertNil(pending.take(capture: 1, link: 1))
        }
        pending.replace(.zero, capture: 1, link: 1)
        pending.replace(nil, capture: 1, link: 1)
        XCTAssertNil(pending.take(capture: 1, link: 1))
    }

}
