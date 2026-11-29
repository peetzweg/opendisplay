import XCTest

/// The iOS receiver's 120 Hz request while a stream is shown: which screens
/// get one, and that there is exactly one while the video is on screen and
/// none afterwards, however often the stream comes and goes.
final class PanelRateHoldTests: XCTestCase {
    /// Stands in for the display link and counts what is alive.
    private final class Links {
        private(set) var made = 0
        private(set) var live = 0

        final class Link: PanelRateLink {
            private weak var owner: Links?
            private var invalidated = false
            init(owner: Links) { self.owner = owner }
            func invalidate() {
                XCTAssertFalse(invalidated, "a link is invalidated once")
                invalidated = true
                owner?.live -= 1
            }
        }

        func make() -> PanelRateLink {
            made += 1
            live += 1
            return Link(owner: self)
        }
    }

    private let links = Links()
    private let center = NotificationCenter()
    private let background = Notification.Name("test.background")
    private let foreground = Notification.Name("test.foreground")

    private func makeHold(isForegroundNow: Bool = true) -> PanelRateHold {
        let hold = PanelRateHold { [links] in links.make() }
        hold.follow(center, background: background, foreground: foreground,
                    isForegroundNow: isForegroundNow)
        return hold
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

    func testA60HzScreenNeverGetsALink() {
        let hold = makeHold()
        hold.panelRate = 60
        center.post(name: background, object: nil)
        center.post(name: foreground, object: nil)
        hold.panelRate = 0
        hold.panelRate = 60

        XCTAssertEqual(links.made, 0)
        XCTAssertFalse(hold.isHolding)
    }

    // MARK: Lifecycle

    func testNoLinkBeforeTheVideoIsOnAScreen() {
        let hold = makeHold()

        XCTAssertEqual(links.made, 0)
        XCTAssertFalse(hold.isHolding)
    }

    func testOneLinkWhileShownAndNoneAfterItStops() {
        let hold = makeHold()

        hold.panelRate = 120
        XCTAssertEqual(links.live, 1)
        XCTAssertTrue(hold.isHolding)

        // The same screen reported again (a re-layout) is not a second link.
        hold.panelRate = 120
        XCTAssertEqual(links.made, 1)

        hold.panelRate = 0
        XCTAssertEqual(links.live, 0)
        XCTAssertFalse(hold.isHolding)
    }

    func testBackgroundDropsTheLinkAndForegroundBringsOneBack() {
        let hold = makeHold()
        hold.panelRate = 120

        center.post(name: background, object: nil)
        XCTAssertEqual(links.live, 0)
        XCTAssertFalse(hold.isForeground)

        // A second notice changes nothing.
        center.post(name: background, object: nil)
        XCTAssertEqual(links.live, 0)

        center.post(name: foreground, object: nil)
        center.post(name: foreground, object: nil)
        XCTAssertEqual(links.live, 1)
        XCTAssertEqual(links.made, 2)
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

    func testMovingToA60HzScreenDropsTheLink() {
        let hold = makeHold()
        hold.panelRate = 120

        hold.panelRate = 60
        XCTAssertEqual(links.live, 0)

        hold.panelRate = 120
        XCTAssertEqual(links.live, 1)
    }

    // MARK: Nothing grows

    /// The app builds a new video view, and with it a new hold, for every
    /// connection.
    func testTenReconnectsLeaveNoLinkAndNoObserver() {
        for round in 1...10 {
            let hold = makeHold()
            hold.panelRate = 120
            XCTAssertEqual(links.live, 1, "round \(round)")
            hold.panelRate = 0
            XCTAssertEqual(links.live, 0, "round \(round)")
        }
        XCTAssertEqual(links.made, 10)

        // Every hold is gone: nobody is left to answer.
        center.post(name: foreground, object: nil)
        XCTAssertEqual(links.made, 10)
        XCTAssertEqual(links.live, 0)
    }

    func testTenReconnectsOnOneHoldKeepOneLink() {
        let hold = makeHold()
        for round in 1...10 {
            hold.panelRate = 120
            XCTAssertEqual(links.live, 1, "round \(round)")
            hold.panelRate = 0
            XCTAssertEqual(links.live, 0, "round \(round)")
        }
        XCTAssertEqual(links.made, 10)
    }

    func testAHoldThatGoesAwayWhileShownTakesItsLinkWithIt() {
        var hold: PanelRateHold? = makeHold()
        hold?.panelRate = 120
        weak var released = hold
        XCTAssertEqual(links.live, 1)

        hold = nil

        XCTAssertNil(released, "the link and the observers must not keep the hold alive")
        XCTAssertEqual(links.live, 0)
        center.post(name: foreground, object: nil)
        XCTAssertEqual(links.made, 1)
    }

    func testFollowingAgainReplacesTheObservers() {
        let hold = makeHold()
        hold.follow(center, background: background, foreground: foreground,
                    isForegroundNow: true)
        hold.panelRate = 120

        center.post(name: background, object: nil)
        center.post(name: foreground, object: nil)

        XCTAssertEqual(links.made, 2)
        XCTAssertEqual(links.live, 1)
    }
}
