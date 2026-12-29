import XCTest

/// The iOS receiver's 120 Hz request: which screens get one, that it asks
/// only while the cursor or picture moves, and that there is exactly one link while the
/// video is on screen and none afterwards, however often the stream comes
/// and goes.
final class PanelRateHoldTests: XCTestCase {
    /// Stands in for the display link and counts what is alive.
    private final class Links {
        private(set) var made = 0
        private(set) var live = 0
        private(set) var newest: Link?
        /// Live links that are not paused: what the panel is asked for.
        var asking: Int { all.filter { !$0.invalidated && !$0.isPaused }.count }
        private var all: [Link] = []
        /// A display link belongs to the main thread: every time one is made,
        /// paused, unpaused or invalidated anywhere else is counted here.
        let offMainTouches = OffMainCounter()

        final class Link: PanelRateLink {
            var isPaused = true {   // made paused, like the real one
                didSet { owner?.offMainTouches.note() }
            }
            private(set) var invalidated = false
            private weak var owner: Links?
            init(owner: Links) { self.owner = owner }
            func invalidate() {
                owner?.offMainTouches.note()
                XCTAssertFalse(invalidated, "a link is invalidated once")
                invalidated = true
                owner?.live -= 1
            }
        }

        func make() -> PanelRateLink {
            offMainTouches.note()
            made += 1
            live += 1
            let link = Link(owner: self)
            newest = link
            all.append(link)
            return link
        }
    }

    /// Counts calls that arrive on any thread but the main one.
    private final class OffMainCounter {
        private let lock = NSLock()
        private var value = 0
        var count: Int { lock.lock(); defer { lock.unlock() }; return value }
        func note() {
            guard !Thread.isMainThread else { return }
            lock.lock(); value += 1; lock.unlock()
        }
    }

    /// Stands in for the idle-check timer: the test fires it.
    private final class Timers {
        private(set) var made = 0
        private(set) var live = 0
        private var current: Timer?
        let offMainTouches = OffMainCounter()

        final class Timer: PanelRateTimer {
            let handler: () -> Void
            private(set) var cancelled = false
            private weak var owner: Timers?
            init(owner: Timers, handler: @escaping () -> Void) {
                self.owner = owner
                self.handler = handler
            }
            func cancel() {
                owner?.offMainTouches.note()
                guard !cancelled else { return }
                cancelled = true
                owner?.live -= 1
            }
        }

        func make(handler: @escaping () -> Void) -> PanelRateTimer {
            offMainTouches.note()
            made += 1
            live += 1
            let timer = Timer(owner: self, handler: handler)
            current = timer
            return timer
        }

        /// The repeating timer comes due once.
        func fire() {
            guard let current, !current.cancelled else { return }
            current.handler()
        }
    }

    private let links = Links()
    private let timers = Timers()
    private let center = NotificationCenter()
    private let background = Notification.Name("test.background")
    private let foreground = Notification.Name("test.foreground")
    private let powerStateChanged = Notification.Name("test.power")
    private var time: TimeInterval = 1000
    private var lowPowerMode = false

    private func makeHold(isForegroundNow: Bool = true, isPhone: Bool = true) -> PanelRateHold {
        let hold = PanelRateHold(
            isPhone: isPhone,
            makeLink: { [links] in links.make() },
            makeTimer: { [timers] interval, handler in
                XCTAssertEqual(interval, PanelRateHold.idleCheckInterval)
                return timers.make(handler: handler)
            },
            now: { [unowned self] in self.time })
        hold.follow(signals(isForegroundNow: isForegroundNow))
        return hold
    }

    private func signals(isForegroundNow: Bool = true) -> PanelRateHold.Signals {
        PanelRateHold.Signals(center: center, background: background, foreground: foreground,
                              powerStateChanged: powerStateChanged,
                              isForeground: { isForegroundNow },
                              isLowPowerMode: { [unowned self] in self.lowPowerMode })
    }

