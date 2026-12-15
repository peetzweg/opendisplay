import XCTest

/// The sender's side of the input portal as a whole (PROTOCOL.md 6.8):
/// what happens to this Mac's mouse and keyboard while the pointer is on
/// the receiving Mac, and every way control comes back.
final class PortalSenderTests: XCTestCase {
    private let bounds = CGRect(x: -400, y: -1440, width: 2560, height: 1440)
    private var right: CGPoint { CGPoint(x: bounds.maxX - 1, y: -720) }
    private var now: TimeInterval = 100

    private func sender() -> PortalSender {
        var sender = PortalSender()
        _ = sender.setEdges(Set(PortalWire.Edge.allCases))
        return sender
    }

    private func handle(_ sender: inout PortalSender, _ event: PortalSender.Event,
                        flags: CGEventFlags = [], secureInput: Bool = false) -> PortalSender.Outcome {
        sender.handle(event, flags: flags, now: now, bounds: bounds,
                      secureInput: { secureInput }) { self.bounds.contains($0) }
    }

    /// Pushes right until the pointer leaves; the receiver answers.
    private func leave(_ sender: inout PortalSender, flags: CGEventFlags = [],
                       answered: Bool = true) -> PortalSender.Outcome {
        var outcome = PortalSender.Outcome()
        for _ in 0..<100 where outcome.change == nil {
            now += 0.008
            outcome = handle(&sender, .move(location: right, dx: 3, dy: 0), flags: flags)
        }
        if answered { sender.alive(now: now) }
        return outcome
    }

    private func inputs(_ outcome: PortalSender.Outcome) -> [PortalWire.Input] {
        outcome.messages.map(\.input)
    }

    // MARK: Leaving

    func testAtHomeEverythingIsDeliveredAndNothingSent() {
        var sender = sender()

        for event: PortalSender.Event in [.move(location: CGPoint(x: 0, y: -700), dx: 4, dy: 1),
                                          .key(code: 0, down: true, repeated: false),
                                          .button(number: 0, down: true, clicks: 1)] {
            XCTAssertEqual(handle(&sender, event), PortalSender.Outcome())
        }
        XCTAssertFalse(sender.away)
    }

    func testThePushOutLeaves() {
        var sender = sender()

        let outcome = leave(&sender)

        XCTAssertTrue(sender.away)
        XCTAssertFalse(outcome.deliver)
        XCTAssertEqual(outcome.change, .left(over: .right))
        guard case let .leave(point, edge)? = inputs(outcome).first else { return XCTFail() }
        XCTAssertEqual(edge, .right)
        XCTAssertEqual(point.y, 0.5, accuracy: 0.001)
    }

    func testSecureInputKeepsThePointerHome() {
        var sender = sender()
        var outcome = PortalSender.Outcome()

        for _ in 0..<100 where outcome.change == nil {
            now += 0.008
            outcome = handle(&sender, .move(location: right, dx: 3, dy: 0), secureInput: true)
        }

        XCTAssertEqual(outcome.change, .heldBySecureInput)
        XCTAssertTrue(outcome.deliver)
        XCTAssertTrue(outcome.messages.isEmpty)
        XCTAssertFalse(sender.away)
    }

    // MARK: Away

    func testAwayInputIsForwardedAndKeptFromThisMac() {
        var sender = sender()
        _ = leave(&sender)

        let move = handle(&sender, .move(location: right, dx: 5, dy: -2))
        let drag = handle(&sender, .drag(dx: 1, dy: 1))
        let click = handle(&sender, .button(number: 0, down: true, clicks: 2))
        let scroll = handle(&sender, .scroll(dx: 0, dy: -12, pixels: true))
        let key = handle(&sender, .key(code: 4, down: true, repeated: false), flags: .maskShift)

        for outcome in [move, drag, click, scroll, key] {
            XCTAssertFalse(outcome.deliver)
            XCTAssertNil(outcome.change)
        }
        XCTAssertEqual(inputs(move), [.move])
        XCTAssertEqual(move.messages.first?.travel, CGPoint(x: 5, y: -2))
        XCTAssertEqual(drag.messages.first?.travel, CGPoint(x: 6, y: -1))
        XCTAssertEqual(inputs(click), [.button(number: 0, down: true, clicks: 2)])
        XCTAssertEqual(click.messages.first?.travel, CGPoint(x: 6, y: -1))
        XCTAssertEqual(inputs(scroll), [.scroll(dx: 0, dy: -12, pixels: true)])
        XCTAssertEqual(inputs(key), [.key(code: 4, down: true, modifier: false, repeated: false)])
        XCTAssertEqual(key.messages.first?.flags, CGEventFlags.maskShift.rawValue)
    }

