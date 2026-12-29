import XCTest

final class CursorBurstTests: XCTestCase {
    let screen = CGRect(x: 0, y: 0, width: 1194, height: 834)
    func point(_ x: Int) -> CGPoint { CGPoint(x: x, y: 50) }

    func testIrregularBurstsRetainIntermediatePointsAndSettle() {
        var state = CursorBurst()
        func step(_ x: Int, _ t: Double, _ data: [Int] = []) -> CGPoint {
            state.next(point(x), points: data.map(point), at: t, dragging: false, bounds: screen) ?? point(x)
        }
        XCTAssertEqual(step(10, 0), point(10))
        XCTAssertEqual(step(20, 0.008), point(20))
        let first = step(60, 0.036, [30,40,50,60])
        XCTAssertGreaterThan(first.x, 20)
        let middle = step(60, 0.044)
        XCTAssertGreaterThan(middle.x, first.x)
        XCTAssertLessThan(middle.x, 60)
        XCTAssertEqual(step(60, 0.061), point(60))
        XCTAssertEqual(state.bursts, 1)
    }

    func testNoBacklogAfterLongRunsAndReversalOrDrag() {
        var state = CursorBurst()
        for i in 0..<1000 {
            let t = Double(i) * 0.1
            _ = state.next(point(10), points: [], at: t, dragging: false, bounds: screen)
            _ = state.next(point(20), points: [], at: t+0.008, dragging: false, bounds: screen)
            XCTAssertNotNil(state.next(point(50), points: [point(35),point(50)], at: t+0.036, dragging: false, bounds: screen))
            XCTAssertNil(state.next(point(25), points: [point(40)], at: t+0.050, dragging: i%2 == 0, bounds: screen))
        }
    }

    func testSplitBatchDoesNotJumpOrKeepPushingTheDeadlineOut() {
        var state = CursorBurst()
        func step(_ x: Int, _ t: Double, _ xs: [Int] = []) -> Double {
            let p = point(x)
            return (state.next(p, points: xs.map(point), at: t, dragging: false, bounds: screen) ?? p).x
        }
        XCTAssertEqual(step(10, 0), 10)
        XCTAssertEqual(step(20, 0.008), 20)
        let first = step(50, 0.036, [30,40,50])
        let second = step(60, 0.040, [60])
        XCTAssertGreaterThan(second, first)
        XCTAssertLessThan(second, 50)
        XCTAssertLessThan(step(70, 0.048), 70)
        XCTAssertEqual(step(70, 0.061), 70)
        XCTAssertEqual(state.bursts, 1)
    }

    func testLateTapAndRealDirectionChanges() {
        var state = CursorBurst()
        func step(_ x: Int, _ t: Double, _ xs: [Int] = []) -> Double {
            let p = point(x)
            return (state.next(p, points: xs.map(point), at: t, dragging: false, bounds: screen) ?? p).x
        }
        _ = step(10, 0)
        _ = step(20, 0.008)
        let first = step(60, 0.036)
        XCTAssertLessThan(first, 60)
        XCTAssertGreaterThan(step(60, 0.040, [40, 50, 60]), first)
        XCTAssertEqual(step(15, 0.044), 15)
        XCTAssertEqual(step(15, 0.048), 15)
    }

    func testDistancePacingIgnoresUnevenSampleSpacing() throws {
        var state = CursorBurst()
        _ = state.next(point(0), points: [], at: 0, dragging: false, bounds: screen)
        _ = state.next(point(10), points: [], at: 0.008, dragging: false, bounds: screen)
        _ = state.next(point(50), points: [11,12,14,50].map(point), at: 0.032, dragging: false, bounds: screen)
        let mid = try XCTUnwrap(state.next(point(50), points: [], at: 0.040, dragging: false, bounds: screen))
        XCTAssertEqual(mid.x, 30, accuracy: 0.01)
    }

    func testSmallBatchesFinishWithoutDrifting() {
        var state = CursorBurst()
        _ = state.next(point(10), points: [], at: 0, dragging: false, bounds: screen)
        _ = state.next(point(11), points: [], at: 0.008, dragging: false, bounds: screen)
        let p = state.next(point(13), points: [point(12),point(13)], at: 0.036, dragging: false, bounds: screen)
        XCTAssertNotNil(p)
        XCTAssertEqual(state.next(point(13), points: [], at: 0.061, dragging: false, bounds: screen), point(13))
    }

    func testTransitionBackToIndividualSamplesDoesNotBuildALaggingQueue() {
        var state = CursorBurst()
        _ = state.next(point(10), points: [], at: 0, dragging: false, bounds: screen)
        _ = state.next(point(20), points: [], at: 0.008, dragging: false, bounds: screen)
        _ = state.next(point(50), points: [point(30), point(40)], at: 0.032, dragging: false, bounds: screen)
        for i in 1...50 {
            let value = point(50+i*4)
            let result = state.next(value, points: [value], at: 0.032+Double(i)*0.008,
                                    dragging: false, bounds: screen) ?? value
            XCTAssertLessThanOrEqual(result.x, value.x)
            if i >= 10 { XCTAssertEqual(result, value) }
        }
        XCTAssertNil(state.next(point(252), points: [], at: 0.45, dragging: true, bounds: screen))
        XCTAssertNil(state.next(point(260), points: [], at: 0.47, dragging: false, bounds: screen))
    }

    func testIgnoreStaleAndOffscreenSamples() {
        var state = CursorBurst()
        for x in 1...5 {
            XCTAssertNil(state.next(point(10*x), points: [point(-5),point(900)], at: 0.25+0.025*Double(x), dragging: false, bounds: screen))
        }
    }
}