    /// A 60 fps stream for `seconds`: a frame every 16.7 ms, the idle check
    /// every 250 ms.
    private func stream(_ hold: PanelRateHold, seconds: TimeInterval) {
        let end = time + seconds
        var nextCheck = time + PanelRateHold.idleCheckInterval
        while time < end {
            hold.noteFrame()
            time += 1.0 / 60
            if time >= nextCheck {
                timers.fire()
                nextCheck += PanelRateHold.idleCheckInterval
            }
        }
    }

    /// Two frames from a background thread while the main thread is blocked
    /// (a semaphore, not a run loop wait), so the wake they ask for stays
    /// queued for the main thread until the test lets it run.
    private func noteFramesOffMainWhileMainIsBlocked(_ hold: PanelRateHold) {
        let noted = DispatchSemaphore(value: 0)
        DispatchQueue.global().async {
            hold.noteFrame()
            hold.noteFrame()
            noted.signal()
        }
        noted.wait()
    }

    /// No frames for `seconds`; the idle check keeps coming due.
    private func stayStill(seconds: TimeInterval) {
        let end = time + seconds
        while time < end {
            time += PanelRateHold.idleCheckInterval
            timers.fire()
        }
    }

    // MARK: Which screens

    func testOnlyScreensFasterThan60HzGetALink() {
        for rate in [0, 30, 60, 61, 62] {
            XCTAssertFalse(PanelRateHold.wantsLink(panelRate: rate), "\(rate) Hz")
        }
        for rate in [63, 90, 120, 144] {
            XCTAssertTrue(PanelRateHold.wantsLink(panelRate: rate), "\(rate) Hz")
        }
    }

    func testIPadCursorWakesPanelButVideoAloneDoesNotKeepItAwake() {
        let hold = makeHold(isPhone: false)
        hold.panelRate = 120
        stream(hold, seconds: 1)
        XCTAssertFalse(hold.isAsking)
        hold.noteCursorMotion()
        XCTAssertTrue(hold.isAsking)
        stream(hold, seconds: 1)
        XCTAssertFalse(hold.isAsking)
        XCTAssertEqual(links.made, 1)
        XCTAssertEqual(timers.live, 0)
    }

    func testCursorAndVideoUseOneLinkAndIdleTimer() {
        let hold = makeHold()
        hold.panelRate = 120
        stream(hold, seconds: 1)
        for _ in 0..<240 {
            hold.noteCursorMotion()
            time += 1.0 / 240
            timers.fire()
        }
        XCTAssertEqual(links.asking, 1)
        XCTAssertEqual(links.made, 1)
        XCTAssertEqual(timers.made, 1)
        stayStill(seconds: 1)
        XCTAssertFalse(hold.isAsking)
        hold.noteCursorMotion()
        XCTAssertTrue(hold.isAsking)
        XCTAssertEqual(links.made, 1)
    }

    func testCursorRespectsPowerBackgroundAndScreenChanges() {
        let hold = makeHold(isPhone: false)
        for rate in [0, 60, 120] {
            hold.panelRate = rate
            hold.noteCursorMotion()
            XCTAssertEqual(hold.isAsking, rate == 120)
        }
        center.post(name: background, object: nil)
        hold.noteCursorMotion()
        XCTAssertEqual(links.live, 0)
        center.post(name: foreground, object: nil)
        XCTAssertFalse(hold.isAsking)
        hold.noteCursorMotion()
        XCTAssertTrue(hold.isAsking)
        lowPowerMode = true
        center.post(name: powerStateChanged, object: nil)
        hold.noteCursorMotion()
        XCTAssertEqual(links.live, 0)
        XCTAssertEqual(timers.live, 0)
    }

    func testA60HzScreenNeverGetsALink() {
        let hold = makeHold()
        hold.panelRate = 60
        stream(hold, seconds: 1)
        center.post(name: background, object: nil)
        center.post(name: foreground, object: nil)
        hold.panelRate = 0
        hold.panelRate = 60

        XCTAssertEqual(links.made, 0)
        XCTAssertEqual(timers.made, 0)
        XCTAssertFalse(hold.isHolding)
    }

