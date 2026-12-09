import CoreGraphics
import XCTest

final class MacReceiverPanelGeometryTests: XCTestCase {
    // 16-inch notched MacBook Pro: 1728x1117 pt @2x, native 3456x2234 px,
    // 37 pt top safe-area inset around the camera housing.
    private let mbp16Frame = CGSize(width: 1728, height: 1117)
    private let mbp16Native = (width: 3456, height: 2234)
    private let mbp16TopInset: CGFloat = 37

    func testNotchedPanelSubtractsTopInsetWhenNotchAreaIsOff() {
        let geometry = MacReceiverPanelGeometry(
            frameSize: mbp16Frame,
            safeAreaTopInset: mbp16TopInset,
            backingScaleFactor: 2,
            nativePixels: mbp16Native,
            useNotchArea: false
        )

        XCTAssertEqual(geometry.pixelsWide, 3456)
        XCTAssertEqual(geometry.pixelsHigh, 2160)
        XCTAssertEqual(geometry.pointsWide, 1728)
        XCTAssertEqual(geometry.pointsHigh, 1080)
        XCTAssertEqual(geometry.scale, 2)
        XCTAssertEqual(geometry.legacyPixelsWide, 3456)
        XCTAssertEqual(geometry.legacyPixelsHigh, 2160)
        XCTAssertEqual(geometry.legacyScale, 2)
    }

    func testNotchedPanelAnnouncesFullHeightWhenNotchAreaIsOn() {
        let geometry = MacReceiverPanelGeometry(
            frameSize: mbp16Frame,
            safeAreaTopInset: mbp16TopInset,
            backingScaleFactor: 2,
            nativePixels: mbp16Native,
            useNotchArea: true
        )

        XCTAssertEqual(geometry.pixelsWide, 3456)
        XCTAssertEqual(geometry.pixelsHigh, 2234)
        XCTAssertEqual(geometry.pointsWide, 1728)
        XCTAssertEqual(geometry.pointsHigh, 1117)
        XCTAssertEqual(geometry.scale, 2)
        XCTAssertEqual(geometry.legacyPixelsWide, 3456)
        XCTAssertEqual(geometry.legacyPixelsHigh, 2234)
        XCTAssertEqual(geometry.legacyScale, 2)
    }

    func testScaledNotchedPanelProportionalStripIsRestoredWhenNotchAreaIsOn() {
        // More Space on a 16-inch MacBook Pro: 2056x1329 pt @2x, 44 pt inset.
        let frame = CGSize(width: 2056, height: 1329)
        let off = MacReceiverPanelGeometry(
            frameSize: frame,
            safeAreaTopInset: 44,
            backingScaleFactor: 2,
            nativePixels: mbp16Native,
            useNotchArea: false
        )
        let on = MacReceiverPanelGeometry(
            frameSize: frame,
            safeAreaTopInset: 44,
            backingScaleFactor: 2,
            nativePixels: mbp16Native,
            useNotchArea: true
        )

        XCTAssertEqual(off.pointsHigh, 1285)
        XCTAssertEqual(off.pixelsHigh, 2160)
        XCTAssertEqual(on.pointsHigh, 1329)
        XCTAssertEqual(on.pixelsHigh, 2234)
    }

    func testNonNotchedRetinaPanelIsIdenticalInBothModes() {
        let frame = CGSize(width: 2560, height: 1440)
        let native = (width: 5120, height: 2880)
        let off = MacReceiverPanelGeometry(
            frameSize: frame,
            safeAreaTopInset: 0,
            backingScaleFactor: 2,
            nativePixels: native,
            useNotchArea: false
        )
        let on = MacReceiverPanelGeometry(
            frameSize: frame,
            safeAreaTopInset: 0,
            backingScaleFactor: 2,
            nativePixels: native,
            useNotchArea: true
        )

        XCTAssertEqual(on, off)
        XCTAssertEqual(off.pixelsWide, 5120)
        XCTAssertEqual(off.pixelsHigh, 2880)
    }

    func testNonRetinaPanelKeeps1xScaleAnd2xLegacyFields() {
        let geometry = MacReceiverPanelGeometry(
            frameSize: CGSize(width: 2560, height: 1440),
            safeAreaTopInset: 0,
            backingScaleFactor: 1,
            nativePixels: (width: 2560, height: 1440),
            useNotchArea: false
        )

        XCTAssertEqual(geometry.scale, 1)
        XCTAssertEqual(geometry.pixelsWide, 2560)
        XCTAssertEqual(geometry.pixelsHigh, 1440)
        XCTAssertEqual(geometry.legacyScale, 2)
        XCTAssertEqual(geometry.legacyPixelsWide, 5120)
        XCTAssertEqual(geometry.legacyPixelsHigh, 2880)
    }

    func testPortraitPanelOrientsNativePixelsToMatchFrame() {
        let geometry = MacReceiverPanelGeometry(
            frameSize: CGSize(width: 1440, height: 2560),
            safeAreaTopInset: 0,
            backingScaleFactor: 2,
            nativePixels: (width: 5120, height: 2880),
            useNotchArea: false
        )

        XCTAssertEqual(geometry.pixelsWide, 2880)
        XCTAssertEqual(geometry.pixelsHigh, 5120)
        XCTAssertEqual(geometry.pointsWide, 1440)
        XCTAssertEqual(geometry.pointsHigh, 2560)
    }
}
