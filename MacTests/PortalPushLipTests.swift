import XCTest

/// How the push shows: the glass drop's shapes (PortalDrop), the lip before
/// macOS 26 (PortalBellLook), and the spring both move on.
final class PortalPushLipTests: XCTestCase {
    private func state(nearness: Double, pushing: Bool = false, last: TimeInterval = 0,
                       amount: Double = 0) -> PortalEdgeDetector.PushState {
        PortalEdgeDetector.PushState(edge: .top, along: 0.5,
                                     distance: (1 - nearness) * PortalEdgeDetector.nearDistance,
                                     pushing: pushing, start: 0, last: last, amount: amount)
    }

    // MARK: - The glass drop

    private let tip = CGPoint(x: 400, y: 0)
    private let topStrip = CGSize(width: 1000, height: 64)

    /// How far the dome reaches into the display.
    private func depth(_ drop: PortalDrop) -> CGFloat { drop.domeRadius * (1 - drop.domeSunk) }

    func testNothingShowsFarFromTheEdge() {
        let drop = PortalDrop.near(0, push: 0, domeAt: 400, tip: tip, on: .top)

        XCTAssertTrue(drop.isEmpty)
        let frames = drop.frames(on: .top, in: topStrip)
        XCTAssertEqual(frames.dome, .zero)
        XCTAssertEqual(frames.bead, .zero)
        XCTAssertEqual(frames.edge, .zero)
    }

    private func drop(atDistance distance: Double) -> PortalDrop {
        let nearness = 1 - min(distance / PortalEdgeDetector.nearDistance, 1)
        return PortalDrop.near(nearness, push: 0, domeAt: 400, tip: tip, on: .top)
    }

    func testItStartsSixteenPointsOutAndGrowsToANub() {
        // About half a menu bar (24 points) from the edge: nothing yet.
        XCTAssertTrue(drop(atDistance: 16).isEmpty)
        // In its upper half it starts and grows to a nub at the edge.
        let upper = drop(atDistance: 10), on = drop(atDistance: 0)
        XCTAssertGreaterThan(depth(upper), 1)
        XCTAssertLessThan(depth(upper), depth(on))
        XCTAssertGreaterThan(depth(on), 4)
        XCTAssertLessThan(depth(on), 6)
        // No bead without a push: the pointer is left alone.
        XCTAssertEqual(on.beadRadius, 0)
        XCTAssertEqual(on.frames(on: .top, in: topStrip).bead, .zero)
    }

    func testThePushFillsTheDropAndTakesInThePointer() {
        let resting = PortalDrop.near(1, push: 0, domeAt: 400, tip: tip, on: .top)
        let pushed = PortalDrop.near(1, push: 1, domeAt: 400, tip: tip, on: .top)

        XCTAssertGreaterThan(pushed.domeRadius, resting.domeRadius)
        XCTAssertGreaterThan(pushed.beadRadius, 0)
        // Deep enough to hold the arrow's tip and the top of its body.
        XCTAssertGreaterThan(depth(pushed), 20)
    }

    func testAThrowHardlyFillsIt() {
        let resting = PortalDrop.near(1, push: 0, domeAt: 400, tip: tip, on: .top)
        let thrown = PortalDrop.near(1, push: 0.3, domeAt: 400, tip: tip, on: .top)

        XCTAssertLessThan(thrown.domeRadius - resting.domeRadius, 0.15 * PortalDrop.pushRadius)
    }

    func testTheBeadSitsUnderTheArrowOnEveryEdge() {
        let size = CGSize(width: 64, height: 900)
        // On the right edge, 1 point in and 300 down: the bead is under the
        // arrow's body, down from the tip and towards the display.
        let right = PortalDrop.near(1, push: 1, domeAt: 300, tip: CGPoint(x: 300, y: 1), on: .right)
        let bead = right.frames(on: .right, in: size).bead
        XCTAssertEqual(bead.midX, size.width - 1 + 2, accuracy: 0.001)
        XCTAssertEqual(bead.midY, size.height - 300 - 3, accuracy: 0.001)

        let top = PortalDrop.near(1, push: 1, domeAt: 400, tip: tip, on: .top)
        let topBead = top.frames(on: .top, in: topStrip).bead
        XCTAssertEqual(topBead.midX, 402, accuracy: 0.001)
        XCTAssertEqual(topBead.midY, topStrip.height - 3, accuracy: 0.001)
    }

    func testTheDomeComesOutOfTheEdgeAndTheStripStaysBeyondIt() {
        let drop = PortalDrop.near(1, push: 0, domeAt: 300, tip: nil, on: .left)
        let frames = drop.frames(on: .left, in: CGSize(width: 64, height: 900))

        // Most of the dome is beyond the left edge ...
        XCTAssertEqual(frames.dome.midY, 900 - 300, accuracy: 0.001)
        XCTAssertGreaterThan(frames.dome.maxX, 0)
        XCTAssertLessThan(frames.dome.maxX, frames.dome.width / 2)
        // ... and the strip it runs into lies along the edge, a hair inside.
        XCTAssertGreaterThan(frames.edge.height, frames.edge.width)
        XCTAssertGreaterThan(frames.edge.maxX, 0)
        XCTAssertLessThanOrEqual(frames.edge.maxX, 0.5)
        XCTAssertEqual(frames.edge.midY, 900 - 300, accuracy: 0.001)
    }

