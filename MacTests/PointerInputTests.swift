import XCTest

/// The receiving computer's own mouse on the stream (PROTOCOL.md 6.9): what
/// may cross the wire, and what the sender refuses to turn into input.
final class PointerInputTests: XCTestCase {

    private func pointer(_ fields: [String: Any]) -> PointerInput.Pointer? {
        var json: [String: Any] = ["type": "pointer", "phase": "began", "x": 0.25, "y": 0.75,
                                   "button": 1, "clicks": 1, "mod": 0]
        fields.forEach { json[$0.key] = $0.value }
        return PointerInput.Pointer(json: json)
    }

    private func scroll(_ fields: [String: Any]) -> PointerInput.Scroll? {
        var json: [String: Any] = ["type": "trackpadScroll", "phase": "changed",
                                   "dx": 1.5, "dy": -3, "mod": 0]
        fields.forEach { json[$0.key] = $0.value }
        return PointerInput.Scroll(json: json)
    }

    // MARK: pointer

    func testPointerRoundTripsThroughItsJSON() throws {
        let original = PointerInput.Pointer(phase: .moved, x: 0.5, y: 0.125, button: 2, clicks: 2,
                                            mod: 0x40000, t: 1234.5)
        let data = try JSONSerialization.data(withJSONObject: original.json)
        let parsed = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])

        XCTAssertEqual(parsed["type"] as? String, "pointer")
        XCTAssertEqual(PointerInput.Pointer(json: parsed), original)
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
        XCTAssertNil(PointerInput.Pointer(json: json))
    }

    // MARK: trackpadScroll

    func testScrollRoundTripsThroughItsJSON() throws {
        let original = PointerInput.Scroll(phase: .began, dx: -2.25, dy: 7, mod: 0x20000)
        let data = try JSONSerialization.data(withJSONObject: original.json)
        let parsed = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])

        XCTAssertEqual(parsed["type"] as? String, "trackpadScroll")
        XCTAssertEqual(PointerInput.Scroll(json: parsed), original)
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

    // MARK: capability

    func testSenderCapabilityIsReadFromTheWelcome() {
        XCTAssertTrue(PointerInput.senderAccepts(welcome: ["type": "welcome", "pv": 3,
                                                           "input": ["pointer", "future"]]))
        XCTAssertFalse(PointerInput.senderAccepts(welcome: ["type": "welcome", "pv": 3]))
        XCTAssertFalse(PointerInput.senderAccepts(welcome: ["type": "welcome", "input": "pointer"]))
    }
}
