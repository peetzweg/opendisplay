import XCTest

/// How the sender turns a receiver's `macKey` messages into keyboard events
/// (PROTOCOL.md 6.9), and what it lets go of when the receiver goes away.
final class KeyInjectionTests: XCTestCase {
    private let command: UInt64 = 0x100000
    private var injection = KeyInjection()

    private func apply(_ k: Int, down: Bool, mod: Bool = false, rep: Bool = false,
                       f: UInt64 = 0) -> KeyInjection.Stroke? {
        injection.apply(ReceiverInput.Key(k: k, down: down, mod: mod, rep: rep, f: f))
    }

    func testAKeyBecomesAKeyDownAndUpWithItsFlags() {
        XCTAssertEqual(apply(8, down: true, f: command),
                       KeyInjection.Stroke(keyCode: 8, down: true, modifier: false,
                                           flags: command, isRepeat: false))
        XCTAssertEqual(apply(8, down: false, f: command)?.down, false)
    }

    func testAModifierIsMarkedAsOne() {
        let stroke = apply(55, down: true, mod: true, f: command)
        XCTAssertEqual(stroke?.modifier, true)
        XCTAssertEqual(stroke?.flags, command)
    }

    func testRepeatOfAHeldKeyIsMarkedAutoRepeat() {
        _ = apply(8, down: true)
        XCTAssertEqual(apply(8, down: true, rep: true)?.isRepeat, true)
    }

    func testRepeatOrReleaseOfAKeyThatIsNotHeldIsIgnored() {
        XCTAssertNil(apply(8, down: true, rep: true))
        XCTAssertNil(apply(8, down: false))
        XCTAssertNil(apply(55, down: false, mod: true))
    }

    func testCapsLockIsPassedOnWithoutBeingHeld() {
        XCTAssertNotNil(apply(57, down: true, mod: true, f: 0x10000))
        XCTAssertNotNil(apply(57, down: false, mod: true))
        XCTAssertTrue(injection.releaseAll().isEmpty)
    }

    func testReleaseAllLiftsKeysThenModifiers() {
        _ = apply(55, down: true, mod: true, f: command)
        _ = apply(8, down: true, f: command)

        let released = injection.releaseAll()
        XCTAssertEqual(released, [
            KeyInjection.Stroke(keyCode: 8, down: false, modifier: false, flags: command, isRepeat: false),
            KeyInjection.Stroke(keyCode: 55, down: false, modifier: true, flags: 0, isRepeat: false),
        ])
        XCTAssertTrue(injection.releaseAll().isEmpty)
        XCTAssertNil(apply(8, down: false))
    }
}
