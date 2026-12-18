import XCTest

/// A Mac receiver re-sends hello when its addresses change mid-session, so a
/// sender on WiFi learns the cable's addresses (PROTOCOL.md 6.4). Field case,
/// 2026-12-12: the cable's IPv4 link-local appeared, a newcomer connected one
/// second later and got a provisional hello carrying it, and the receiver took
/// that as "told". The live session never heard of the address.
final class AdvertisedAddressesTests: XCTestCase {
    private let wifiOnly = ["192.168.1.32", "fe80::c37:cea1:5fb4:cfb4", "fe80::4c6:c474:b386:f2cb"]
    private let withCable = ["169.254.113.233", "192.168.1.32",
                             "fe80::c37:cea1:5fb4:cfb4", "fe80::4c6:c474:b386:f2cb"]

    func testSessionToldTheCurrentListNeedsNothing() {
        var advertised = AdvertisedAddresses()
        advertised.helloSent(wifiOnly, toLiveSession: true)
        XCTAssertFalse(advertised.sessionNeedsHello(reachableNow: wifiOnly))
    }

    func testAChangeNeedsAHello() {
        var advertised = AdvertisedAddresses()
        advertised.helloSent(wifiOnly, toLiveSession: true)
        XCTAssertTrue(advertised.sessionNeedsHello(reachableNow: withCable))
    }

    func testANewcomersHelloDoesNotTellTheSession() {
        var advertised = AdvertisedAddresses()
        advertised.helloSent(wifiOnly, toLiveSession: true)
        // The address appears, then a probe or a dial-race twin connects and
        // gets a provisional hello with the new list before the next check.
        advertised.helloSent(withCable, toLiveSession: false)
        XCTAssertTrue(advertised.sessionNeedsHello(reachableNow: withCable))
    }

    func testAnAdoptedNewcomerIsToldOnItsSessionHello() {
        var advertised = AdvertisedAddresses()
        advertised.helloSent(wifiOnly, toLiveSession: true)
        advertised.helloSent(withCable, toLiveSession: false)
        // It proved itself and became the session: adoption sends the full
        // hello on the session connection.
        advertised.helloSent(withCable, toLiveSession: true)
        XCTAssertFalse(advertised.sessionNeedsHello(reachableNow: withCable))
    }

    func testAPulledCableNeedsAHelloToo() {
        var advertised = AdvertisedAddresses()
        advertised.helloSent(withCable, toLiveSession: true)
        XCTAssertTrue(advertised.sessionNeedsHello(reachableNow: wifiOnly))
    }
}
