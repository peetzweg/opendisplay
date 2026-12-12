import XCTest
import CoreGraphics

/// What the receiving Mac sends for its own mouse over the video
/// (PROTOCOL.md 6.9), to a sender that takes `pointer` and to one that only
/// knows `touch`.
final class PointerForwarderTests: XCTestCase {
    private var forwarder = PointerForwarder()

    private func mouse(_ kind: PointerForwarder.Mouse.Kind, _ x: Double, _ y: Double,
                       button: Int = 0, clicks: Int = 1, flags: UInt64 = 0,
                       mode: PointerForwarder.Mode = .pointer) -> [PointerForwarder.Outgoing] {
        forwarder.mouse(PointerForwarder.Mouse(kind: kind, buttonNumber: button,
                                               at: CGPoint(x: x, y: y), clicks: clicks,
                                               flags: flags), mode: mode)
    }

    private func sent(_ phase: ReceiverInput.Phase, _ x: Double, _ y: Double, button: Int = 1,
                      clicks: Int = 1, mod: UInt64 = 0) -> PointerForwarder.Outgoing {
        .pointer(ReceiverInput.Pointer(phase: phase, x: x, y: y, button: button, clicks: clicks,
                                      mod: mod, t: nil))
    }

    // MARK: pointer

    func testHoverIsAMoveWithNoButton() {
        XCTAssertEqual(mouse(.move, 0.25, 0.5), [sent(.moved, 0.25, 0.5)])
    }

    func testTheSameHoverPointIsSentOnce() {
        _ = mouse(.move, 0.25, 0.5)
        XCTAssertEqual(mouse(.move, 0.25, 0.5), [])
        XCTAssertEqual(mouse(.move, 0.26, 0.5).count, 1)
    }

    func testClickIsBeganThenEndedWithTheClickCount() {
        XCTAssertEqual(mouse(.down, 0.5, 0.5, clicks: 2), [sent(.began, 0.5, 0.5, clicks: 2)])
        XCTAssertEqual(mouse(.up, 0.5, 0.5, clicks: 2), [sent(.ended, 0.5, 0.5, clicks: 2)])
    }

    func testAppKitButtonNumbersBecomeWireButtons() {
        XCTAssertEqual(mouse(.down, 0.5, 0.5, button: 1), [sent(.began, 0.5, 0.5, button: 2)])
        XCTAssertEqual(mouse(.down, 0.5, 0.5, button: 2), [sent(.began, 0.5, 0.5, button: 3)])
    }

    func testButtonsBeyondTheMiddleOneAreNotSent() {
        XCTAssertEqual(mouse(.down, 0.5, 0.5, button: 3), [])
        XCTAssertEqual(mouse(.up, 0.5, 0.5, button: 3), [])
    }

    func testClickCountsAboveThreeAreSentAsThree() {
        XCTAssertEqual(mouse(.down, 0.5, 0.5, clicks: 5), [sent(.began, 0.5, 0.5, clicks: 3)])
    }

    func testDragIsAMoveWhileTheButtonIsHeld() {
        _ = mouse(.down, 0.5, 0.5)
        XCTAssertEqual(mouse(.drag, 0.6, 0.5), [sent(.moved, 0.6, 0.5)])
    }

    func testPointsOutsideTheVideoAreHeldAtItsEdge() {
        // A drag that leaves the window, or the bars beside a letterboxed video.
        _ = mouse(.down, 0.5, 0.5)
        XCTAssertEqual(mouse(.drag, 1.3, -0.2), [sent(.moved, 1, 0)])
    }

    func testOnlyTheDeviceIndependentModifiersAreSent() {
        let control = CGEventFlags.maskControl.rawValue
        let withExtraBits = control | CGEventFlags.maskNonCoalesced.rawValue | 0x1
        XCTAssertEqual(mouse(.down, 0.5, 0.5, flags: withExtraBits),
                       [sent(.began, 0.5, 0.5, mod: control)])
    }

    func testUpWithoutADownIsNotSent() {
        // The press began outside the video (on the title bar, say).
        XCTAssertEqual(mouse(.up, 0.5, 0.5), [])
    }

    func testReleaseAllCancelsWhatIsHeld() {
        _ = mouse(.down, 0.5, 0.5)
        _ = mouse(.drag, 0.7, 0.5)
        _ = mouse(.down, 0.7, 0.5, button: 1)

        XCTAssertEqual(forwarder.releaseAll(mode: .pointer),
                       [sent(.cancelled, 0.7, 0.5), sent(.cancelled, 0.7, 0.5, button: 2)])
        XCTAssertEqual(forwarder.releaseAll(mode: .pointer), [])
        XCTAssertEqual(mouse(.up, 0.7, 0.5), [])
    }

