import XCTest

final class MirrorSourceSelectionTests: XCTestCase {
    func testMainAndPinnedScreensSurviveOrderingAndIDChanges() {
        let displays: [UInt32: String] = [7: "physical", 1: "virtual"]
        XCTAssertEqual(MirrorSource.resolve("main", main: 7, available: displays), 7)
        XCTAssertEqual(MirrorSource.resolve("virtual", main: 7, available: displays), 1)
        XCTAssertEqual(MirrorSource.resolve("virtual", main: 7, available: [14: "virtual"]), 14)
    }

    func testUnavailableOrAmbiguousSelectionNeverExposesAnotherDisplay() {
        XCTAssertNil(MirrorSource.resolve("virtual", main: 1, available: [1: "physical"]))
        XCTAssertNil(MirrorSource.resolve("same", main: 1, available: [1: "same", 2: "same"]))
        XCTAssertNil(MirrorSource.resolve("main", main: 7, available: [1: "other"]))
    }
}
