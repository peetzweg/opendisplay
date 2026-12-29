import XCTest

final class MousePacingRouteTests: XCTestCase {
    func testWirelessNeedsBothOptInsAndNeverInheritsUSBHandoff() {
        let tcp = SenderTransport.tcp(.hostPort(host: "127.0.0.1", port: 9000))
        for wifi in [false, true] {
            for smoothing in [false, true] {
                for wireless in [false, true] {
                    var pipe = tcp.cursorOptions(wifi: wifi, smoothing: smoothing,
                                                 wireless: wireless, separate: true)
                    pipe.resetMotion()
                    XCTAssertEqual(pipe.enabled, wifi && smoothing && wireless)
                    XCTAssertFalse(pipe.trackSources)
                }
            }
        }
        let accessory = SenderTransport.accessory(serial: "test")
        XCTAssertFalse(accessory.cursorOptions(wifi: true, smoothing: true,
                                               wireless: true, separate: true).enabled)
    }

    func testUSBOptionsRemainIndependentAcrossResets() {
        let usb = SenderTransport.usb(udid: nil, port: 9000)
        for smoothing in [false, true] {
            for separate in [false, true] {
                var pipe = usb.cursorOptions(wifi: false, smoothing: smoothing,
                                             wireless: false, separate: separate)
                pipe.resetMotion()
                XCTAssertEqual(pipe.trackSources, separate)
                XCTAssertEqual(pipe.smoothMotion, smoothing)
                XCTAssertEqual(pipe.enabled, smoothing || separate)
            }
        }
    }

    func testForwardedMotionBypassesSmoothingAndHandsBackImmediately() {
        var pipe = CursorPipeline(trackSources: true, smoothMotion: true)
        let bounds = CGRect(x: 0, y: 0, width: 1194, height: 834)
        let remote = CGPoint(x: 930, y: 420)
        let local = CGPoint(x: 140, y: 100)
        let direct = pipe.sample(remote, moves: [.init(point: remote, forwarded: true)],
                                 now: 1, bounds: bounds)
        XCTAssertTrue(direct.direct)
        XCTAssertTrue(direct.restart)
        XCTAssertEqual(direct.position, remote)
        let next = pipe.sample(local, moves: [.init(point: local, forwarded: false)],
                               now: 1.004, bounds: bounds)
        XCTAssertFalse(next.direct)
        XCTAssertTrue(next.restart)
        XCTAssertEqual(next.position, local)
    }
}