    // MARK: Lifecycle

    func testNoLinkBeforeTheVideoIsOnAScreen() {
        let hold = makeHold()
        stream(hold, seconds: 1)

        XCTAssertEqual(links.made, 0)
        XCTAssertFalse(hold.isHolding)
    }

    func testOneLinkWhileShownAndNoneAfterItStops() {
        let hold = makeHold()

        hold.panelRate = 120
        XCTAssertEqual(links.live, 1)
        XCTAssertTrue(hold.isHolding)

        // Every layout pass reports the screen again: not a second link.
        hold.panelRate = 120
        hold.panelRate = 120
        XCTAssertEqual(links.made, 1)

        hold.panelRate = 0
        XCTAssertEqual(links.live, 0)
        XCTAssertFalse(hold.isHolding)
    }

    func testBackgroundDropsTheLinkAndForegroundBringsOneBack() {
        let hold = makeHold()
        hold.panelRate = 120
        stream(hold, seconds: 1)
        XCTAssertEqual(links.asking, 1)

        center.post(name: background, object: nil)
        XCTAssertEqual(links.live, 0)
        XCTAssertEqual(timers.live, 0)
        XCTAssertFalse(hold.isForeground)

        // A second notice changes nothing.
        center.post(name: background, object: nil)
        XCTAssertEqual(links.live, 0)

        center.post(name: foreground, object: nil)
        center.post(name: foreground, object: nil)
        XCTAssertEqual(links.live, 1)
        XCTAssertEqual(links.made, 2)
        XCTAssertEqual(links.asking, 0, "back on a picture that may be still: paused until it moves")
    }

    func testAStreamThatStartsInTheBackgroundWaitsForTheForeground() {
        let hold = makeHold(isForegroundNow: false)

        hold.panelRate = 120
        XCTAssertEqual(links.made, 0)

        center.post(name: foreground, object: nil)
        XCTAssertEqual(links.live, 1)
    }

    func testAStreamThatEndsInTheBackgroundLeavesNoLinkOnReturn() {
        let hold = makeHold()
        hold.panelRate = 120
        center.post(name: background, object: nil)

        hold.panelRate = 0   // disconnected while away
        center.post(name: foreground, object: nil)

        XCTAssertEqual(links.live, 0)
        XCTAssertEqual(links.made, 1)
    }

    /// What the view sends: `didMoveToWindow` once, then the screen's rate on
    /// every layout pass. A living window that lands on another screen (an
    /// iPhone Duo's fold, an external display) is only seen by the layout
    /// passes, and never reports "no screen" in between.
    func testALivingWindowThatChangesScreenFollowsTheNewRate() {
        let hold = makeHold()
        hold.panelRate = 120                 // didMoveToWindow
        for _ in 1...3 { hold.panelRate = 120 }   // layout passes
        stream(hold, seconds: 1)
        XCTAssertEqual(links.asking, 1)

        for _ in 1...3 { hold.panelRate = 60 }    // the same window, now on a 60 Hz screen
        XCTAssertEqual(links.live, 0)
        XCTAssertEqual(timers.live, 0)
        stream(hold, seconds: 1)
        XCTAssertEqual(links.made, 1, "frames on a 60 Hz screen make no link")

        for _ in 1...3 { hold.panelRate = 120 }   // and back
        XCTAssertEqual(links.live, 1)
        XCTAssertEqual(links.made, 2)
        stream(hold, seconds: 1)
        XCTAssertEqual(links.asking, 1)
    }

    // MARK: Asking only while the cursor or picture moves

    func testALinkIsMadePausedAndAsksOnceFramesFlow() {
        let hold = makeHold()
        hold.panelRate = 120
        XCTAssertEqual(links.asking, 0)
        XCTAssertFalse(hold.isAsking)
        XCTAssertEqual(timers.made, 0, "nothing runs while the picture is still")

        hold.noteFrame()
        XCTAssertFalse(hold.isAsking, "one frame is not motion yet")
        time += 1.0 / 60
        hold.noteFrame()

        XCTAssertTrue(hold.isAsking)
        XCTAssertEqual(timers.live, 1)
    }

