import XCTest

final class SenderLanguageTests: XCTestCase {
    func testSystemRespectsBundleAndMissingKeysFallBackToSource() {
        let bundle = Bundle(for: Self.self)
        XCTAssertEqual(SenderLanguage.system.label("Language", in: bundle),
                       bundle.localizedString(forKey: "Language", value: nil, table: "SenderPanel"))
        XCTAssertEqual(SenderLanguage.chinese.label("Untranslated", in: bundle), "Untranslated")
    }

    func testPanelCatalogSwitchesWithoutRestart() {
        let bundle = Bundle(for: Self.self)
        for (choice, expected) in [(SenderLanguage.chinese, "语言"), (.english, "Language"), (.chinese, "语言")] {
            XCTAssertEqual(choice.label("Language", in: bundle), expected)
        }
    }
}
