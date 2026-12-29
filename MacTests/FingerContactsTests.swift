import XCTest

final class FingerContactsTests: XCTestCase {
    func testJoinedFingerAndStableIDs() {
        var pad = FingerContacts<Int>()
        let video = CGRect(x: 0, y: 20, width: 100, height: 100)
        let a = CGPoint(x: 25, y: 45)
        let b = CGPoint(x: 75, y: 95)
        XCTAssertEqual(pad.sample([(1, a, .down)], video: video).first?.slot, 0)
        let both = pad.sample([(2, b, .down)], video: video)
        XCTAssertEqual(both.map(\.phase), [.held, .down])
        XCTAssertEqual(both.map(\.y), [0.25, 0.75])
        XCTAssertEqual(pad.sample([(1, a, .up)], video: video).map(\.phase), [.up, .held])
        XCTAssertEqual(pad.sample([(2, b, .held)], video: video).first?.slot, 1)
        XCTAssertEqual(pad.cancel().map(\.phase), [.cancelled])
        XCTAssertTrue(pad.cancel().isEmpty)
    }
}

extension FingerContactsTests {
    func testRejectsInvalidFramesWithoutMutatingState() {
        var sequence = TouchSequence()
        let first = TouchContact(slot: 0, x: 0, y: 1, phase: .down)
        let other = TouchContact(slot: 1, x: 1, y: 0, phase: .down)
        XCTAssertFalse(sequence.accept([]))
        XCTAssertFalse(sequence.accept([first, first]))
        XCTAssertFalse(sequence.accept([.init(slot: 2, x: 0, y: 0, phase: .down)]))
        XCTAssertFalse(sequence.accept([.init(slot: 0, x: .nan, y: 0, phase: .down)]))
        XCTAssertFalse(sequence.accept([.init(slot: 0, x: 1.01, y: 0, phase: .down)]))
        XCTAssertFalse(sequence.accept([.init(slot: 0, x: 0, y: 0, phase: .held)]))
        XCTAssertTrue(sequence.accept([first]))
        XCTAssertFalse(sequence.accept([other]))
        XCTAssertFalse(sequence.accept([first]))
        XCTAssertEqual(sequence.active, [0: first])
    }

    func testWireRoundTripAndCancellation() throws {
        var pad = FingerContacts<Int>()
        var sequence = TouchSequence()
        let video = CGRect(x: 0, y: 10, width: 100, height: 100)
        let sample = pad.sample(
            [
                (0, .zero, .down), (1, CGPoint(x: 20, y: 20), .down),
                (2, CGPoint(x: 70, y: 50), .down), (3, CGPoint(x: 50, y: 40), .down),
            ], video: video)
        let data = try JSONEncoder().encode(sample)
        let decoded = try JSONDecoder().decode([TouchContact].self, from: data)
        XCTAssertTrue(sequence.accept(decoded))
        XCTAssertEqual(sequence.active.count, 2)
        XCTAssertTrue(sequence.accept(pad.sample([(2, CGPoint(x: 110, y: 1), .held)], video: video)))
        XCTAssertEqual(sequence.active[1]?.x, 1)
        XCTAssertEqual(sequence.active[1]?.y, 0)
        XCTAssertTrue(sequence.accept(pad.sample([], video: .zero)))
        XCTAssertTrue(sequence.active.isEmpty)
    }
}
