import XCTest

final class ApplePeerTests: XCTestCase {
    func testDetachedMobileCanUsePeerBeforeBonjourWithdrawsCable() {
        XCTAssertTrue(ApplePeer.preferPeer(detachedMobile: true, cableAdvertised: true))
        XCTAssertTrue(ApplePeer.preferPeer(detachedMobile: true, cableAdvertised: false))
        XCTAssertTrue(ApplePeer.preferPeer(detachedMobile: false, cableAdvertised: false))
        XCTAssertFalse(ApplePeer.preferPeer(detachedMobile: false, cableAdvertised: true))
    }

    func testNeverClassifyAWDLAsACable() {
        XCTAssertTrue(ApplePeer.isPeerName("awdl0"))
        XCTAssertTrue(ApplePeer.isPeerName("llw0"))
        XCTAssertFalse(ApplePeer.isPeerName("en0"))
        XCTAssertFalse(ApplePeer.isPeerName("bridge0"))
    }
}
