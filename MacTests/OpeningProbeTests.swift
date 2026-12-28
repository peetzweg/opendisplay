import AppKit
import XCTest

final class OpeningProbeTests: XCTestCase {
    func testOpeningProbeRequiresQuietEmptyPathAndLargeRedraw() {
        var probe = OpeningProbe()
        XCTAssertFalse(probe.begin(at: 1, queued: 1, coverage: 1))
        XCTAssertFalse(probe.begin(at: 1, queued: 0, coverage: 0.2))
        XCTAssertFalse(probe.begin(at: 1, queued: 0, coverage: .nan))
        probe.noteVideo(bytes: 200_000, at: 1)
        XCTAssertFalse(probe.begin(at: 1.2, queued: 0, coverage: 1))
        probe.noteVideo(bytes: 40, at: 1.5)
        XCTAssertFalse(probe.begin(at: 1.5, queued: 0, coverage: 0.86))
        XCTAssertTrue(probe.begin(at: 1.6, queued: 0, coverage: 1))
        XCTAssertFalse(probe.begin(at: 1.8, queued: 0, coverage: 1, resumed: true))
        probe.finish()
        XCTAssertFalse(probe.begin(at: 2, queued: 0, coverage: 1, resumed: true))
        XCTAssertFalse(probe.begin(at: 4, queued: 0, coverage: 1))
        XCTAssertTrue(probe.begin(at: 4.5, queued: 0, coverage: 0, resumed: true))
    }

    func testPartialRepaintsDoNotPreflightAnIdleDesktop() {
        var probe = OpeningProbe()
        for i in 0..<50 {
            XCTAssertFalse(probe.begin(at: Double(i), queued: 0, coverage: 0.86))
        }
        XCTAssertTrue(probe.begin(at: 51, queued: 0, coverage: 1))
        probe.finish()
        XCTAssertFalse(probe.begin(at: 53, queued: 0, coverage: 1))
        XCTAssertFalse(probe.begin(at: 54, queued: 0, coverage: 0.02))
        XCTAssertTrue(probe.begin(at: 55, queued: 0, coverage: 1))
    }

    func testRecoveryAfterCaptureGapAndDirtyRectangleFormats() {
        var probe = OpeningProbe()
        XCTAssertFalse(probe.resumed(at: 1))
        XCTAssertFalse(probe.resumed(at: 1.01))
        XCTAssertTrue(probe.resumed(at: 1.21))
        XCTAssertFalse(probe.resumed(at: 1.22))
        let frame = CGRect(x: 0, y: 0, width: 200, height: 100)
        let rect = CGRect(x: 0, y: 0, width: 100, height: 50)
        XCTAssertEqual(OpeningProbe.coverage([rect.dictionaryRepresentation], frame: frame), 0.25)
        XCTAssertEqual(OpeningProbe.coverage([NSValue(rect: rect)], frame: frame), 0.25)
        XCTAssertEqual(OpeningProbe.coverage([NSNumber(value: 3), "bad"], frame: frame), 0)
        XCTAssertEqual(OpeningProbe.coverage([], frame: .zero), 0)
    }

    func testOpeningProbeIsAnIgnorableControlPacket() throws {
        let packet = OpeningProbe.packet
        let length = packet.withUnsafeBytes { UInt32(bigEndian: $0.loadUnaligned(as: UInt32.self)) }
        let payload = packet.dropFirst(4)
        XCTAssertEqual(payload.count, Int(length))
        XCTAssertLessThan(payload.count, 32_768)
        XCTAssertFalse(payload.contains(0))
        XCTAssertEqual(payload.first, UInt8(ascii: "{"))
        let fields = try JSONSerialization.jsonObject(with: payload) as? [String: String]
        XCTAssertEqual(fields, ["type": "wvWarm"])
    }

}
