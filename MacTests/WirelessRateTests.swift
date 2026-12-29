import XCTest

final class WirelessRateTests: XCTestCase {
    func testRateHysteresisAndProfileChange() {
        var rate = WirelessRate()
        func sample(_ drops: Int, fps: Double = 90, rtt: Double = 8, limit: Int = 24) -> Int {
            rate.next(limit: limit * 1_000_000, rtt: rtt, jitter: 5, drops: drops, fps: fps)
        }
        XCTAssertEqual(sample(0, fps: 1, rtt: 80), 24_000_000)
        XCTAssertEqual(sample(0, rtt: 60), 18_000_000)
        XCTAssertEqual(sample(0), 18_000_000)
        XCTAssertEqual(sample(0), 20_000_000)
        for _ in 0..<15 { _ = sample(5) }
        XCTAssertEqual(sample(0), 6_000_000)
        XCTAssertEqual(sample(0, limit: 10), 10_000_000)
        for _ in 0..<10 { _ = sample(0, limit: 10) }
        XCTAssertEqual(rate.target, 10_000_000)
    }

}
