import Network
import XCTest

/// The cable probe dials one link-local address once per local interface
/// (`fe80::x%en1`, `fe80::x%en9`, ...). Network.framework treats those as one
/// endpoint: whichever scope a process dials first decides the path of every
/// later dial of that address, for 30 s and more. Measured on a Mac mini with
/// a USB-C cable to a MacBook Air: the WiFi scope came first, every `%en9`
/// probe was evaluated on en1 and failed "Network is down", and the session
/// never left WiFi. Each probe therefore carries its own scope as
/// `requiredInterface`, which Network.framework does not merge.
final class CableProbeParametersTests: XCTestCase {
    func testLinkLocalProbeIsPinnedToItsOwnScope() {
        // lo0 exists on every Mac, so this runs anywhere.
        let params = MacSender.cableProbeParameters(for: NWEndpoint.Host("fe80::1%lo0"))
        XCTAssertEqual(params.requiredInterface?.name, "lo0")
    }

    func testEachScopeOfOneAddressGetsItsOwnPin() throws {
        let other = try XCTUnwrap(Self.anotherInterfaceWithLinkLocal(),
                                  "needs a second interface with an fe80 address")
        let onLoopback = MacSender.cableProbeParameters(for: NWEndpoint.Host("fe80::1%lo0"))
        let onOther = MacSender.cableProbeParameters(for: NWEndpoint.Host("fe80::1%\(other)"))
        XCTAssertEqual(onLoopback.requiredInterface?.name, "lo0")
        XCTAssertEqual(onOther.requiredInterface?.name, other)
    }

    func testAddressesWithoutAScopeAreNotPinned() {
        for address in ["169.254.113.233", "192.168.1.32", "2001:8f8:1123:3dab::1", "fd07:b51a:cc66::1"] {
            XCTAssertNil(MacSender.cableProbeParameters(for: NWEndpoint.Host(address)).requiredInterface,
                         address)
        }
    }

    func testAScopeThatNoLongerExistsIsNotPinned() {
        // The interface list is read before the dial; a cable pulled in
        // between leaves a name that resolves to nothing. Nothing to pin.
        let params = MacSender.cableProbeParameters(for: NWEndpoint.Host("fe80::1%en999"))
        XCTAssertNil(params.requiredInterface)
    }

    func testProbesStayOffWiFiAndProxies() {
        for host in [NWEndpoint.Host("fe80::1%lo0"), NWEndpoint.Host("169.254.113.233")] {
            let params = MacSender.cableProbeParameters(for: host)
            XCTAssertEqual(params.prohibitedInterfaceTypes, [NWInterface.InterfaceType.wifi, .cellular])
            XCTAssertTrue(params.preferNoProxies)
        }
    }

    /// A non-loopback interface holding a link-local IPv6 address (en0 on
    /// most Macs), or nil.
    private static func anotherInterfaceWithLinkLocal() -> String? {
        var list: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&list) == 0, let first = list else { return nil }
        defer { freeifaddrs(list) }
        for ptr in sequence(first: first, next: { $0.pointee.ifa_next }) {
            let ifa = ptr.pointee
            guard Int32(ifa.ifa_flags) & IFF_LOOPBACK == 0, let sa = ifa.ifa_addr,
                  sa.pointee.sa_family == UInt8(AF_INET6) else { continue }
            let isLinkLocal = sa.withMemoryRebound(to: sockaddr_in6.self, capacity: 1) {
                var a = $0.pointee.sin6_addr
                return withUnsafeBytes(of: &a) { $0[0] == 0xfe && ($0[1] & 0xc0) == 0x80 }
            }
            if isLinkLocal { return String(cString: ifa.ifa_name) }
        }
        return nil
    }
}
