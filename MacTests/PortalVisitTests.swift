import XCTest

/// The receiving Mac's rules for the sender's pointer on its desktop
/// (PROTOCOL.md 6.8).
final class PortalVisitTests: XCTestCase {
    private let screen = CGRect(x: 0, y: 0, width: 2048, height: 1152)
    private var windowed: PortalVisit.Geometry {
        PortalVisit.Geometry(video: CGRect(x: 322, y: 131, width: 1402, height: 789),
                             screen: screen, fullscreen: false)
    }
    /// A 16:10 stream on the 16:9 screen: bars left and right.
    private var fullscreen: PortalVisit.Geometry {
        PortalVisit.Geometry(video: CGRect(x: 102.4, y: 0, width: 1843.2, height: 1152),
                             screen: screen, fullscreen: true)
    }
    private var sequence: UInt64 = 0
    /// The clock the visits see; the tests move it.
    private var now: TimeInterval = 100

    private func isDesktop(_ point: CGPoint) -> Bool { screen.contains(point) }
    private func bounds(_ point: CGPoint) -> CGRect? { screen.contains(point) ? screen : nil }

    private func visit(at normalized: CGPoint = CGPoint(x: 0.5, y: 0), over edge: PortalWire.Edge = .top,
                       geometry: PortalVisit.Geometry? = nil) -> PortalVisit? {
        PortalVisit(leavingAt: normalized, over: edge, geometry: geometry ?? windowed,
                    now: now, isDesktop: isDesktop)
    }

    private func apply(_ visit: inout PortalVisit, _ input: PortalWire.Input,
                       travel: CGPoint = .zero, flags: CGEventFlags = []) -> [PortalVisit.Injection] {
        sequence += 1
        return visit.apply(PortalWire.InputMessage(input: input, sequence: sequence, travel: travel,
                                                   flags: flags.rawValue), now: now, bounds: bounds)
    }

    // MARK: Where it starts

    func testOpenEdgesOfAWindowAreTheOnesWithDesktopBeyond() {
        XCTAssertEqual(PortalVisit.openEdges(of: windowed, isDesktop: isDesktop),
                       Set(PortalWire.Edge.allCases))

        // Pushed into the top-left corner of the screen.
        let corner = PortalVisit.Geometry(video: CGRect(x: 0, y: 0, width: 1402, height: 789),
                                          screen: screen, fullscreen: false)
        XCTAssertEqual(PortalVisit.openEdges(of: corner, isDesktop: isDesktop), [.right, .bottom])
    }

    func testStartsJustOutsideTheEdgeItLeftOver() {
        XCTAssertEqual(visit(at: CGPoint(x: 0.5, y: 0), over: .top)?.position, CGPoint(x: 1023, y: 129))
        XCTAssertEqual(visit(at: CGPoint(x: 1, y: 0.5), over: .right)?.position,
                       CGPoint(x: 1725, y: 525.5))
    }

    func testNoDesktopAtThatSpotMeansNoVisit() {
        let flush = PortalVisit.Geometry(video: CGRect(x: 646, y: 131, width: 1402, height: 789),
                                         screen: screen, fullscreen: false)

        XCTAssertNil(visit(at: CGPoint(x: 1, y: 0.5), over: .right, geometry: flush))
    }

    func testFullscreenOpensOnlyTheTopAndLandsOnTheTopRow() {
        XCTAssertEqual(PortalVisit.openEdges(of: fullscreen, isDesktop: isDesktop), [.top])
        XCTAssertNil(visit(over: .left, geometry: fullscreen))
        // Half way across the video, not half way across the screen's bars.
        XCTAssertEqual(visit(at: CGPoint(x: 0.25, y: 0), over: .top, geometry: fullscreen)?.position,
                       CGPoint(x: 102.4 + 460.8, y: 0))
    }

    // MARK: Moving