    func testComingBackFormsTheDropAndLetsGo() {
        XCTAssertEqual(PortalDrop.arrival(at: 0), 0)
        XCTAssertEqual(PortalDrop.arrival(at: 0.08), 0.9, accuracy: 0.001)
        XCTAssertGreaterThan(PortalDrop.arrival(at: 0.2), 0)
        XCTAssertLessThan(PortalDrop.arrival(at: 0.2), 0.9)
        XCTAssertEqual(PortalDrop.arrival(at: 0.35), 0)
    }

    func testGoingThroughDrawsTheBeadInAndDrainsTheDome() {
        let from = PortalDrop.near(1, push: 1, domeAt: 380, tip: tip, on: .top)

        XCTAssertEqual(PortalDrop.drawnIn(from: from, at: 0, reduceMotion: false), from)
        let middle = PortalDrop.drawnIn(from: from, at: 0.5, reduceMotion: false)
        XCTAssertLessThan(middle.bead.y + middle.beadRadius, 0, "the bead is beyond the edge")
        XCTAssertLessThan(middle.domeRadius, from.domeRadius)
        XCTAssertGreaterThan(middle.domeCenter, from.domeCenter, "the dome follows the bead")
        let end = PortalDrop.drawnIn(from: from, at: 1, reduceMotion: false)
        XCTAssertEqual(end.domeRadius, 0, accuracy: 0.001)
        XCTAssertEqual(end.opacity, 0, accuracy: 0.001)

        // Reduce Motion: it only fades.
        let still = PortalDrop.drawnIn(from: from, at: 0.5, reduceMotion: true)
        XCTAssertEqual(still.domeRadius, from.domeRadius)
        XCTAssertEqual(still.bead, from.bead)
        XCTAssertEqual(still.opacity, 0.5, accuracy: 0.001)
    }

    // MARK: - The lip before macOS 26

    func testItEmergesAsThePointerNearsTheEdge() {
        let far = PortalBellLook.target(for: state(nearness: 0), at: 0)
        let half = PortalBellLook.target(for: state(nearness: 0.5), at: 0)
        let on = PortalBellLook.target(for: state(nearness: 1), at: 0)

        XCTAssertEqual(far, 0)
        XCTAssertGreaterThan(half, 0)
        XCTAssertLessThan(half, on)
        XCTAssertEqual(on, PortalBellLook.nearShare)
    }

    func testThePushGrowsItTheRestOfTheWay() {
        let rule = PortalEdgeDetector.pushRule
        let halfway = state(nearness: 1, pushing: true, last: rule.duration / 2, amount: rule.travel)
        let through = state(nearness: 1, pushing: true, last: rule.duration, amount: rule.travel)

        let middle = PortalBellLook.target(for: halfway, at: rule.duration / 2)
        XCTAssertGreaterThan(middle, PortalBellLook.nearShare)
        XCTAssertLessThan(middle, 1)
        XCTAssertEqual(PortalBellLook.target(for: through, at: rule.duration), 1, accuracy: 0.0001)
        // Let go: back to what being on the edge shows.
        XCTAssertEqual(PortalBellLook.target(for: halfway, at: 1), PortalBellLook.nearShare)
    }

    // MARK: - The spring

    private func run(_ spring: inout LipSpring, to target: Double, for seconds: Double) -> Double {
        var peak = spring.value
        for _ in 0..<Int(seconds * 120) {
            spring.step(to: target, dt: 1.0 / 120)
            peak = max(peak, spring.value)
        }
        return peak
    }

    func testCriticallyDampedSettlesWithoutOvershoot() {
        var spring = LipSpring(response: 0.2, damping: 1)

        let peak = run(&spring, to: 1, for: 1)

        XCTAssertLessThanOrEqual(peak, 1.0001)
        XCTAssertTrue(spring.settled(at: 1))
    }

    func testTheLipsSpringOvershootsALittleAndSettles() {
        var spring = LipSpring(response: 0.2, damping: 0.72)

        let peak = run(&spring, to: 1, for: 1)

        XCTAssertGreaterThan(peak, 1.01)
        XCTAssertLessThan(peak, 1.1)
        XCTAssertTrue(spring.settled(at: 1))
    }

    func testItSettlesWithinAboutAThirdOfASecond() {
        var spring = LipSpring(value: 1, response: 0.1, damping: 0.8)

        _ = run(&spring, to: PortalBellLook.nearShare, for: 0.35)

        XCTAssertTrue(spring.settled(at: PortalBellLook.nearShare))
    }

    func testTheDropsNearnessSpringSettlesWithinAboutHalfASecond() {
        var spring = LipSpring(response: 0.13, damping: 0.62)

        _ = run(&spring, to: 1, for: 0.5)

        XCTAssertTrue(spring.settled(at: 1))
    }