    func testAStillPicturePausesTheLinkAndMotionResumesIt() {
        let hold = makeHold()
        hold.panelRate = 120
        stream(hold, seconds: 2)
        XCTAssertTrue(hold.isAsking)

        // Not yet: the last frame is under half a second old.
        time += 0.25
        timers.fire()
        XCTAssertTrue(hold.isAsking)

        stayStill(seconds: 0.5)
        XCTAssertFalse(hold.isAsking)
        XCTAssertTrue(hold.isHolding, "paused, not rebuilt")
        XCTAssertEqual(timers.live, 0, "a paused link costs no timer either")

        stayStill(seconds: 60)
        XCTAssertEqual(timers.made, 1)

        stream(hold, seconds: 1)
        XCTAssertTrue(hold.isAsking)
        XCTAssertEqual(links.made, 1)
        XCTAssertEqual(timers.live, 1)
    }

    /// A blinking caret, the menu bar clock, slow typing: single frames far
    /// apart leave the panel alone.
    func testLoneFramesDoNotWakeThePanel() {
        let hold = makeHold()
        hold.panelRate = 120

        for _ in 1...20 {
            hold.noteFrame()
            time += 0.53
        }
        XCTAssertFalse(hold.isAsking)
        XCTAssertEqual(timers.made, 0)

        // The gap that still counts as motion, and the first that does not.
        time += 10
        hold.noteFrame()
        time += PanelRateHold.motionGap + 0.01
        hold.noteFrame()
        XCTAssertFalse(hold.isAsking)
        time += PanelRateHold.motionGap
        hold.noteFrame()
        XCTAssertTrue(hold.isAsking)
    }

    /// After a scroll the caret goes on blinking: those lone frames must not
    /// hold the link awake.
    func testLoneFramesDoNotKeepARunningLinkAwake() {
        let hold = makeHold()
        hold.panelRate = 120
        stream(hold, seconds: 1)
        XCTAssertTrue(hold.isAsking)

        // A frame every 265 ms (two caret edges per 530 ms), the idle check
        // every 250 ms: no frame is ever half a second old, yet nothing moves.
        var nextCheck = time + PanelRateHold.idleCheckInterval
        for _ in 1...4 {
            time += 0.265
            hold.noteFrame()
            while nextCheck <= time { timers.fire(); nextCheck += PanelRateHold.idleCheckInterval }
        }
        XCTAssertFalse(hold.isAsking, "paused within about a second of the last motion")
        XCTAssertEqual(timers.live, 0)
    }

    func testSlowMotionAboveTheGapKeepsAsking() {
        let hold = makeHold()
        hold.panelRate = 120
        stream(hold, seconds: 1)

        // 10 fps: frames 100 ms apart are still motion.
        for _ in 1...30 {
            time += 0.1
            hold.noteFrame()
            timers.fire()
        }
        XCTAssertTrue(hold.isAsking)
    }

    func testManyPausesAndResumesKeepOneLinkAndOneTimer() {
        let hold = makeHold()
        hold.panelRate = 120
        for round in 1...10 {
            stream(hold, seconds: 1)
            XCTAssertEqual(links.asking, 1, "round \(round)")
            XCTAssertEqual(timers.live, 1, "round \(round)")
            stayStill(seconds: 1)
            XCTAssertEqual(links.asking, 0, "round \(round)")
            XCTAssertEqual(timers.live, 0, "round \(round)")
        }
        XCTAssertEqual(links.made, 1)
        XCTAssertEqual(links.live, 1)
        XCTAssertEqual(timers.made, 10)
    }

