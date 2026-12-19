import ServiceManagement
import XCTest

/// The "Open at login" toggle shows what macOS has registered, not a saved
/// preference: the user can switch the app off under Login Items behind its
/// back, and a toggle that kept its own copy would then lie.
final class LaunchAtLoginTests: XCTestCase {
    func testAnUnregisteredAppIsOff() {
        XCTAssertEqual(LaunchAtLogin.State(.notRegistered), .off)
        // mainApp reports notFound before its first registration on some
        // macOS versions; it is still just "not on".
        XCTAssertEqual(LaunchAtLogin.State(.notFound), .off)
    }

    func testARegisteredAppIsOn() {
        XCTAssertEqual(LaunchAtLogin.State(.enabled), .on)
    }

    func testAnAppSwitchedOffInSystemSettingsNeedsApproval() {
        XCTAssertEqual(LaunchAtLogin.State(.requiresApproval), .needsApproval)
    }

    func testTheToggleReadsOnWhileWaitingForApproval() {
        // Registered, so it will open at login once allowed: the toggle stays
        // on and the row explains where to allow it.
        XCTAssertTrue(LaunchAtLogin.State.on.toggleIsOn)
        XCTAssertTrue(LaunchAtLogin.State.needsApproval.toggleIsOn)
        XCTAssertFalse(LaunchAtLogin.State.off.toggleIsOn)
    }

    func testTurningOnRegistersOnlyWhenNotYetRegistered() {
        XCTAssertEqual(LaunchAtLogin.action(turnOn: true, from: .off), .register)
        XCTAssertEqual(LaunchAtLogin.action(turnOn: true, from: .on), .none)
        // Registering again would not get past the user's switch in System
        // Settings; the row sends them there instead.
        XCTAssertEqual(LaunchAtLogin.action(turnOn: true, from: .needsApproval), .none)
    }

    func testTurningOffUnregistersAnyRegistration() {
        XCTAssertEqual(LaunchAtLogin.action(turnOn: false, from: .on), .unregister)
        XCTAssertEqual(LaunchAtLogin.action(turnOn: false, from: .needsApproval), .unregister)
        XCTAssertEqual(LaunchAtLogin.action(turnOn: false, from: .off), .none)
    }
}