    func testFollowsTheRunningTotal() {
        var visit = visit()!

        XCTAssertEqual(apply(&visit, .move, travel: CGPoint(x: 10, y: -20)),
                       [.move(to: CGPoint(x: 1033, y: 109), step: CGPoint(x: 10, y: -20), dragging: nil)])
        // A step that never arrived is made up by the next total.
        XCTAssertEqual(apply(&visit, .move, travel: CGPoint(x: 40, y: -25)),
                       [.move(to: CGPoint(x: 1063, y: 104), step: CGPoint(x: 30, y: -5), dragging: nil)])
        XCTAssertEqual(apply(&visit, .move, travel: CGPoint(x: 40, y: -25)), [])
    }

    func testStopsAtTheEdgeOfTheScreen() {
        var visit = visit()!

        _ = apply(&visit, .move, travel: CGPoint(x: 0, y: -500))
        XCTAssertEqual(visit.position, CGPoint(x: 1023, y: 0))

        // And comes straight back, without first unwinding the overshoot.
        _ = apply(&visit, .move, travel: CGPoint(x: 0, y: -490))
        XCTAssertEqual(visit.position, CGPoint(x: 1023, y: 10))
    }

    func testAClickLandsWhereItsOwnTravelSays() {
        var visit = visit()!

        let injections = apply(&visit, .button(number: 0, down: true, clicks: 2),
                               travel: CGPoint(x: 7, y: -9))

        XCTAssertEqual(injections, [
            .move(to: CGPoint(x: 1030, y: 120), step: CGPoint(x: 7, y: -9), dragging: nil),
            .button(number: 0, down: true, clicks: 2, at: CGPoint(x: 1030, y: 120)),
        ])
    }

    func testMovesWithAButtonHeldAreDrags() {
        var visit = visit()!
        _ = apply(&visit, .button(number: 1, down: true, clicks: 1))

        let injections = apply(&visit, .move, travel: CGPoint(x: 5, y: 0))

        XCTAssertEqual(injections, [.move(to: CGPoint(x: 1028, y: 129), step: CGPoint(x: 5, y: 0),
                                          dragging: 1)])
        XCTAssertTrue(visit.dragging)
    }

    // MARK: Keys

    func testKeysAndScrollPassThrough() {
        var visit = visit()!

        XCTAssertEqual(apply(&visit, .key(code: 4, down: true, modifier: false, repeated: true)),
                       [.key(code: 4, down: true, repeated: true)])
        XCTAssertEqual(apply(&visit, .scroll(dx: 0, dy: -3, pixels: false)),
                       [.scroll(dx: 0, dy: -3, pixels: false)])
    }

    func testAModifierChangeBecomesAPressOrARelease() {
        var visit = visit()!

        XCTAssertEqual(apply(&visit, .key(code: 56, down: true, modifier: true, repeated: false),
                             flags: .maskShift), [.key(code: 56, down: true, repeated: false)])
        XCTAssertEqual(visit.flags, .maskShift)
        XCTAssertEqual(apply(&visit, .key(code: 56, down: true, modifier: true, repeated: false)),
                       [.key(code: 56, down: false, repeated: false)])
    }

    /// Both Shift keys: the flag stays set while one of them is released.
    func testTheSecondShiftKeyIsReleasedOnItsOwn() {
        var visit = visit()!
        _ = apply(&visit, .key(code: 56, down: true, modifier: true, repeated: false), flags: .maskShift)
        _ = apply(&visit, .key(code: 60, down: true, modifier: true, repeated: false), flags: .maskShift)

        XCTAssertEqual(apply(&visit, .key(code: 60, down: true, modifier: true, repeated: false),
                             flags: .maskShift), [.key(code: 60, down: false, repeated: false)])
        XCTAssertEqual(apply(&visit, .key(code: 56, down: true, modifier: true, repeated: false)),
                       [.key(code: 56, down: false, repeated: false)])
    }

    func testAModifierReleaseThisVisitNeverSawPressedIsNothing() {
        var visit = visit()!

        XCTAssertEqual(apply(&visit, .key(code: 55, down: true, modifier: true, repeated: false)), [])
        XCTAssertEqual(apply(&visit, .key(code: 0, down: true, modifier: true, repeated: false),
                             flags: .maskShift), [], "not a modifier key")
    }