    /// Frames arrive on the receiver's queue; the link and its timer belong
    /// to the main thread. Asserted on the thread each of them is touched
    /// from, not on "the link is still paused once the frames are noted":
    /// waiting for the background work spins the main run loop, so the
    /// resume it asked for may or may not have run by then.
    func testFramesFromAnotherThreadTouchTheLinkOnlyOnTheMainThread() {
        let hold = makeHold()
        hold.panelRate = 120
        let noted = expectation(description: "frames noted")
        DispatchQueue.global().async {
            for _ in 1...100 { hold.noteFrame() }
            noted.fulfill()
        }
        wait(for: [noted], timeout: 2)

        let drained = expectation(description: "main queue drained")
        DispatchQueue.main.async { drained.fulfill() }
        wait(for: [drained], timeout: 2)

        XCTAssertTrue(hold.isAsking)
        XCTAssertEqual(links.made, 1)
        XCTAssertEqual(timers.live, 1)
        XCTAssertEqual(links.offMainTouches.count, 0, "the link is only touched on the main thread")
        XCTAssertEqual(timers.offMainTouches.count, 0, "the idle timer is only touched on the main thread")
    }

    /// A wake that is still queued for the main thread when the link goes
    /// away (the view left its window) must find nothing to resume.
    func testAQueuedWakeAfterTheLinkIsDroppedDoesNothing() {
        let hold = makeHold()
        hold.panelRate = 120
        noteFramesOffMainWhileMainIsBlocked(hold)
        XCTAssertFalse(hold.isAsking)

        hold.panelRate = 0
        XCTAssertEqual(links.live, 0)

        let drained = expectation(description: "main queue drained")
        DispatchQueue.main.async { drained.fulfill() }
        wait(for: [drained], timeout: 2)

        XCTAssertEqual(links.made, 1)
        XCTAssertEqual(timers.made, 0)
        XCTAssertEqual(links.offMainTouches.count, 0)
    }

    /// The same, but a new link exists by the time the wake runs (the view
    /// came back): it starts asking and is paused again by the idle check
    /// if nothing moves.
    func testAQueuedWakeThatFindsANewLinkIsPausedAgainByTheIdleCheck() {
        let hold = makeHold()
        hold.panelRate = 120
        noteFramesOffMainWhileMainIsBlocked(hold)
        hold.panelRate = 0
        hold.panelRate = 120
        XCTAssertEqual(links.made, 2)

        let drained = expectation(description: "main queue drained")
        DispatchQueue.main.async { drained.fulfill() }
        wait(for: [drained], timeout: 2)
        XCTAssertEqual(links.live, 1)
        XCTAssertEqual(timers.live, 1)

        stayStill(seconds: 1)
        XCTAssertFalse(hold.isAsking)
        XCTAssertEqual(timers.live, 0)
    }

    func testDroppingTheLinkWhileItAsksStopsItsTimer() {
        let hold = makeHold()
        hold.panelRate = 120
        stream(hold, seconds: 1)

        hold.panelRate = 0
        XCTAssertEqual(links.live, 0)
        XCTAssertEqual(timers.live, 0)

        // Frames that still trickle in after the view left its window.
        stream(hold, seconds: 1)
        XCTAssertEqual(links.made, 1)
        XCTAssertEqual(timers.made, 1)
    }

    // MARK: Low Power Mode

    func testLowPowerModeDropsTheLinkAndLeavingItBringsOneBack() {
        let hold = makeHold()
        hold.panelRate = 120
        stream(hold, seconds: 1)

        lowPowerMode = true
        center.post(name: powerStateChanged, object: nil)
        XCTAssertTrue(hold.isLowPowerMode)
        XCTAssertEqual(links.live, 0)
        XCTAssertEqual(timers.live, 0)
        stream(hold, seconds: 1)
        XCTAssertEqual(links.made, 1)

        lowPowerMode = false
        center.post(name: powerStateChanged, object: nil)
        XCTAssertEqual(links.live, 1)
        stream(hold, seconds: 1)
        XCTAssertEqual(links.asking, 1)
    }

    func testAStreamThatStartsInLowPowerModeGetsNoLink() {
        lowPowerMode = true
        let hold = makeHold()
        hold.panelRate = 120
        stream(hold, seconds: 1)

        XCTAssertEqual(links.made, 0)
    }

