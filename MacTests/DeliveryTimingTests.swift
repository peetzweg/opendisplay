import XCTest

final class DeliveryTimingTests: XCTestCase {
    func testRollingIntervalsIgnoreIdleAndCrossReportBoundaries() {
        var timing = DeliveryTiming(started: 100)
        timing.record(cap: 1000, sent: 1010, arrival: 150, bytes: 100, processing: 0.2)
        timing.record(cap: 1700, sent: 1711, arrival: 867, bytes: 450000, processing: 1.3)
        let a = timing.report()
        XCTAssertEqual(a["firstMs"],50)
        XCTAssertEqual(a["active"],0)
        XCTAssertEqual(a["over25"],0)
        XCTAssertEqual(a["cutAdded"],16)
        XCTAssertEqual(a["workUs"],1300)
        timing.record(cap: 1708, sent: 1719, arrival: 902, bytes: 2000, processing: 0.1)
        let b = timing.report()
        XCTAssertEqual(b["firstMs"],0)
        XCTAssertEqual(b["cutGap"],35)
        XCTAssertEqual(b["added"],27)
        XCTAssertEqual(b["over25"],1)
        XCTAssertEqual(timing.report()["frames"],0)
    }
}
