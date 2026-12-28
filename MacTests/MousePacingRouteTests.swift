import XCTest

final class MousePacingRouteTests: XCTestCase {
    func testNetworkMotionRequiresBothWiFiAndOptIn() {
        let tcp = SenderTransport.tcp(.hostPort(host: "127.0.0.1", port: 9000))
        XCTAssertFalse(tcp.supportsMousePacing(wifi: true, wirelessEnabled: false))
        XCTAssertFalse(tcp.supportsMousePacing(wifi: false, wirelessEnabled: true))
        XCTAssertTrue(tcp.supportsMousePacing(wifi: true, wirelessEnabled: true))
        XCTAssertTrue(SenderTransport.usb(udid: nil, port: 9000).supportsMousePacing(wifi: false, wirelessEnabled: false))
        XCTAssertFalse(SenderTransport.accessory(serial: "test").supportsMousePacing(wifi: true, wirelessEnabled: true))
    }
}
