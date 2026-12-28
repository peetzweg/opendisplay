import XCTest

final class UltraDetailTests: XCTestCase {
    func testBudgetUsesNegotiatedSizeAndRateOnlyWhenSelected() {
        func target(_ w: Int, _ h: Int, _ rate: Int, _ quality: StreamQuality) -> Int {
            let c = VideoStreamConfiguration(codec: "h264", encodedSize: PixelSize(width: w, height: h),
                                             bitrate: quality.bitrate, framesPerSecond: rate)
            let updated = c.applyingDetailBudget(quality)
            XCTAssertEqual(c.encodedSize, updated.encodedSize)
            XCTAssertEqual(c.framesPerSecond, updated.framesPerSecond)
            return updated.bitrate
        }
        XCTAssertEqual(target(640,360,60,.ultra), 24_000_000)
        XCTAssertEqual(target(2388,1668,60,.ultra), 48_000_000)
        XCTAssertEqual(target(2388,1668,120,.ultra), 80_000_000)
        for q in [StreamQuality.fast, .balanced, .best] {
            XCTAssertEqual(target(2388,1668,120,q), q.bitrate)
        }
    }
}
