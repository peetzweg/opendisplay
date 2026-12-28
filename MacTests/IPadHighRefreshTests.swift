import XCTest

final class IPadHighRefreshTests: XCTestCase {
    private let size = PixelSize(width: 2388, height: 1668)
    private let fast = VideoCapability(codec: "h264", maxFrameRate: 120)

    func testOnlyAnOptedInHardwareIPadOnUSBOffers120() {
        func offer(_ enabled: Bool = true, usb: Bool = true, device: String = "iPad",
                   panel: Int = 120, hardware: Bool = true) -> Int {
            IPadHighRefresh.offer(enabled: enabled, usb: usb, device: device, panel: panel, hardwareDecode: hardware)
        }
        XCTAssertEqual(offer(), 120)
        XCTAssertEqual(offer(false), 60)
        XCTAssertEqual(offer(usb: false), 60)
        XCTAssertEqual(offer(device: "iPhone"), 60)
        XCTAssertEqual(offer(panel: 60), 60)
        XCTAssertEqual(offer(hardware: false), 60)
    }

    func testWirelessOfferIsIndependentOfTheCable() {
        func offer(_ usb: Bool, _ wifi: Bool, _ enabled: Bool) -> Int {
            IPadHighRefresh.offer(enabled: false, usb: usb, device: "iPad", panel: 120,
                                  hardwareDecode: true, wifi: wifi, wirelessEnabled: enabled)
        }
        XCTAssertEqual(offer(false, true, false), 60)
        XCTAssertEqual(offer(true, true, true), 60)
        XCTAssertEqual(offer(false, false, true), 60)
        XCTAssertEqual(offer(false, true, true), 120)
    }

    func testSwitchesCodecAtSameSizeAndHonorsLowerCeilings() throws {
        for codec in ["h264", "hevc"] {
            let base = try VideoStreamConfiguration.makeForCanvas(size, panel: size, quality: .best,
                codec: codec, receiverCapabilities: [fast, VideoCapability(codec: "hevc", maxFrameRate: 60)])
            let result = base.highRefreshAlternative(panel: 120, capabilities: [fast], legacyCeiling: nil)
            XCTAssertEqual(result.framesPerSecond, 120)
            XCTAssertEqual(result.encodedSize, size)
            XCTAssertEqual(result.codec, "h264")
            XCTAssertEqual(result.bitrate, base.bitrate)
            XCTAssertEqual(result.encoderSlots, 2)
            XCTAssertEqual(base.encoderSlots, 1)
            XCTAssertTrue(result.supportedByHighRatePeer([fast], legacyCeiling: nil))
            XCTAssertFalse(result.supportedByHighRatePeer(nil, legacyCeiling: nil))
            XCTAssertFalse(result.supportedByHighRatePeer([VideoCapability(codec: "h264", maxFrameRate: 60)], legacyCeiling: nil))
            for panel: Int? in [nil, 60, 30] {
                XCTAssertEqual(base.highRefreshAlternative(panel: panel, capabilities: [fast], legacyCeiling: nil), base)
            }
        }
    }

    func testIndependentEnvelopesCannotBeCombinedOrDownscaleTheStream() throws {
        let base = try VideoStreamConfiguration.make(source: size, quality: .best)
        let caps = [VideoCapability(codec: "h264", maxWidth: 1920, maxFrameRate: 120),
                    VideoCapability(codec: "h264", maxFrameRate: 60),
                    VideoCapability(codec: "h264", maxFrameRate: 120, maxPixelsPerSecond: 100_000_000)]
        XCTAssertEqual(base.highRefreshAlternative(panel: 120, capabilities: caps, legacyCeiling: nil), base)
        XCTAssertEqual(base.highRefreshAlternative(panel: 120, capabilities: [fast],
            legacyCeiling: PixelSize(width: 1920, height: 1080)), base)
        let large = try VideoStreamConfiguration.make(source: PixelSize(width: 3840, height: 2160), quality: .best)
        XCTAssertEqual(large.highRefreshAlternative(panel: 120, capabilities: [fast], legacyCeiling: nil), large)
    }
}
