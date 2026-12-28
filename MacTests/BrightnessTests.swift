import XCTest

/// Backlight control (PROTOCOL.md 6.9): pacing on both ends, the receiver's
/// hold on its own level, and what the sender shows and remembers.
final class BrightnessTests: XCTestCase {

    // MARK: - Pacing

    func testPacerSendsAtOnceThenKeepsOnlyTheNewestOfABurst() throws {
        var pacer = BrightnessPacer(interval: 0.1, skipsRepeats: false)
        XCTAssertEqual(pacer.offer(0.2, now: 10.00), 0.2)
        XCTAssertNil(pacer.offer(0.3, now: 10.02))
        XCTAssertNil(pacer.offer(0.4, now: 10.05))
        XCTAssertEqual(try XCTUnwrap(pacer.deadline), 10.1, accuracy: 1e-9)
        XCTAssertEqual(pacer.fire(now: 10.1), 0.4, "the last value of a burst always goes out")
        XCTAssertNil(pacer.fire(now: 10.2), "nothing is left")
        XCTAssertNil(pacer.deadline)
        XCTAssertEqual(pacer.offer(0.5, now: 10.3), 0.5, "after the interval a value goes at once")
    }

    func testReportsSkipRepeatsAndSetsDoNot() {
        var reports = BrightnessPacer(interval: 0.1, skipsRepeats: true)
        XCTAssertEqual(reports.offer(0.5, now: 1), 0.5)
        XCTAssertNil(reports.offer(0.6, now: 1.01))
        XCTAssertNil(reports.offer(0.5, now: 1.02))
        XCTAssertNil(reports.fire(now: 1.1), "the burst ended where it started")
        XCTAssertNil(reports.offer(0.5, now: 2), "the level did not change")

        // The receiver may have moved since the last set (Control Center),
        // so the same level set again must still go out.
        var sets = BrightnessPacer(interval: 0.1, skipsRepeats: false)
        XCTAssertEqual(sets.offer(0.5, now: 1), 0.5)
        XCTAssertEqual(sets.offer(0.5, now: 2), 0.5)
    }

    func testPacerResetsForANewConnection() {
        var pacer = BrightnessPacer(interval: 0.1, skipsRepeats: true)
        XCTAssertEqual(pacer.offer(0.5, now: 1), 0.5)
        XCTAssertNil(pacer.offer(0.6, now: 1.01))
        pacer.reset()
        XCTAssertNil(pacer.deadline)
        XCTAssertEqual(pacer.offer(0.5, now: 1.02), 0.5, "nothing was sent on the new connection")
    }

    // MARK: - The receiver's hold

    func testFirstSetRemembersTheDevicesOwnLevelAndEndGivesItBack() {
        var hold = BacklightHold()
        XCTAssertEqual(hold.senderSet(0.3, screen: 0.8), 0.3)
        XCTAssertEqual(hold.senderSet(0.4, screen: 0.3), 0.4)
        XCTAssertEqual(hold.ownLevel, 0.8, "the level from before the first set")
        XCTAssertEqual(hold.end(), 0.8)
        XCTAssertFalse(hold.isHolding)
        XCTAssertNil(hold.end(), "nothing to give back twice")
    }

