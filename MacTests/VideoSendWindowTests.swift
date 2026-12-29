import XCTest

final class VideoSendWindowTests: XCTestCase {
    func testSendWindowRespectsBytesWithoutStallingSmallFrames() {
        var window = VideoSendWindow()
        window.start(bytes: 900_000)
        XCTAssertTrue(window.full(highRate: true))
        XCTAssertFalse(window.full(highRate: false))
        window.noteBlocked()
        window.noteEncode(bytes: 899_900, seconds: 0.012)
        XCTAssertTrue(window.report().contains("skipped=1"))
        XCTAssertTrue(window.full(highRate: true))
        window.complete(bytes: 900_000, elapsed: 0.027)
        XCTAssertEqual(window.count, 0)
        XCTAssertEqual(window.longestMs, 27)
        for _ in 0..<2 { window.start(bytes: 40) }
        XCTAssertFalse(window.full(highRate: true))
        window.start(bytes: 45)
        XCTAssertTrue(window.full(highRate: true))
        XCTAssertTrue(window.full(highRate: false))
    }

    func testSendWindowDrainsAfterTwoMediumFrames() {
        var window = VideoSendWindow()
        window.start(bytes: 400_000)
        XCTAssertFalse(window.full(highRate: true))
        window.start(bytes: 120_000)
        XCTAssertTrue(window.full(highRate: true))
        window.complete(bytes: 400_000, elapsed: 0.008)
        XCTAssertFalse(window.full(highRate: true))
        XCTAssertEqual(window.bytes, 120_000)
        window.complete(bytes: 120_000, elapsed: 0.009)
        XCTAssertEqual(window.bytes, 0)
    }

}