    func testAwayGesturesAreForwardedAndOtherTouchesSwallowed() {
        var sender = sender()
        let swipe = PortalSender.Event.gesture(.swipeVertical, phase: .began, value: 0.01,
                                               velocity: 0, inverted: true)

        // At home the Dock and the apps of this Mac get them.
        XCTAssertEqual(handle(&sender, swipe), PortalSender.Outcome())
        XCTAssertEqual(handle(&sender, .touch), PortalSender.Outcome())

        _ = leave(&sender)
        let forwarded = handle(&sender, swipe)
        XCTAssertFalse(forwarded.deliver)
        XCTAssertEqual(inputs(forwarded), [.gesture(.swipeVertical, phase: .began, value: 0.01,
                                                    velocity: 0, inverted: true)])
        let touch = handle(&sender, .touch)
        XCTAssertFalse(touch.deliver)
        XCTAssertEqual(touch.messages, [])
    }

    func testTheCounterOnlyGrowsAcrossVisits() {
        var sender = sender()
        var sequences: [UInt64] = leave(&sender).messages.map(\.sequence)
        sequences += handle(&sender, .move(location: right, dx: 1, dy: 0)).messages.map(\.sequence)
        sequences += sender.close("test").messages.map(\.sequence)
        sequences += leave(&sender).messages.map(\.sequence)

        XCTAssertEqual(sequences, sequences.sorted())
        XCTAssertEqual(Set(sequences).count, sequences.count)
        XCTAssertEqual(sequences.count, 4)
    }

    func testAnEmptyScrollIsSwallowed() {
        var sender = sender()
        _ = leave(&sender)

        let outcome = handle(&sender, .scroll(dx: 0, dy: 0, pixels: true))

        XCTAssertFalse(outcome.deliver)
        XCTAssertTrue(outcome.messages.isEmpty)
    }

    func testModifiersAreForwardedAsChanges() {
        var sender = sender()
        _ = leave(&sender)

        let outcome = handle(&sender, .modifier(code: 56), flags: .maskShift)

        XCTAssertFalse(outcome.deliver)
        XCTAssertEqual(inputs(outcome), [.key(code: 56, down: true, modifier: true, repeated: false)])
        XCTAssertEqual(outcome.messages.first?.flags, CGEventFlags.maskShift.rawValue)
    }

    /// Command was down on this Mac before the pointer left (the app
    /// switcher is open, say). It stays this Mac's: the receiver must not
    /// see it held, and its release must reach this Mac.
    func testWhatWasHeldAtTheLeaveStaysThisMacs() {
        var sender = sender()
        let leaving = leave(&sender, flags: .maskCommand)
        XCTAssertEqual(leaving.messages.first?.flags, 0)

        let click = handle(&sender, .button(number: 0, down: true, clicks: 1), flags: .maskCommand)
        XCTAssertEqual(click.messages.first?.flags, 0)

        let released = handle(&sender, .modifier(code: 55), flags: [])
        XCTAssertTrue(released.deliver)
        XCTAssertTrue(released.messages.isEmpty)

        // Pressed again while away, it is the receiver's.
        let pressed = handle(&sender, .modifier(code: 55), flags: .maskCommand)
        XCTAssertFalse(pressed.deliver)
        XCTAssertEqual(pressed.messages.first?.flags, CGEventFlags.maskCommand.rawValue)
    }