    func testTheHoldsOwnChangesAreNotAChoiceOnTheDevice() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        hold.screenChanged(to: 0.3)
        hold.screenChanged(to: 0.305)   // the screen rounds
        XCTAssertTrue(hold.isHolding)
    }

    func testALevelPickedOnTheDeviceEndsTheHold() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        hold.screenChanged(to: 0.6)
        XCTAssertFalse(hold.isHolding)
        XCTAssertNil(hold.end(), "the person's level stays")
        XCTAssertNil(hold.becameActive(screen: 0.6))
    }

    func testBackgroundGivesTheOwnLevelBackAndReturnAppliesTheSendersAgain() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        XCTAssertEqual(hold.enteredBackground(), 0.8)
        hold.screenChanged(to: 0.8)          // the restore itself
        XCTAssertEqual(hold.becameActive(screen: 0.8), 0.3)
        XCTAssertTrue(hold.isHolding)
    }

    func testAChangeInAnotherAppBecomesTheLevelToGiveBack() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        _ = hold.enteredBackground()
        hold.screenChanged(to: 0.5)
        XCTAssertTrue(hold.isHolding)
        XCTAssertEqual(hold.becameActive(screen: 0.5), 0.3)
        XCTAssertEqual(hold.end(), 0.5)
    }

    func testAChangeMadeWhileSuspendedIsAdoptedOnReturn() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        _ = hold.enteredBackground()
        // Suspended: no notification for the change made in another app.
        XCTAssertEqual(hold.becameActive(screen: 0.55), 0.3)
        XCTAssertEqual(hold.end(), 0.55)
    }

    func testReturningFromControlCenterKeepsTheOwnLevel() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        // Inactive, never in the background: the screen shows the sender's level.
        XCTAssertEqual(hold.becameActive(screen: 0.3), 0.3)
        XCTAssertEqual(hold.end(), 0.8)
    }

    func testASetInTheBackgroundWaitsForTheForeground() {
        var hold = BacklightHold()
        _ = hold.enteredBackground()
        XCTAssertNil(hold.senderSet(0.3, screen: 0.8), "never change the level under another app")
        XCTAssertEqual(hold.becameActive(screen: 0.8), 0.3)
    }

    func testEndingInTheBackgroundAppliesNothing() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        _ = hold.enteredBackground()
        XCTAssertNil(hold.end(), "the own level is already on screen")
        XCTAssertNil(hold.becameActive(screen: 0.8))
    }

    func testALostConnectionGivesTheLevelBackAfterTheGrace() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        let deadline = hold.connectionChanged(now: 100)
        XCTAssertEqual(deadline, 100 + BacklightHold.reconnectGrace)
        XCTAssertNil(hold.connectionChanged(now: 101), "one grace at a time")
        XCTAssertEqual(hold.graceExpired(deadline!), 0.8)
        XCTAssertFalse(hold.isHolding)
    }

    func testASetWithinTheGraceKeepsTheHoldWithoutAFlash() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        let deadline = hold.connectionChanged(now: 100)!
        XCTAssertEqual(hold.senderSet(0.3, screen: 0.3), 0.3)
        XCTAssertNil(hold.graceExpired(deadline), "the redial came back in time")
        XCTAssertEqual(hold.end(), 0.8, "still the level from before the first set")
    }

    func testANewSenderWithoutALevelEndsTheOldHold() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        _ = hold.connectionChanged(now: 100)
        XCTAssertEqual(hold.senderAskedForReports(), 0.8)
        XCTAssertFalse(hold.isHolding)
    }

    func testAskingForReportsDuringALiveHoldChangesNothing() {
        var hold = BacklightHold()
        _ = hold.senderSet(0.3, screen: 0.8)
        XCTAssertNil(hold.senderAskedForReports())
        XCTAssertTrue(hold.isHolding)
    }

    func testNoHoldMeansNoGrace() {
        var hold = BacklightHold()
        XCTAssertNil(hold.connectionChanged(now: 100))
        XCTAssertNil(hold.senderAskedForReports())
    }

    // MARK: - The sender's view

    func testALateEchoCannotPullTheSliderBackDuringADrag() {
        var state = SenderBrightness()
        state.hello(level: 0.8, now: 0)
        XCTAssertEqual(state.localSet(0.5, now: 1.0), 0.5)
        XCTAssertEqual(state.localSet(0.4, now: 1.1), 0.4)
        state.report(0.5, now: 1.2)          // the receiver applying an older step
        XCTAssertEqual(state.shown, 0.4)
        state.report(0.45, now: 1.1 + SenderBrightness.echoWindow + 0.01)
        XCTAssertEqual(state.shown, 0.45, "after the window the receiver is believed again")
    }

    func testAReportFromTheDeviceUpdatesWhatIsShown() {
        var state = SenderBrightness()
        state.hello(level: 0.8, now: 0)
        state.report(0.6, now: 5)            // Control Center or auto-brightness
        XCTAssertEqual(state.shown, 0.6)
    }

    func testNotOfferedMeansNothingShownAndNothingSent() {
        var state = SenderBrightness()
        XCTAssertNil(state.localSet(0.5, now: 0))
        state.report(0.5, now: 0)
        XCTAssertNil(state.shown)
        state.hello(level: 0.5, now: 1)
        state.hello(level: nil, now: 2)
        XCTAssertNil(state.shown, "a hello that no longer offers it hides the slider")
    }

    func testLocalSetsAreClamped() {
        var state = SenderBrightness()
        state.hello(level: 0.5, now: 0)
        XCTAssertEqual(state.localSet(1.2, now: 1), 1)
        XCTAssertEqual(state.localSet(-0.2, now: 2), 0)
    }

    func testDeskLevelIsKeptPerDevice() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "BrightnessTests"))
        defaults.removePersistentDomain(forName: "BrightnessTests")
        let ipad = DeskBrightnessStore.key(installID: "A")
        XCTAssertNil(DeskBrightnessStore.load(key: ipad, from: defaults))
        DeskBrightnessStore.save(0.35, key: ipad, to: defaults)
        XCTAssertEqual(DeskBrightnessStore.load(key: ipad, from: defaults), 0.35)
        XCTAssertNil(DeskBrightnessStore.load(key: DeskBrightnessStore.key(installID: "B"), from: defaults))
        defaults.set(3.0, forKey: ipad)
        XCTAssertNil(DeskBrightnessStore.load(key: ipad, from: defaults), "a bad stored value is ignored")
        defaults.removePersistentDomain(forName: "BrightnessTests")
    }
}
