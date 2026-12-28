import XCTest

final class DeviceFrameLimitTests: XCTestCase {
    func testNoOverridePreservesLegacyBehaviourAndCapsNeverRaiseTheRate() throws {
        XCTAssertNil(DeviceFrameLimit.automatic.capped(nil))
        XCTAssertEqual(DeviceFrameLimit.fps30.capped(nil), 30)
        XCTAssertEqual(DeviceFrameLimit.fps30.capped(0), 30)
        XCTAssertEqual(DeviceFrameLimit.fps45.capped(24), 24)
        let source = PixelSize(width: 1920, height: 1080)
        for codec in ["h264", "hevc"] {
            let caps = [VideoCapability(codec: codec, maxFrameRate: 40)]
            let mirror = try VideoStreamConfiguration.make(source: source, quality: .best, codec: codec,
                receiverCapabilities: caps, displayMaxFrameRate: DeviceFrameLimit.fps30.capped(120))
            let extend = try VideoStreamConfiguration.makeForCanvas(source, panel: source, quality: .best,
                codec: codec, receiverCapabilities: caps, displayMaxFrameRate: DeviceFrameLimit.fps45.capped(120))
            XCTAssertEqual(mirror.framesPerSecond, 30)
            XCTAssertEqual(extend.framesPerSecond, 40)
            XCTAssertEqual(mirror.encodedSize, extend.encodedSize)
        }
    }

    func testResetAndIsolation() throws {
        let domain = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: domain))
        defer { defaults.removePersistentDomain(forName: domain) }
        DeviceFrameLimit.fps24.save("a", to: defaults)
        XCTAssertEqual(DeviceFrameLimit.load("a", from: defaults), .fps24)
        XCTAssertEqual(DeviceFrameLimit.load("b", from: defaults), .automatic)
        DeviceFrameLimit.automatic.save("a", to: defaults)
        XCTAssertNil(defaults.object(forKey: "a"))
    }
}
