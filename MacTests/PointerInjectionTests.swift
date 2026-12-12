import XCTest
import CoreGraphics

/// How the sender turns a receiver's `pointer` and `trackpadScroll` messages
/// into mouse events on the virtual display (PROTOCOL.md 6.9).
final class PointerInjectionTests: XCTestCase {
    /// The virtual display, right of a 1728-point main display.
    private let bounds = CGRect(x: 1728, y: 0, width: 1512, height: 982)
    private var injection = PointerInjection()

    private func pointer(_ phase: ReceiverInput.Phase, _ x: Double, _ y: Double,
                         button: Int = 1, clicks: Int = 1, mod: UInt64 = 0) -> PointerInjection.Mouse? {
        injection.apply(ReceiverInput.Pointer(phase: phase, x: x, y: y, button: button,
                                             clicks: clicks, mod: mod, t: nil), in: bounds)
    }

    // MARK: Where

    func testNormalizedPointLandsOnTheVirtualDisplay() {
        let move = pointer(.moved, 0.5, 0.25)
        XCTAssertEqual(move?.point, CGPoint(x: 1728 + 756, y: 245.5))
    }

    func testFarEdgeStaysOnTheVirtualDisplay() {
        // x = 1 would be the first column of whatever lies to the right.
        let move = pointer(.moved, 1, 1)
        XCTAssertEqual(move?.point, CGPoint(x: bounds.maxX - 1, y: bounds.maxY - 1))
        XCTAssertTrue(bounds.contains(move!.point))
    }

    func testHoverCarriesTheTravelSinceTheLastPoint() {
        _ = pointer(.moved, 0, 0)
        let move = pointer(.moved, 0.1, 0.1)
        XCTAssertEqual(move?.delta.x ?? 0, 151.2, accuracy: 0.001)
        XCTAssertEqual(move?.delta.y ?? 0, 98.2, accuracy: 0.001)
    }

    // MARK: Buttons

    func testMoveWithNothingHeldIsAHover() {
        let move = pointer(.moved, 0.5, 0.5)
        XCTAssertEqual(move?.type, .mouseMoved)
        XCTAssertEqual(move?.clickState, 0)
    }

    func testLeftClickIsDownThenUpWithItsClickCount() {
        XCTAssertEqual(pointer(.began, 0.5, 0.5, clicks: 2)?.type, .leftMouseDown)
        let up = pointer(.ended, 0.5, 0.5, clicks: 2)
        XCTAssertEqual(up?.type, .leftMouseUp)
        XCTAssertEqual(up?.clickState, 2)
        XCTAssertEqual(up?.button, .left)
    }

    func testRightButtonIsASecondaryClick() {
        let down = pointer(.began, 0.5, 0.5, button: 2)
        XCTAssertEqual(down?.type, .rightMouseDown)
        XCTAssertEqual(down?.button, .right)
        XCTAssertEqual(pointer(.ended, 0.5, 0.5, button: 2)?.type, .rightMouseUp)
    }

    func testThirdButtonIsTheMiddleButton() {
        let down = pointer(.began, 0.5, 0.5, button: 3)
        XCTAssertEqual(down?.type, .otherMouseDown)
        XCTAssertEqual(down?.button, .center)
    }

    func testMoveWhileHeldDragsWithTheHeldButton() {
        _ = pointer(.began, 0.5, 0.5, button: 2, clicks: 1)
        let drag = pointer(.moved, 0.6, 0.5, button: 1)
        XCTAssertEqual(drag?.type, .rightMouseDragged)
        XCTAssertEqual(drag?.button, .right)
        XCTAssertEqual(drag?.clickState, 1)
    }

    func testSecondDownOfAHeldButtonIsIgnored() {
        XCTAssertNotNil(pointer(.began, 0.5, 0.5))
        XCTAssertNil(pointer(.began, 0.5, 0.5))
    }

    func testUpOfAButtonThatIsNotHeldIsIgnored() {
        XCTAssertNil(pointer(.ended, 0.5, 0.5))
        XCTAssertNil(pointer(.cancelled, 0.5, 0.5, button: 2))
    }

    func testCancelReleasesWithoutAClick() {
        _ = pointer(.began, 0.5, 0.5)
        let up = pointer(.cancelled, 0.5, 0.5)
        XCTAssertEqual(up?.type, .leftMouseUp)
        XCTAssertEqual(up?.clickState, 0)
    }

    func testModifiersRideOnTheEvent() {
        // Control-click: macOS apps open the context menu themselves.
        let down = pointer(.began, 0.5, 0.5, mod: CGEventFlags.maskControl.rawValue)
        XCTAssertEqual(down?.flags, CGEventFlags.maskControl.rawValue)
    }

    // MARK: Letting go

    func testReleaseAllLetsGoOfEveryHeldButtonWhereThePointerIs() {
        _ = pointer(.began, 0.1, 0.1)
        _ = pointer(.began, 0.2, 0.2, button: 2)
        let released = injection.releaseAll()

        XCTAssertEqual(released.map(\.type), [.leftMouseUp, .rightMouseUp])
        XCTAssertEqual(Set(released.map(\.clickState)), [0])
        XCTAssertEqual(released.first?.point, CGPoint(x: 1728 + 302.4, y: 196.4))
        XCTAssertTrue(injection.releaseAll().isEmpty)
        // Nothing is held any more: a move is a hover again.
        XCTAssertEqual(pointer(.moved, 0.3, 0.3)?.type, .mouseMoved)
    }

    func testReleaseAllWithNothingHeldDoesNothing() {
        XCTAssertTrue(injection.releaseAll().isEmpty)
    }

    // MARK: Scrolling

    private func scroll(_ phase: ReceiverInput.Scroll.Phase, _ dx: Double, _ dy: Double)
        -> PointerInjection.Wheel? {
        injection.apply(ReceiverInput.Scroll(phase: phase, dx: dx, dy: dy, mod: 0))
    }

    func testScrollPostsWholePointsAndKeepsTheRest() {
        XCTAssertNil(scroll(.began, 0.4, 0.6))
        XCTAssertEqual(scroll(.changed, 0.4, 0.6)?.dy, 1)
        let wheel = scroll(.changed, 0.4, 0.6)
        XCTAssertEqual(wheel?.dx, 1)
        XCTAssertEqual(wheel?.dy, 0)
    }

    func testScrollKeepsItsSign() {
        let wheel = scroll(.changed, -3.5, 12.25)
        XCTAssertEqual(wheel?.dx, -3)
        XCTAssertEqual(wheel?.dy, 12)
    }

    func testANewScrollForgetsTheLastOnesRest() {
        _ = scroll(.changed, 0, 0.9)
        XCTAssertNil(scroll(.ended, 0, 0))
        XCTAssertNil(scroll(.began, 0, 0.2))
    }

    func testScrollCarriesItsModifiers() {
        let wheel = injection.apply(ReceiverInput.Scroll(phase: .changed, dx: 0, dy: 5,
                                                        mod: CGEventFlags.maskShift.rawValue))
        XCTAssertEqual(wheel?.flags, CGEventFlags.maskShift.rawValue)
    }
}