    func testALongFrameDoesNotBlowUp() {
        var spring = LipSpring(response: 0.2, damping: 0.72)

        spring.step(to: 1, dt: 1.0 / 30)

        XCTAssertTrue(spring.value.isFinite)
        XCTAssertLessThan(abs(spring.value), 2)
    }
}

// MARK: - Comings and goings

private final class RecordingLook: PortalLipLook {
    let thickness: CGFloat = 64
    let view = NSView()
    var sizes: [CGSize] = []
    var steps = 0
    /// What `step` answers: still moving, or come to rest.
    var moving = true

    func place(on edge: PortalWire.Edge, size: CGSize) { sizes.append(size) }
    func wentThrough(at now: TimeInterval) {}
    func cameBack(at now: TimeInterval) {}
    func step(_ state: PortalEdgeDetector.PushState?, now: TimeInterval, dt: Double,
              reduceMotion: Bool) -> Bool {
        steps += 1
        return moving
    }
}

private final class RecordingSurface: PortalLipSurface {
    var frame: NSRect?
    var shown = false
    var closed = false

    func show(_ view: NSView, frame: NSRect) {
        self.frame = frame
        shown = true
    }
    func hide() { shown = false }
    func close() {
        shown = false
        closed = true
    }
}

/// The virtual display's frame as the lip sees it; nil once it is gone.
private final class Screen {
    var frame: NSRect? = NSRect(x: 0, y: 0, width: 1000, height: 600)
}

/// When the drop draws, rests, follows its display and goes: a look and a
/// surface that only record, on the main run loop.
final class PortalPushLipLifecycleTests: XCTestCase {
    private let look = RecordingLook()
    private let surface = RecordingSurface()
    private let screen = Screen()
    private lazy var lip = PortalPushLip(look: { [look] in look }, surface: surface,
                                         screenFrame: { [screen] _ in screen.frame })
    private let atTheTop = PortalEdgeDetector.PushState(edge: .top, along: 0.5, distance: 0,
                                                        pushing: false, start: 0, last: 0, amount: 0)

    override func tearDown() {
        lip.close()
        spin(for: 0.05)
        super.tearDown()
    }

    @discardableResult
    private func spin(until done: () -> Bool, timeout: TimeInterval = 2) -> Bool {
        let end = Date(timeIntervalSinceNow: timeout)
        while !done(), Date() < end { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01)) }
        return done()
    }

    private func spin(for seconds: TimeInterval) {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds))
    }

    private func rested() -> Bool { look.steps > 0 && !lip.isDrawing }

    func testADropThatComesToRestStopsDrawingAndStays() {
        lip.post(atTheTop, display: 1)
        XCTAssertTrue(spin { self.look.steps > 0 })
        XCTAssertTrue(surface.shown)
        XCTAssertEqual(surface.frame, NSRect(x: 0, y: 536, width: 1000, height: 64))
        XCTAssertTrue(lip.isDrawing)

        look.moving = false

        XCTAssertTrue(spin { !self.lip.isDrawing })
        XCTAssertTrue(surface.shown)
    }

    func testGoneFromTheEdgeTheDropGoes() {
        look.moving = false
        lip.post(atTheTop, display: 1)
        XCTAssertTrue(spin(until: rested))

        lip.post(nil, display: 1)

        XCTAssertTrue(spin { !self.surface.shown })
        XCTAssertTrue(spin { !self.lip.isDrawing })
    }

    func testItFollowsItsDisplayResizedInPlace() {
        look.moving = false
        lip.post(atTheTop, display: 1)
        XCTAssertTrue(spin(until: rested))

        screen.frame = NSRect(x: 0, y: 0, width: 1600, height: 900)
        NotificationCenter.default.post(name: NSApplication.didChangeScreenParametersNotification,
                                        object: nil)

        XCTAssertTrue(spin { self.surface.frame == NSRect(x: 0, y: 836, width: 1600, height: 64) })
        XCTAssertEqual(look.sizes.last, CGSize(width: 1600, height: 64))
        XCTAssertTrue(surface.shown)
        XCTAssertTrue(spin { !self.lip.isDrawing })
    }

    func testADisplayThatIsGoneTakesTheDropAlong() {
        look.moving = false
        lip.post(atTheTop, display: 1)
        XCTAssertTrue(spin(until: rested))

        screen.frame = nil
        NotificationCenter.default.post(name: NSApplication.didChangeScreenParametersNotification,
                                        object: nil)

        XCTAssertTrue(spin { !self.surface.shown })
        XCTAssertTrue(spin { !self.lip.isDrawing })
    }

    func testClosingTakesTheDropAwayAndNothingDrawsAfter() {
        lip.post(atTheTop, display: 1)
        XCTAssertTrue(spin { self.look.steps > 0 })

        lip.close()

        XCTAssertTrue(spin { self.surface.closed })
        XCTAssertFalse(lip.isDrawing)
        let steps = look.steps
        lip.post(atTheTop, display: 1)
        lip.cameBack()
        lip.wentThrough()
        spin(for: 0.1)
        XCTAssertEqual(look.steps, steps)
        XCTAssertFalse(lip.isDrawing)
        XCTAssertFalse(surface.shown)
    }
}