    func testCapsLockFollowsItsFlag() {
        var visit = visit()!

        XCTAssertEqual(apply(&visit, .key(code: 57, down: true, modifier: true, repeated: false),
                             flags: .maskAlphaShift), [.key(code: 57, down: true, repeated: false)])
        XCTAssertEqual(apply(&visit, .key(code: 57, down: true, modifier: true, repeated: false)),
                       [.key(code: 57, down: false, repeated: false)])
    }

    func testEverythingHeldIsReleasedAtTheEnd() {
        var visit = visit()!
        _ = apply(&visit, .button(number: 0, down: true, clicks: 1))
        _ = apply(&visit, .key(code: 4, down: true, modifier: false, repeated: false))
        _ = apply(&visit, .key(code: 55, down: true, modifier: true, repeated: false), flags: .maskCommand)
        _ = apply(&visit, .key(code: 9, down: true, modifier: false, repeated: false), flags: .maskCommand)
        _ = apply(&visit, .key(code: 9, down: false, modifier: false, repeated: false), flags: .maskCommand)

        XCTAssertEqual(visit.releaseAll(), [
            .button(number: 0, down: false, clicks: 1, at: CGPoint(x: 1023, y: 129)),
            .key(code: 4, down: false, repeated: false),
            .key(code: 55, down: false, repeated: false),
        ])
        XCTAssertEqual(visit.flags, [])
        XCTAssertFalse(visit.dragging)
        XCTAssertEqual(visit.releaseAll(), [])
    }

    func testAGestureIsFollowedFromItsBeginningToItsEnd() {
        var visit = visit()!
        func swipe(_ phase: PortalWire.GesturePhase, _ value: Double, velocity: Double = 0) -> PortalWire.Input {
            .gesture(.swipeVertical, phase: phase, value: value, velocity: velocity, inverted: true)
        }

        // Without its beginning there is nothing to follow.
        XCTAssertEqual(apply(&visit, swipe(.changed, 0.1)), [])
        XCTAssertEqual(apply(&visit, swipe(.ended, 0.1)), [])

        XCTAssertEqual(apply(&visit, swipe(.began, 0.01)),
                       [.gesture(.swipeVertical, phase: .began, value: 0.01, velocity: 0, inverted: true)])
        XCTAssertEqual(apply(&visit, swipe(.changed, 0.2)),
                       [.gesture(.swipeVertical, phase: .changed, value: 0.2, velocity: 0, inverted: true)])
        XCTAssertEqual(apply(&visit, swipe(.ended, 0.3, velocity: 3)),
                       [.gesture(.swipeVertical, phase: .ended, value: 0.3, velocity: 3, inverted: true)])
        XCTAssertEqual(visit.releaseAll(), [])
    }

    func testAGestureLeftHalfDoneIsCancelledAtTheEnd() {
        var visit = visit()!
        _ = apply(&visit, .gesture(.swipeVertical, phase: .began, value: 0.01, velocity: 0, inverted: true))
        _ = apply(&visit, .gesture(.swipeVertical, phase: .changed, value: 0.2, velocity: 0, inverted: true))

        XCTAssertEqual(visit.releaseAll(), [
            .gesture(.swipeVertical, phase: .cancelled, value: 0.2, velocity: 0, inverted: true),
        ])
        XCTAssertEqual(visit.releaseAll(), [])
    }

    func testAZoomLeftHalfDoneEndsWithoutAnotherStep() {
        var visit = visit()!
        _ = apply(&visit, .gesture(.zoom, phase: .began, value: 0.01, velocity: 0, inverted: false))
        _ = apply(&visit, .gesture(.zoom, phase: .changed, value: 0.05, velocity: 0, inverted: false))

        XCTAssertEqual(visit.releaseAll(), [
            .gesture(.zoom, phase: .cancelled, value: 0, velocity: 0, inverted: false),
        ])
    }

    // MARK: Going back

