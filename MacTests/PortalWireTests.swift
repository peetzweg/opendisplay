import XCTest

/// The portal's messages as they are on the wire (PROTOCOL.md 6.8). The
/// two Mac apps update separately, so the literal JSON is pinned here, not
/// only that this build can read what it writes.
final class PortalWireTests: XCTestCase {
    private func object(_ json: String) throws -> [String: Any] {
        try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
    }

    private func encoded(_ message: PortalWire.InputMessage) throws -> NSDictionary {
        let data = try XCTUnwrap(PortalWire.encode(message))
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? NSDictionary)
    }

    private let fixtures: [(json: String, message: PortalWire.InputMessage)] = [
        (#"{"type":"portalLeave","s":1,"cx":0,"cy":0,"f":0,"x":0.25,"y":1,"edge":"b"}"#,
         .init(input: .leave(at: CGPoint(x: 0.25, y: 1), edge: .bottom), sequence: 1)),
        (#"{"type":"portalMove","s":2,"cx":-120.5,"cy":33,"f":131072}"#,
         .init(input: .move, sequence: 2, travel: CGPoint(x: -120.5, y: 33), flags: 131072)),
        (#"{"type":"portalButton","s":3,"cx":4,"cy":5,"f":0,"b":1,"down":true,"clicks":2}"#,
         .init(input: .button(number: 1, down: true, clicks: 2), sequence: 3,
               travel: CGPoint(x: 4, y: 5))),
        (#"{"type":"portalScroll","s":4,"cx":4,"cy":5,"f":0,"dx":-3,"dy":12,"px":false}"#,
         .init(input: .scroll(dx: -3, dy: 12, pixels: false), sequence: 4,
               travel: CGPoint(x: 4, y: 5))),
        (#"{"type":"portalKey","s":5,"cx":4,"cy":5,"f":1048576,"k":1,"down":false,"mod":false,"rep":true}"#,
         .init(input: .key(code: 1, down: false, modifier: false, repeated: true), sequence: 5,
               travel: CGPoint(x: 4, y: 5), flags: 1_048_576)),
        (#"{"type":"portalKey","s":6,"cx":4,"cy":5,"f":1048576,"k":55,"down":true,"mod":true,"rep":false}"#,
         .init(input: .key(code: 55, down: true, modifier: true, repeated: false), sequence: 6,
               travel: CGPoint(x: 4, y: 5), flags: 1_048_576)),
        (#"{"type":"portalCancel","s":7,"cx":4,"cy":5,"f":0}"#,
         .init(input: .cancel, sequence: 7, travel: CGPoint(x: 4, y: 5))),
        (#"{"type":"portalGesture","s":8,"cx":4,"cy":5,"f":0,"g":"v","ph":4,"v":0.25,"vel":3.5,"inv":true}"#,
         .init(input: .gesture(.swipeVertical, phase: .ended, value: 0.25, velocity: 3.5, inverted: true),
               sequence: 8, travel: CGPoint(x: 4, y: 5))),
        (#"{"type":"portalGesture","s":9,"cx":4,"cy":5,"f":0,"g":"z","ph":2,"v":-0.125,"vel":0,"inv":false}"#,
         .init(input: .gesture(.zoom, phase: .changed, value: -0.125, velocity: 0, inverted: false),
               sequence: 9, travel: CGPoint(x: 4, y: 5))),
        (#"{"type":"portalGesture","s":10,"cx":4,"cy":5,"f":0,"g":"h","ph":1,"v":0.5,"vel":0,"inv":false}"#,
         .init(input: .gesture(.swipeHorizontal, phase: .began, value: 0.5, velocity: 0, inverted: false),
               sequence: 10, travel: CGPoint(x: 4, y: 5))),
        (#"{"type":"portalGesture","s":11,"cx":4,"cy":5,"f":0,"g":"p","ph":8,"v":0.5,"vel":0,"inv":true}"#,
         .init(input: .gesture(.swipePinch, phase: .cancelled, value: 0.5, velocity: 0, inverted: true),
               sequence: 11, travel: CGPoint(x: 4, y: 5))),
        (#"{"type":"portalGesture","s":12,"cx":4,"cy":5,"f":0,"g":"r","ph":2,"v":1.5,"vel":0,"inv":false}"#,
         .init(input: .gesture(.rotate, phase: .changed, value: 1.5, velocity: 0, inverted: false),
               sequence: 12, travel: CGPoint(x: 4, y: 5))),
    ]

    func testInputReadsFromTheWire() throws {
        for fixture in fixtures {
            XCTAssertEqual(PortalWire.decodeInput(try object(fixture.json)), fixture.message, fixture.json)
        }
    }

    func testInputIsWrittenToTheWire() throws {
        for fixture in fixtures {
            XCTAssertEqual(try encoded(fixture.message), try object(fixture.json) as NSDictionary,
                           fixture.json)
        }
    }

    func testOptionalFieldsHaveDefaults() throws {
        let click = PortalWire.decodeInput(try object(#"{"type":"portalButton","s":1,"b":0,"down":true}"#))
        XCTAssertEqual(click, .init(input: .button(number: 0, down: true, clicks: 1), sequence: 1))

        let key = PortalWire.decodeInput(try object(#"{"type":"portalKey","s":1,"k":4,"down":true}"#))
        XCTAssertEqual(key, .init(input: .key(code: 4, down: true, modifier: false, repeated: false),
                                  sequence: 1))

        let swipe = PortalWire.decodeInput(
            try object(#"{"type":"portalGesture","s":1,"g":"h","ph":1,"v":0}"#))
        XCTAssertEqual(swipe, .init(input: .gesture(.swipeHorizontal, phase: .began, value: 0,
                                                    velocity: 0, inverted: false), sequence: 1))
    }

    /// These values end up in input events on the receiving Mac.
    func testMalformedAndOutOfRangeInputIsDropped() throws {
        let rejected = [
            #"{"type":"portalMove"}"#,                                               // no counter
            #"{"type":"portalMove","s":1,"cx":1e300,"cy":0}"#,
            #"{"type":"portalMove","s":1,"cx":0,"cy":-2000000}"#,
            #"{"type":"portalKey","s":1}"#,
            #"{"type":"portalKey","s":1,"k":70000,"down":true}"#,
            #"{"type":"portalKey","s":1,"k":-1,"down":true}"#,
            #"{"type":"portalButton","s":1,"b":-1,"down":true}"#,
            #"{"type":"portalButton","s":1,"b":32,"down":true}"#,
            #"{"type":"portalButton","s":1,"b":1.5,"down":true}"#,
            #"{"type":"portalScroll","s":1,"dx":0,"dy":99999999999}"#,
            #"{"type":"portalLeave","s":1,"x":0.5,"y":0,"edge":"q"}"#,
            #"{"type":"portalLeave","s":1,"x":1.5,"y":0,"edge":"t"}"#,
            #"{"type":"touch","s":1}"#,
            #"{"type":"portalGesture","s":1,"g":"x","ph":1,"v":0}"#,                  // no such gesture
            #"{"type":"portalGesture","s":1,"g":"v","ph":3,"v":0}"#,                  // no such phase
            #"{"type":"portalGesture","s":1,"g":"v","ph":2}"#,
            #"{"type":"portalGesture","s":1,"g":"v","ph":2,"v":5000}"#,
            #"{"type":"portalGesture","s":1,"g":"v","ph":4,"v":0.2,"vel":-1e9}"#,
        ]
        for json in rejected {
            XCTAssertNil(PortalWire.decodeInput(try object(json)), json)
        }
        let clicks = PortalWire.decodeInput(
            try object(#"{"type":"portalButton","s":1,"b":0,"down":true,"clicks":900}"#))
        XCTAssertEqual(clicks?.input, .button(number: 0, down: true, clicks: 255))
    }

    /// The letters and numbers of PROTOCOL.md 6.8, all of them.
    func testGestureNamesAndPhasesAreTheSpecs() {
        XCTAssertEqual(PortalWire.Gesture.allCases.map(\.rawValue), ["h", "v", "p", "z", "r"])
        XCTAssertEqual([PortalWire.GesturePhase.began, .changed, .ended, .cancelled].map(\.rawValue),
                       [1, 2, 4, 8])
    }

    func testAGestureThatIsNotANumberIsNotSent() {
        let message = PortalWire.InputMessage(
            input: .gesture(.zoom, phase: .changed, value: .nan, velocity: 0, inverted: false), sequence: 1)
        XCTAssertNil(PortalWire.encode(message))
    }

    func testOfferEnterAndAlive() throws {
        XCTAssertEqual(PortalWire.offer([.top, .left]) as NSDictionary,
                       try object(#"{"type":"portal","edges":["l","t"]}"#) as NSDictionary)
        XCTAssertEqual(PortalWire.decodeOffer(try object(#"{"type":"portal","edges":["l","t"]}"#)),
                       [.top, .left])
        XCTAssertEqual(PortalWire.decodeOffer(try object(#"{"type":"portal","edges":[]}"#)), [])
        // An edge this build does not know is skipped, not fatal.
        XCTAssertEqual(PortalWire.decodeOffer(try object(#"{"type":"portal","edges":["t","z"]}"#)), [.top])
        XCTAssertNil(PortalWire.decodeOffer(try object(#"{"type":"portal"}"#)))

        XCTAssertEqual(PortalWire.enter(at: CGPoint(x: 0.75, y: 0.5)) as NSDictionary,
                       try object(#"{"type":"portalEnter","x":0.75,"y":0.5}"#) as NSDictionary)
        XCTAssertEqual(PortalWire.decodeEnter(try object(#"{"type":"portalEnter","x":0.75,"y":0.5}"#)),
                       CGPoint(x: 0.75, y: 0.5))
        XCTAssertNil(PortalWire.decodeEnter(try object(#"{"type":"portalEnter","x":7,"y":0.5}"#)))

        XCTAssertEqual(PortalWire.alive as NSDictionary,
                       try object(#"{"type":"portalAlive"}"#) as NSDictionary)
    }
}
