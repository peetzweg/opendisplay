import XCTest

final class ConnectionSummaryTests: XCTestCase {
    private let extending = "Extending to iPad (2048×1536)"
    private let appNotOpen = "Device found — open the OpenDisplay app on it…"

    /// #637: a dialed device that never answers is not connected.
    func testWaitingDeviceIsNotCounted() {
        XCTAssertEqual(ConnectionSummary(statuses: [appNotOpen]), .waiting)
        XCTAssertEqual(ConnectionSummary(statuses: [appNotOpen, appNotOpen]), .waiting)
        XCTAssertEqual(ConnectionSummary(statuses: [extending, appNotOpen]), .connected(1))
    }

    func testEveryConnectedDeviceIsCounted() {
        XCTAssertEqual(ConnectionSummary(statuses: [extending]), .connected(1))
        XCTAssertEqual(ConnectionSummary(statuses: [extending, "Mirroring to iPhone (2556×1179)"]),
                       .connected(2))
    }

    func testNoSessionsIsIdle() {
        XCTAssertEqual(ConnectionSummary(statuses: []), .idle)
    }

    func testStatusesOfAConnectedDevice() {
        for status in [extending, "Mirroring to iPad (2048×1536)", "Connected to iPad",
                       "Extending — grant Accessibility for touch input"] {
            XCTAssertTrue(ConnectionSummary.isConnected(status), status)
        }
    }

    func testStatusesOfADeviceThatIsNotConnected() {
        for status in [appNotOpen, "Starting…", "Waiting for the device to connect…",
                       "Connection lost — retrying for 10s…",
                       "iPad is asleep — reconnects when it wakes…",
                       "iPad is silent — keeping the display (app in background or brief stall)",
                       "Failed: no displays found"] {
            XCTAssertFalse(ConnectionSummary.isConnected(status), status)
        }
    }

    func testText() {
        XCTAssertEqual(ConnectionSummary.idle.text, "Idle")
        XCTAssertEqual(ConnectionSummary.waiting.text, "Waiting for a device")
        XCTAssertEqual(ConnectionSummary.connected(1).text, "1 device connected")
        XCTAssertEqual(ConnectionSummary.connected(2).text, "2 devices connected")
    }
}
