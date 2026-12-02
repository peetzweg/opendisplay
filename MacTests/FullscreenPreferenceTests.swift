import XCTest

final class FullscreenPreferenceTests: XCTestCase {
    private var defaults: UserDefaults!
    private let suite = "FullscreenPreferenceTests"

    override func setUp() {
        defaults = UserDefaults(suiteName: suite)
        defaults.removePersistentDomain(forName: suite)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suite)
    }

    func testDefaultsToFullscreen() {
        XCTAssertTrue(FullscreenPreference(defaults: defaults).wantsFullscreen)
    }

    func testWindowedChoiceSurvivesRelaunch() {
        FullscreenPreference(defaults: defaults).wantsFullscreen = false

        XCTAssertFalse(FullscreenPreference(defaults: defaults).wantsFullscreen)
    }

    func testFullscreenChoiceSurvivesRelaunch() {
        FullscreenPreference(defaults: defaults).wantsFullscreen = false
        FullscreenPreference(defaults: defaults).wantsFullscreen = true

        XCTAssertTrue(FullscreenPreference(defaults: defaults).wantsFullscreen)
    }
}

final class NotchAreaPreferenceTests: XCTestCase {
    private var defaults: UserDefaults!
    private let suite = "NotchAreaPreferenceTests"

    override func setUp() {
        defaults = UserDefaults(suiteName: suite)
        defaults.removePersistentDomain(forName: suite)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suite)
    }

    func testNotchAreaIsOptInWithoutChangingTheNativeFullscreenDefault() {
        XCTAssertFalse(NotchAreaPreference(defaults: defaults).enabled)
        XCTAssertTrue(FullscreenPreference(defaults: defaults).wantsFullscreen)
    }

    func testEnablingAndDisablingNotchAreaPersistsTheChoice() {
        NotchAreaPreference(defaults: defaults).enabled = true
        XCTAssertTrue(defaults.bool(forKey: NotchAreaPreference.key))
        XCTAssertTrue(NotchAreaPreference(defaults: defaults).enabled)

        NotchAreaPreference(defaults: defaults).enabled = false
        XCTAssertEqual(defaults.object(forKey: NotchAreaPreference.key) as? Bool, false)
        XCTAssertFalse(NotchAreaPreference(defaults: defaults).enabled)
    }

    func testNotchAreaDoesNotOverwriteTheNativeFullscreenChoice() {
        FullscreenPreference(defaults: defaults).wantsFullscreen = false
        NotchAreaPreference(defaults: defaults).enabled = true
        XCTAssertFalse(FullscreenPreference(defaults: defaults).wantsFullscreen)

        NotchAreaPreference(defaults: defaults).enabled = false
        XCTAssertFalse(FullscreenPreference(defaults: defaults).wantsFullscreen)
    }
}
