import XCTest

/// What the receiving Mac sends for its own keyboard while the video window
/// has the keyboard (PROTOCOL.md 6.9).
final class KeyForwarderTests: XCTestCase {
    private let command: UInt64 = 0x100000
    private let shift: UInt64 = 0x20000
    private let capsLock: UInt64 = 0x10000
    private let numericPad: UInt64 = 0x200000
    /// Device-dependent bits AppKit sets beside them (left Command here).
    private let leftCommandDevice: UInt64 = 0x8

    private var forwarder = KeyForwarder()

    private func down(_ code: UInt16, flags: UInt64 = 0, repeat isRepeat: Bool = false) -> [ReceiverInput.Key] {
        forwarder.key(KeyForwarder.Event(kind: .down, keyCode: code, isRepeat: isRepeat, flags: flags))
    }

    private func up(_ code: UInt16, flags: UInt64 = 0) -> [ReceiverInput.Key] {
        forwarder.key(KeyForwarder.Event(kind: .up, keyCode: code, isRepeat: false, flags: flags))
    }

    private func flags(_ code: UInt16, _ flags: UInt64) -> [ReceiverInput.Key] {
        forwarder.key(KeyForwarder.Event(kind: .flags, keyCode: code, isRepeat: false, flags: flags))
    }

    private func key(_ k: Int, down: Bool, mod: Bool = false, rep: Bool = false,
                     f: UInt64 = 0) -> ReceiverInput.Key {
        ReceiverInput.Key(k: k, down: down, mod: mod, rep: rep, f: f)
    }

    // MARK: Keys

    func testAKeyIsSentDownThenUp() {
        XCTAssertEqual(down(8), [key(8, down: true)])
        XCTAssertEqual(up(8), [key(8, down: false)])
    }

    func testAutoRepeatOfAHeldKeyIsSentAsRepeat() {
        _ = down(8)
        XCTAssertEqual(down(8, repeat: true), [key(8, down: true, rep: true)])
    }

    func testAKeyThatWentDownElsewhereStaysThere() {
        // Pressed before the window had the keyboard: its repeats and its
        // release belong to whatever got the press.
        XCTAssertEqual(down(8, repeat: true), [])
        XCTAssertEqual(up(8), [])
    }

    func testNumericPadAndCapsLockFlagsRideAlong() {
        XCTAssertEqual(down(126, flags: numericPad | capsLock),
                       [key(126, down: true, f: numericPad | capsLock)])
    }

    // MARK: Modifiers

    func testCommandIsAModifierChangeAndRidesOnLaterKeys() {
        XCTAssertEqual(flags(55, command | leftCommandDevice), [key(55, down: true, mod: true, f: command)])
        XCTAssertEqual(down(8, flags: command | leftCommandDevice), [key(8, down: true, f: command)])
        XCTAssertEqual(up(8, flags: command), [key(8, down: false, f: command)])
        XCTAssertEqual(flags(55, 0), [key(55, down: false, mod: true)])
    }

    func testAModifierHeldBeforeTheWindowHadTheKeyboardIsLeftOut() {
        // Command was down already: Command-C here must not become a copy
        // on the other Mac, and Command's release is not ours to send.
        XCTAssertEqual(down(8, flags: command), [key(8, down: true)])
        XCTAssertEqual(flags(55, 0), [])
    }

    func testBothShiftKeysEachComeUpOnce() {
        _ = flags(56, shift)              // left Shift down
        _ = flags(60, shift)              // right Shift down
        // Right Shift up while the left one still holds the flag.
        XCTAssertEqual(flags(60, shift), [key(60, down: false, mod: true, f: shift)])
        XCTAssertEqual(flags(56, 0), [key(56, down: false, mod: true)])
    }

    func testCapsLockIsPassedOnAsItToggles() {
        XCTAssertEqual(flags(57, capsLock), [key(57, down: true, mod: true, f: capsLock)])
        XCTAssertEqual(flags(57, 0), [key(57, down: false, mod: true)])
    }

    // MARK: Letting go

    func testReleaseAllLiftsKeysBeforeModifiers() {
        _ = flags(55, command)
        _ = down(8, flags: command)
        _ = down(9, flags: command)

        XCTAssertEqual(forwarder.releaseAll(), [
            key(8, down: false, f: command),
            key(9, down: false, f: command),
            key(55, down: false, mod: true),
        ])
        XCTAssertEqual(forwarder.releaseAll(), [])
        XCTAssertFalse(forwarder.holdsKeys)
        // Nothing is ours any more.
        XCTAssertEqual(up(8), [])
    }

    func testHoldsKeysWhileAnythingIsDown() {
        XCTAssertFalse(forwarder.holdsKeys)
        _ = flags(58, 0x80000)
        XCTAssertTrue(forwarder.holdsKeys)
    }
}