    func testReentersWhenBackOverTheVideo() {
        var visit = visit()!
        XCTAssertNil(visit.reentry(into: windowed) { _ in true })

        _ = apply(&visit, .move, travel: CGPoint(x: 0, y: 5))

        let back = visit.reentry(into: windowed) { _ in true }
        XCTAssertEqual(back?.x ?? -1, 0.5, accuracy: 0.001)
        XCTAssertEqual(back?.y ?? -1, 3.0 / 789, accuracy: 0.001)
    }

    func testADragOrAWindowOnTopKeepsThePointerOut() {
        var visit = visit()!
        _ = apply(&visit, .move, travel: CGPoint(x: 0, y: 5))
        XCTAssertNil(visit.reentry(into: windowed) { _ in false })

        _ = apply(&visit, .button(number: 0, down: true, clicks: 1), travel: CGPoint(x: 0, y: 5))
        XCTAssertNil(visit.reentry(into: windowed) { _ in true })
    }

    /// Left just below the menu bar, this Mac's hidden cursor keeps the
    /// menu bar open over a fullscreen picture.
    func testBackInAFullscreenVideoTheCursorRestsWellBelowTheMenuBar() {
        var visit = visit(at: CGPoint(x: 0.25, y: 0), geometry: fullscreen)!
        now += PortalVisit.fullscreenSettle
        _ = apply(&visit, .move, travel: CGPoint(x: 0, y: 64))

        XCTAssertEqual(visit.resting(in: fullscreen), CGPoint(x: 102.4 + 460.8, y: 576))
        XCTAssertNil(self.visit()!.resting(in: windowed), "a window has no menu bar to hold open")
    }

    func testFullscreenHoldsThePointerInTheTopStrip() {
        var visit = visit(geometry: fullscreen)!
        XCTAssertNil(visit.reentry(into: fullscreen) { _ in true })

        now += PortalVisit.fullscreenSettle
        _ = apply(&visit, .move, travel: CGPoint(x: 0, y: PortalVisit.fullscreenStrip - 1))
        XCTAssertNil(visit.reentry(into: fullscreen) { _ in true })

        _ = apply(&visit, .move, travel: CGPoint(x: 0, y: 64))
        // The menu bar is still on top there until the pointer clears it.
        XCTAssertNil(visit.reentry(into: fullscreen) { _ in false })
        XCTAssertNotNil(visit.reentry(into: fullscreen) { _ in true })
    }

    /// The menu bar slides in once the pointer rests on the top row, and a
    /// hand that just pushed through the edge is still pushing.
    func testFullscreenThePointerRestsWhereItLandedForAMoment() {
        var visit = visit(geometry: fullscreen)!
        let landed = visit.position

        now += PortalVisit.fullscreenSettle - 0.01
        XCTAssertEqual(apply(&visit, .move, travel: CGPoint(x: 3, y: -40)), [])
        XCTAssertEqual(visit.position, landed)
        XCTAssertEqual(apply(&visit, .button(number: 0, down: true, clicks: 1),
                             travel: CGPoint(x: 3, y: -40)),
                       [.button(number: 0, down: true, clicks: 1, at: landed)],
                       "a click still goes through")
        _ = apply(&visit, .button(number: 0, down: false, clicks: 1), travel: CGPoint(x: 3, y: -40))

        // Afterwards it moves on from there: what the hand did meanwhile is gone.
        now += 0.01
        XCTAssertEqual(apply(&visit, .move, travel: CGPoint(x: 8, y: -30)),
                       [.move(to: CGPoint(x: landed.x + 5, y: landed.y + 10),
                              step: CGPoint(x: 5, y: 10), dragging: nil)])
    }

    func testAWindowedVisitMovesAtOnce() {
        var visit = visit()!
        let landed = visit.position
        XCTAssertEqual(apply(&visit, .move, travel: CGPoint(x: 4, y: 0)),
                       [.move(to: CGPoint(x: landed.x + 4, y: landed.y),
                              step: CGPoint(x: 4, y: 0), dragging: nil)])
    }
}