    func testAKeyThatWentDownAtHomeIsReleasedAtHome() {
        var sender = sender()
        _ = leave(&sender)

        let stray = handle(&sender, .key(code: 0, down: false, repeated: false))
        XCTAssertTrue(stray.deliver)
        XCTAssertTrue(stray.messages.isEmpty)

        _ = handle(&sender, .key(code: 0, down: true, repeated: false))
        let release = handle(&sender, .key(code: 0, down: false, repeated: false))
        XCTAssertFalse(release.deliver)
        XCTAssertEqual(inputs(release), [.key(code: 0, down: false, modifier: false, repeated: false)])
    }

    /// An arrow key held while the pointer crosses keeps repeating: that
    /// is still this Mac's key, and so is its release.
    func testAKeyHeldAtTheLeaveKeepsRepeatingAtHome() {
        var sender = sender()
        _ = leave(&sender)

        let repeating = handle(&sender, .key(code: 123, down: true, repeated: true))
        XCTAssertTrue(repeating.deliver)
        XCTAssertTrue(repeating.messages.isEmpty)

        let released = handle(&sender, .key(code: 123, down: false, repeated: false))
        XCTAssertTrue(released.deliver)
        XCTAssertTrue(released.messages.isEmpty)

        // Pressed while away, its repeats go with it.
        _ = handle(&sender, .key(code: 123, down: true, repeated: false))
        let forwarded = handle(&sender, .key(code: 123, down: true, repeated: true))
        XCTAssertFalse(forwarded.deliver)
        XCTAssertEqual(inputs(forwarded), [.key(code: 123, down: true, modifier: false, repeated: true)])
    }

    // MARK: Coming home

    func testTheReceiverHandsThePointerBack() {
        var sender = sender()
        _ = leave(&sender)

        let outcome = sender.enter(at: CGPoint(x: 1, y: 0.5), bounds: bounds, now: now)

        XCTAssertFalse(sender.away)
        XCTAssertTrue(outcome.messages.isEmpty, "the receiver knows already")
        XCTAssertEqual(outcome.change, .home(reason: "re-entered the display",
                                             landing: CGPoint(x: bounds.maxX - 3, y: -720)))
        XCTAssertEqual(handle(&sender, .key(code: 0, down: true, repeated: false)),
                       PortalSender.Outcome())
    }

    /// The lip shows where it came back, before the first move.
    func testComingBackSaysWhichEdgeItCameThrough() {
        var sender = sender()
        _ = leave(&sender)
        XCTAssertNil(sender.push(at: now))

        _ = sender.enter(at: CGPoint(x: 1, y: 0.5), bounds: bounds, now: now) { self.bounds.contains($0) }

        let push = sender.push(at: now)
        XCTAssertEqual(push?.edge, .right)
        XCTAssertEqual(push?.along ?? 0, 0.5, accuracy: 0.001)
        XCTAssertEqual(push?.pushing, false)
    }

    func testANewDisplayForgetsWhereThePointerWas() {
        var sender = sender()
        _ = leave(&sender)
        _ = sender.enter(at: CGPoint(x: 1, y: 0.5), bounds: bounds, now: now) { self.bounds.contains($0) }
        XCTAssertNotNil(sender.push(at: now))

        sender.forgetPointer()

        XCTAssertNil(sender.push(at: now))
    }

    func testATurnedAwayVisitShowsNothingComingBack() {
        var sender = sender()
        _ = leave(&sender, answered: false)

        _ = sender.enter(at: CGPoint(x: 1, y: 0.5), bounds: bounds, now: now) { self.bounds.contains($0) }

        XCTAssertNil(sender.push(at: now))
    }

    func testTheEscapeShortcutComesHomeAndTellsTheReceiver() {
        var sender = sender()
        _ = leave(&sender)
        let hatch: CGEventFlags = [.maskControl, .maskAlternate, .maskCommand]

        let outcome = handle(&sender, .key(code: 53, down: true, repeated: false), flags: hatch)

        XCTAssertFalse(sender.away)
        XCTAssertFalse(outcome.deliver, "the shortcut itself is nobody's keystroke")
        XCTAssertEqual(inputs(outcome), [.cancel])
        XCTAssertEqual(outcome.change, .home(reason: "escape shortcut", landing: nil))
    }

