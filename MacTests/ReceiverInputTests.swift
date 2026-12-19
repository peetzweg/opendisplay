import XCTest

/// The receiving computer's own mouse on the stream (PROTOCOL.md 6.9): what
/// may cross the wire, and what the sender refuses to turn into input.
final class ReceiverInputTests: XCTestCase {

    private func pointer(_ fields: [String: Any]) -> ReceiverInput.Pointer? {
        var json: [String: Any] = ["type": "pointer", "phase": "began", "x": 0.25, "y": 0.75,
                                   "button": 1, "clicks": 1, "mod": 0]
        fields.forEach { json[$0.key] = $0.value }
        return ReceiverInput.Pointer(json: json)
    }

    private func scroll(_ fields: [String: Any]) -> ReceiverInput.Scroll? {
        var json: [String: Any] = ["type": "trackpadScroll", "phase": "changed",
                                   "dx": 1.5, "dy": -3, "mod": 0]
        fields.forEach { json[$0.key] = $0.value }
        return ReceiverInput.Scroll(json: json)
    }

    // MARK: pointer

    func testPointerRoundTripsThroughItsJSON() throws {
        let original = ReceiverInput.Pointer(phase: .moved, x: 0.5, y: 0.125, button: 2, clicks: 2,
                                            mod: 0x40000, t: 1234.5)
        let data = try JSONSerialization.data(withJSONObject: original.json)
        let parsed = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])

        XCTAssertEqual(parsed["type"] as? String, "pointer")
        XCTAssertEqual(ReceiverInput.Pointer(json: parsed), original)
    }

    func testPointerTimestampIsOptional() {
        XCTAssertNil(pointer([:])?.t)
        XCTAssertEqual(pointer(["t": 99.0])?.t, 99)
    }

    func testPointerOutsideTheVideoIsRefused() {
        XCTAssertNotNil(pointer(["x": 0, "y": 1]))
        XCTAssertNil(pointer(["x": -0.01]))
        XCTAssertNil(pointer(["y": 1.01]))
        XCTAssertNil(pointer(["x": Double.nan]))
    }

    func testPointerButtonsAreOneToThree() {
        XCTAssertNotNil(pointer(["button": 3]))
        XCTAssertNil(pointer(["button": 0]))
        XCTAssertNil(pointer(["button": 4]))
        XCTAssertNil(pointer(["button": 1.5]))
    }

    func testPointerClicksAreOneToThree() {
        XCTAssertNotNil(pointer(["clicks": 3]))
        XCTAssertNil(pointer(["clicks": 0]))
        XCTAssertNil(pointer(["clicks": 4]))
    }

    func testPointerModifiersOutsideTheDeviceIndependentSixAreRefused() {
        // Caps Lock, Shift, Control, Option, Command, numeric pad.
        XCTAssertNotNil(pointer(["mod": 0x3f0000]))
        XCTAssertNil(pointer(["mod": 0x400000]))
        XCTAssertNil(pointer(["mod": -1]))
    }

    func testPointerWithAnUnknownPhaseOrMissingFieldIsRefused() {
        XCTAssertNil(pointer(["phase": "hover"]))
        var json = pointer([:])!.json
        json.removeValue(forKey: "x")
        XCTAssertNil(ReceiverInput.Pointer(json: json))
    }

    // MARK: trackpadScroll

    func testScrollRoundTripsThroughItsJSON() throws {
        let original = ReceiverInput.Scroll(phase: .began, dx: -2.25, dy: 7, mod: 0x20000)
        let data = try JSONSerialization.data(withJSONObject: original.json)
        let parsed = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])

        XCTAssertEqual(parsed["type"] as? String, "trackpadScroll")
        XCTAssertEqual(ReceiverInput.Scroll(json: parsed), original)
    }

    func testScrollDeltasAreBounded() {
        XCTAssertNotNil(scroll(["dx": 10000, "dy": -10000]))
        XCTAssertNil(scroll(["dy": 10000.5]))
        XCTAssertNil(scroll(["dx": Double.infinity]))
    }

    func testScrollEndCarriesNoTravel() {
        XCTAssertNotNil(scroll(["phase": "ended", "dx": 0, "dy": 0]))
        XCTAssertNil(scroll(["phase": "ended", "dy": 4]))
        XCTAssertNil(scroll(["phase": "cancelled", "dx": 1, "dy": 0]))
    }

    // MARK: macKey

    private func key(_ fields: [String: Any]) -> ReceiverInput.Key? {
        var json: [String: Any] = ["type": "macKey", "k": 8, "down": true, "mod": false,
                                   "rep": false, "f": 0x100000]
        fields.forEach { json[$0.key] = $0.value }
        return ReceiverInput.Key(json: json)
    }

    func testKeyRoundTripsThroughItsJSON() throws {
        let original = ReceiverInput.Key(k: 0x38, down: true, mod: true, rep: false, f: 0x20000)
        let data = try JSONSerialization.data(withJSONObject: original.json)
        let parsed = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])

        XCTAssertEqual(parsed["type"] as? String, "macKey")
        XCTAssertEqual(ReceiverInput.Key(json: parsed), original)
    }

    func testKeyCodesAreMacVirtualKeyCodes() {
        XCTAssertNotNil(key(["k": 0]))
        XCTAssertNotNil(key(["k": 127]))
        XCTAssertNil(key(["k": 128]))
        XCTAssertNil(key(["k": -1]))
        XCTAssertNil(key(["k": 3.5]))
    }

    func testKeyFlagsMayCarryFunctionBesideTheSixModifiers() {
        XCTAssertNotNil(key(["f": 0x3f0000 | 0x800000]))
        XCTAssertNil(key(["f": 0x1000000]))
        XCTAssertNil(key(["f": 0x2]))   // device-dependent bits stay home
    }

    func testKeyNeedsItsBooleans() {
        var json = key([:])!.json
        json.removeValue(forKey: "down")
        XCTAssertNil(ReceiverInput.Key(json: json))
        XCTAssertNil(key(["rep": "yes"]))
    }

    func testModifierKeysMapToTheirFlag() {
        XCTAssertEqual(ReceiverInput.modifierFlag(forKeyCode: 55), 0x100000)   // left Command
        XCTAssertEqual(ReceiverInput.modifierFlag(forKeyCode: 54), 0x100000)   // right Command
        XCTAssertEqual(ReceiverInput.modifierFlag(forKeyCode: 56), 0x20000)    // Shift
        XCTAssertEqual(ReceiverInput.modifierFlag(forKeyCode: 59), 0x40000)    // Control
        XCTAssertEqual(ReceiverInput.modifierFlag(forKeyCode: 58), 0x80000)    // Option
        XCTAssertEqual(ReceiverInput.modifierFlag(forKeyCode: 63), 0x800000)   // Function
        XCTAssertNil(ReceiverInput.modifierFlag(forKeyCode: 57))               // Caps Lock toggles
        XCTAssertNil(ReceiverInput.modifierFlag(forKeyCode: 8))
    }

    // MARK: capability

    func testSenderCapabilityIsReadFromTheWelcome() {
        XCTAssertTrue(ReceiverInput.senderAccepts(ReceiverInput.pointerCapability, welcome: ["type": "welcome", "pv": 3,
                                                           "input": ["pointer", "future"]]))
        XCTAssertFalse(ReceiverInput.senderAccepts(ReceiverInput.pointerCapability, welcome: ["type": "welcome", "pv": 3]))
        XCTAssertFalse(ReceiverInput.senderAccepts(ReceiverInput.pointerCapability, welcome: ["type": "welcome", "input": "pointer"]))
        XCTAssertTrue(ReceiverInput.senderAccepts(ReceiverInput.keyCapability,
                                                  welcome: ["type": "welcome", "input": ["pointer", "key"]]))
        XCTAssertFalse(ReceiverInput.senderAccepts(ReceiverInput.keyCapability,
                                                   welcome: ["type": "welcome", "input": ["pointer"]]))
    }
}