    func testThePowerNoticeFromAnotherThreadIsHandledOnTheMainThread() {
        let hold = makeHold()
        hold.panelRate = 120
        lowPowerMode = true
        let posted = expectation(description: "posted")
        DispatchQueue.global().async { [center, powerStateChanged] in
            center.post(name: powerStateChanged, object: nil)
            posted.fulfill()
        }
        wait(for: [posted], timeout: 2)
        let drained = expectation(description: "main queue drained")
        OperationQueue.main.addOperation { drained.fulfill() }
        wait(for: [drained], timeout: 2)

        XCTAssertEqual(links.live, 0)
        XCTAssertEqual(links.offMainTouches.count, 0, "the link is only touched on the main thread")
        XCTAssertEqual(timers.offMainTouches.count, 0)
    }

    // MARK: Nothing grows

    /// The app builds a new video view, and with it a new hold, for every
    /// connection.
    func testTenReconnectsLeaveNoLinkNoTimerAndNoObserver() {
        for round in 1...10 {
            let hold = makeHold()
            hold.panelRate = 120
            stream(hold, seconds: 1)
            XCTAssertEqual(links.live, 1, "round \(round)")
            XCTAssertEqual(timers.live, 1, "round \(round)")
            hold.panelRate = 0
            XCTAssertEqual(links.live, 0, "round \(round)")
            XCTAssertEqual(timers.live, 0, "round \(round)")
        }
        XCTAssertEqual(links.made, 10)

        // Every hold is gone: nobody is left to answer.
        center.post(name: foreground, object: nil)
        center.post(name: powerStateChanged, object: nil)
        XCTAssertEqual(links.made, 10)
        XCTAssertEqual(links.live, 0)
    }

    func testTenReconnectsOnOneHoldKeepOneLink() {
        let hold = makeHold()
        for round in 1...10 {
            hold.panelRate = 120
            stream(hold, seconds: 1)
            XCTAssertEqual(links.live, 1, "round \(round)")
            hold.panelRate = 0
            XCTAssertEqual(links.live, 0, "round \(round)")
            XCTAssertEqual(timers.live, 0, "round \(round)")
        }
        XCTAssertEqual(links.made, 10)
    }

    func testAHoldThatGoesAwayWhileAskingTakesItsLinkAndTimerWithIt() {
        var hold: PanelRateHold? = makeHold()
        hold?.panelRate = 120
        stream(hold!, seconds: 1)
        weak var released = hold
        XCTAssertEqual(links.live, 1)
        XCTAssertEqual(timers.live, 1)

        hold = nil

        XCTAssertNil(released, "the link, the timer and the observers must not keep the hold alive")
        XCTAssertEqual(links.live, 0)
        XCTAssertEqual(timers.live, 0)
        center.post(name: foreground, object: nil)
        XCTAssertEqual(links.made, 1)
    }

    func testFollowingAgainReplacesTheObservers() {
        let hold = makeHold()
        hold.follow(signals())
        hold.panelRate = 120

        center.post(name: background, object: nil)
        center.post(name: foreground, object: nil)

        XCTAssertEqual(links.made, 2)
        XCTAssertEqual(links.live, 1)
    }

    // MARK: The real timer

    func testTheMainQueueTimerPausesAStillPicture() {
        let hold = PanelRateHold(isPhone: true, makeLink: { [links] in links.make() })   // real timer, real clock
        hold.panelRate = 120
        hold.noteFrame()
        hold.noteFrame()
        XCTAssertTrue(hold.isAsking)

        let paused = expectation(description: "paused")
        func check(_ attemptsLeft: Int) {
            if !hold.isAsking { paused.fulfill(); return }
            guard attemptsLeft > 0 else { return }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { check(attemptsLeft - 1) }
        }
        check(30)
        wait(for: [paused], timeout: 5)
        XCTAssertTrue(hold.isHolding)
    }
}
