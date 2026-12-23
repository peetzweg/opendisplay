import XCTest

final class ScreenPreferenceTests: XCTestCase {
    private var defaults: UserDefaults!
    private let suite = "ScreenPreferenceTests"

    override func setUp() {
        defaults = UserDefaults(suiteName: suite)
        defaults.removePersistentDomain(forName: suite)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suite)
    }

    func testDefaultsToTheMainScreen() {
        XCTAssertEqual(ScreenPreference(defaults: defaults).index(in: ["main", "side"]), 0)
    }

    func testChoiceSurvivesRelaunchAndAMainScreenChange() {
        ScreenPreference(defaults: defaults).screenID = "side"

        XCTAssertEqual(ScreenPreference(defaults: defaults).index(in: ["main", "side"]), 1)
        XCTAssertEqual(ScreenPreference(defaults: defaults).index(in: ["side", "main"]), 0)
    }

    func testUnpluggedChoiceFallsBackToTheMainScreenAndComesBack() {
        ScreenPreference(defaults: defaults).screenID = "side"

        XCTAssertEqual(ScreenPreference(defaults: defaults).index(in: ["main", "other"]), 0)
        XCTAssertEqual(ScreenPreference(defaults: defaults).index(in: ["main", "other", "side"]), 2)
    }

    func testChoosingTheMainScreenAgainClearsTheChoice() {
        ScreenPreference(defaults: defaults).screenID = "side"
        ScreenPreference(defaults: defaults).screenID = nil

        XCTAssertEqual(ScreenPreference(defaults: defaults).index(in: ["main", "side"]), 0)
    }

    func testNoScreens() {
        XCTAssertNil(ScreenPreference(defaults: defaults).index(in: []))
    }
}