    // MARK: touch, for a sender without `pointer`

    func testPrimaryButtonFallsBackToTouch() {
        XCTAssertEqual(mouse(.down, 0.5, 0.5, mode: .touch), [.touch(phase: "began", x: 0.5, y: 0.5)])
        XCTAssertEqual(mouse(.drag, 0.6, 0.5, mode: .touch), [.touch(phase: "moved", x: 0.6, y: 0.5)])
        XCTAssertEqual(mouse(.up, 0.6, 0.5, mode: .touch), [.touch(phase: "ended", x: 0.6, y: 0.5)])
    }

    func testTouchHasNoHoverAndNoOtherButtons() {
        XCTAssertEqual(mouse(.move, 0.5, 0.5, mode: .touch), [])
        XCTAssertEqual(mouse(.down, 0.5, 0.5, button: 1, mode: .touch), [])
        XCTAssertEqual(mouse(.up, 0.5, 0.5, button: 1, mode: .touch), [])
    }

    func testReleaseAllCancelsATouch() {
        _ = mouse(.down, 0.5, 0.5, mode: .touch)
        XCTAssertEqual(forwarder.releaseAll(mode: .touch), [.touch(phase: "cancelled", x: 0.5, y: 0.5)])
    }

    // MARK: Scrolling

    private func wheel(_ dx: Double, _ dy: Double, precise: Bool = true,
                       phase: PointerForwarder.Phase = .none,
                       momentum: PointerForwarder.Phase = .none,
                       flags: UInt64 = 0, mode: PointerForwarder.Mode = .pointer)
        -> [PointerForwarder.Outgoing] {
        forwarder.wheel(PointerForwarder.Wheel(dx: dx, dy: dy, precise: precise, phase: phase,
                                               momentum: momentum, flags: flags),
                        mode: mode, pixelsPerLine: 10)
    }

    private func scrolled(_ phase: ReceiverInput.Scroll.Phase, _ dx: Double, _ dy: Double,
                          mod: UInt64 = 0) -> PointerForwarder.Outgoing {
        .scroll(ReceiverInput.Scroll(phase: phase, dx: dx, dy: dy, mod: mod))
    }

    func testTrackpadScrollKeepsItsPhases() {
        XCTAssertEqual(wheel(0, 0, phase: .mayBegin), [])
        XCTAssertEqual(wheel(0, 2, phase: .began), [scrolled(.began, 0, 2)])
        XCTAssertEqual(wheel(1, 3, phase: .changed), [scrolled(.changed, 1, 3)])
        XCTAssertEqual(wheel(0, 0, phase: .ended), [scrolled(.ended, 0, 0)])
    }

    func testMomentumIsMoreOfTheSameScroll() {
        XCTAssertEqual(wheel(0, 8, momentum: .began), [scrolled(.changed, 0, 8)])
        XCTAssertEqual(wheel(0, 4, momentum: .changed), [scrolled(.changed, 0, 4)])
        XCTAssertEqual(wheel(0, 0, momentum: .ended), [scrolled(.ended, 0, 0)])
    }

    func testStillFingersSendNothing() {
        XCTAssertEqual(wheel(0, 0, phase: .changed), [])
        XCTAssertEqual(wheel(0, 0, phase: .stationary), [])
    }

    func testAWheelInLinesIsSentInPoints() {
        XCTAssertEqual(wheel(0, -1.5, precise: false), [scrolled(.changed, 0, -15)])
    }

    func testScrollDeltasAreHeldWithinTheWireLimit() {
        XCTAssertEqual(wheel(0, 50_000), [scrolled(.changed, 0, 10_000)])
    }

    func testScrollCarriesShift() {
        let shift = CGEventFlags.maskShift.rawValue
        XCTAssertEqual(wheel(0, 2, flags: shift), [scrolled(.changed, 0, 2, mod: shift)])
    }

    func testScrollFallsBackToVideoPixelsForATouchSender() {
        XCTAssertEqual(wheel(1, 3, phase: .changed, mode: .touch), [.legacyScroll(dx: 2, dy: 6)])
        XCTAssertEqual(wheel(0, 0, phase: .ended, mode: .touch), [])
    }
}