    func testPlainEscapeIsJustAKey() {
        var sender = sender()
        _ = leave(&sender)

        let outcome = handle(&sender, .key(code: 53, down: true, repeated: false), flags: .maskCommand)

        XCTAssertTrue(sender.away)
        XCTAssertEqual(inputs(outcome), [.key(code: 53, down: true, modifier: false, repeated: false)])
    }

    func testNoAnswerFromTheReceiverComesHomeQuickly() {
        var sender = sender()
        _ = leave(&sender, answered: false)

        now += PortalSender.answerTimeout - 0.1
        XCTAssertTrue(sender.tick(now: now, secureInput: false).messages.isEmpty)
        now += 0.2
        let outcome = sender.tick(now: now, secureInput: false)

        XCTAssertFalse(sender.away)
        XCTAssertEqual(inputs(outcome), [.cancel])
        XCTAssertEqual(outcome.change, .home(reason: "no answer from the receiver", landing: nil))
    }

    func testAQuietReceiverLosesThePointer() {
        var sender = sender()
        _ = leave(&sender)

        now += 1
        sender.alive(now: now)
        now += PortalSender.heartbeatTimeout - 0.1
        XCTAssertTrue(sender.away)
        XCTAssertFalse(handle(&sender, .move(location: right, dx: 1, dy: 0)).deliver)
        now += 0.2
        // Found on the next event too, which then is this Mac's again.
        let outcome = handle(&sender, .move(location: right, dx: 1, dy: 0))

        XCTAssertFalse(sender.away)
        XCTAssertTrue(outcome.deliver)
        XCTAssertEqual(outcome.change, .home(reason: "no heartbeat from the receiver", landing: nil))
    }

    /// Nobody is touching the mouse: the watchdog's tick finds it.
    func testAQuietReceiverLosesThePointerWithoutAnEvent() {
        var sender = sender()
        _ = leave(&sender)

        now += PortalSender.heartbeatTimeout - 0.1
        XCTAssertEqual(sender.tick(now: now, secureInput: false), PortalSender.Outcome())
        now += 0.2
        let outcome = sender.tick(now: now, secureInput: false)

        XCTAssertFalse(sender.away)
        XCTAssertEqual(inputs(outcome), [.cancel])
        XCTAssertEqual(outcome.change, .home(reason: "no heartbeat from the receiver", landing: nil))
    }

    func testSecureInputTurningOnWhileAwayComesHome() {
        var sender = sender()
        _ = leave(&sender)

        let outcome = sender.tick(now: now, secureInput: true)

        XCTAssertFalse(sender.away)
        XCTAssertEqual(inputs(outcome), [.cancel])
    }

    func testClosingBringsThePointerHomeOnce() {
        var sender = sender()
        _ = leave(&sender)

        let outcome = sender.setEdges([])

        XCTAssertEqual(inputs(outcome), [.cancel])
        XCTAssertEqual(outcome.change, .home(reason: "receiver closed the portal", landing: nil))
        XCTAssertEqual(sender.close("connection lost"), PortalSender.Outcome())
        XCTAssertEqual(sender.enter(at: .zero, bounds: bounds, now: now), PortalSender.Outcome())
    }

    /// The receiver has no desktop at that spot and sends the pointer
    /// straight back. Pushing on must not flap at the mouse's rate.
    func testATurnedAwayVisitBacksOff() {
        var sender = sender()
        _ = leave(&sender, answered: false)

        let back = sender.enter(at: CGPoint(x: 1, y: 0.5), bounds: bounds, now: now)
        XCTAssertEqual(back.change, .home(reason: "nothing beyond that edge",
                                          landing: CGPoint(x: bounds.maxX - 3, y: -720)))

        let start = now
        var again = PortalSender.Outcome()
        while again.change == nil, now < start + 3 {
            now += 0.008
            again = handle(&sender, .move(location: right, dx: 3, dy: 0))
        }
        XCTAssertEqual(again.change, .left(over: .right))
        XCTAssertGreaterThanOrEqual(now - start, PortalSender.bounceBackoff)
    }
}
