import XCTest

/// When the receiving Mac's keys go to the other Mac and when they stay
/// here (issue #147): the window must be key, the pointer over the video
/// unless in full screen, and Command-Shift-Escape pauses and resumes it.
final class KeyCaptureTests: XCTestCase {
    private let command: UInt64 = 0x100000
    private let shift: UInt64 = 0x20000
    private let option: UInt64 = 0x80000
    private let escape: UInt16 = 53

    private var capture = KeyCapture()
    private var now: TimeInterval = 1000

    private func context(allowed: Bool = true, key: Bool = true, over: Bool = true,
                         fullScreen: Bool = false) -> KeyCapture.Context {
        KeyCapture.Context(allowed: allowed, windowIsKey: key, pointerOverVideo: over,
                           fullScreen: fullScreen)
    }

    private func press(_ code: UInt16, flags: UInt64 = 0, repeat isRepeat: Bool = false,
                       _ context: KeyCapture.Context? = nil) -> KeyCapture.Decision {
        capture.decide(KeyForwarder.Event(kind: .down, keyCode: code, isRepeat: isRepeat, flags: flags),
                       context ?? self.context(), now: now)
    }

    private func release(_ code: UInt16, flags: UInt64 = 0,
                         _ context: KeyCapture.Context? = nil) -> KeyCapture.Decision {
        capture.decide(KeyForwarder.Event(kind: .up, keyCode: code, isRepeat: false, flags: flags),
                       context ?? self.context(), now: now)
    }

    private func isForward(_ decision: KeyCapture.Decision) -> Bool {
        if case .forward = decision { return true }
        return false
    }

    // MARK: Where the keys go

    func testKeysGoThereWhileTheWindowIsKeyAndThePointerIsOverTheVideo() {
        XCTAssertTrue(isForward(press(8)))
        XCTAssertTrue(isForward(release(8)))
    }

    func testKeysStayHereWithThePointerOutsideTheWindowedVideo() {
        XCTAssertEqual(press(8, context(over: false)), .local)
    }

    func testFullScreenTakesTheKeysWhereverThePointerIs() {
        XCTAssertTrue(isForward(press(8, context(over: false, fullScreen: true))))
    }

    func testKeysStayHereWhenTheWindowIsNotKeyOrForwardingIsNotAllowed() {
        XCTAssertEqual(press(8, context(key: false)), .local)
        XCTAssertEqual(press(8, context(allowed: false)), .local)
    }

    // MARK: Command-Shift-Escape

    func testCommandShiftEscapePausesAndResumes() {
        XCTAssertEqual(press(escape, flags: command | shift), .swallow(hint: .typingHere))
        XCTAssertEqual(release(escape, flags: command | shift), .swallow(hint: nil))
        XCTAssertEqual(press(8), .local)

        XCTAssertEqual(press(escape, flags: command | shift), .swallow(hint: .typingThere))
        XCTAssertEqual(release(escape), .swallow(hint: nil))
        XCTAssertTrue(isForward(press(8)))
    }

    func testTheToggleWorksWithThePointerOutsideTheVideo() {
        XCTAssertEqual(press(escape, flags: command | shift, context(over: false)),
                       .swallow(hint: .typingHere))
        XCTAssertTrue(capture.paused)
    }

    func testOtherEscapeChordsAreOrdinaryKeys() {
        XCTAssertTrue(isForward(press(escape)))
        XCTAssertTrue(isForward(press(escape, flags: command)))
        XCTAssertTrue(isForward(press(escape, flags: command | shift | option)))
        XCTAssertFalse(capture.paused)
    }

    func testAutoRepeatOfTheToggleDoesNotFlipItAgain() {
        _ = press(escape, flags: command | shift)
        XCTAssertEqual(press(escape, flags: command | shift, repeat: true), .swallow(hint: nil))
        XCTAssertTrue(capture.paused)
    }

    func testTheToggleIsLeftAloneWhenForwardingIsNotAllowed() {
        XCTAssertEqual(press(escape, flags: command | shift, context(allowed: false)), .local)
        XCTAssertFalse(capture.paused)
    }

    // MARK: The hint

    func testTheFirstForwardedKeyShowsTheHint() {
        XCTAssertEqual(press(8), .forward(hint: .typingThere))
        XCTAssertEqual(release(8), .forward(hint: nil))
    }

    func testTheHintComesBackAfterAPauseInCaptureOnlyOnceInAWhile() {
        _ = press(8)
        _ = press(9, context(over: false))         // pointer left: capture stopped
        now += 5
        XCTAssertEqual(press(9), .forward(hint: nil))   // too soon to say it again
        _ = press(9, context(key: false))
        now += KeyCapture.hintInterval
        XCTAssertEqual(press(9), .forward(hint: .typingThere))
    }

    func testResumingCountsAsTheHint() {
        _ = press(escape, flags: command | shift)
        _ = press(escape, flags: command | shift)   // resumed, hint shown
        XCTAssertEqual(press(8), .forward(hint: nil))
    }
}
