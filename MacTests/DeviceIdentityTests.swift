import XCTest

final class DeviceIdentityTests: XCTestCase {
    private let installIDs = ["udid-a": "install-a"]

    private func matches(ids: [String], service: String? = "iPad", udid: String,
                         usbName: String?, installIDs: [String: String]? = nil) -> Bool {
        DeviceIdentity.matches(serviceIDs: ids, serviceName: service, udid: udid,
                               usbName: usbName, installIDs: installIDs ?? self.installIDs)
    }

    /// #634: iPad A advertises "iPad"; iPad B is merely named "iPad" on USB.
    func testServiceOfAnotherDeviceDoesNotMatchByName() {
        XCTAssertTrue(matches(ids: ["install-a"], udid: "udid-a", usbName: "iPad (A)"))
        XCTAssertFalse(matches(ids: ["install-a"], udid: "udid-b", usbName: "iPad"))
    }

    func testTwoKnownDevicesWithTheSameName() {
        let both = ["udid-a": "install-a", "udid-b": "install-b"]
        XCTAssertTrue(matches(ids: ["install-b"], udid: "udid-b", usbName: "iPad", installIDs: both))
        XCTAssertFalse(matches(ids: ["install-b"], udid: "udid-a", usbName: "iPad", installIDs: both))
    }

    func testNameStillMatchesWithoutAnInstallID() {
        XCTAssertTrue(matches(ids: [], udid: "udid-b", usbName: "iPad"))
        XCTAssertFalse(matches(ids: [], udid: "udid-b", usbName: "Other"))
    }

    func testNameStillMatchesAnIDNoDeviceHasClaimed() {
        // First cable attach, or the receiver app was reinstalled.
        XCTAssertTrue(matches(ids: ["install-new"], udid: "udid-b", usbName: "iPad"))
        XCTAssertTrue(matches(ids: ["install-new"], udid: "udid-a", usbName: "iPad"))
    }

    func testMissingNamesNeverMatch() {
        XCTAssertFalse(matches(ids: [], service: nil, udid: "udid-b", usbName: nil))
        XCTAssertFalse(matches(ids: [], udid: "udid-b", usbName: nil))
    }

    func testOwnIDWinsWhenTwoDevicesShareIt() {
        // A wrong pairing saved by an earlier version must not lock out the owner.
        let shared = ["udid-a": "install-a", "udid-b": "install-a"]
        XCTAssertTrue(matches(ids: ["install-a"], udid: "udid-a", usbName: "iPad (A)", installIDs: shared))
        XCTAssertFalse(DeviceIdentity.belongsToAnotherDevice(
            serviceIDs: ["install-a"], udid: "udid-a", installIDs: shared))
    }

    func testBelongsToAnotherDevice() {
        XCTAssertTrue(DeviceIdentity.belongsToAnotherDevice(
            serviceIDs: ["install-a"], udid: "udid-b", installIDs: installIDs))
        XCTAssertFalse(DeviceIdentity.belongsToAnotherDevice(
            serviceIDs: ["install-new"], udid: "udid-b", installIDs: installIDs))
        XCTAssertFalse(DeviceIdentity.belongsToAnotherDevice(
            serviceIDs: [], udid: "udid-b", installIDs: installIDs))
    }
}
