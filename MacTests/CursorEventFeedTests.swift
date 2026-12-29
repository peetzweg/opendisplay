import XCTest

final class CursorEventFeedTests: XCTestCase {
    func testBoundedSamplesAndStaleCallbackAfterHandoff() {
        let feed = CursorEventFeed()
        for i in 1...20 {
            feed.append(.init(point: CGPoint(x: i, y: 0), forwarded: false), stamp: UInt64(i), now: 1)
        }
        feed.append(.init(point: .zero, forwarded: true), stamp: 5, now: 1)
        let batch = feed.take(at: 1.001)
        XCTAssertEqual(batch.count, 6)
        XCTAssertEqual(batch.first?.point.x, 15)
        XCTAssertFalse(batch.contains { $0.forwarded })
        XCTAssertTrue(feed.take(at: 1.002).isEmpty)
        feed.append(.init(point: .zero, forwarded: true), stamp: 21, now: 1.003)
        XCTAssertTrue(feed.take(at: 1.030).isEmpty)
        feed.reset()
        feed.append(.init(point: .zero, forwarded: true), stamp: 1, now: 2)
        XCTAssertEqual(feed.take(at: 2).count, 1)
    }
}
