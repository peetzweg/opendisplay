import XCTest
import CoreGraphics

final class CursorSourceTests: XCTestCase {
    private let bounds = CGRect(x: 0, y: 0, width: 1194, height: 834)
    private func p(_ x: Double) -> CGPoint { CGPoint(x: x, y: 10) }

    func testRemoteDoesNotEnterLocalHistoryAndLocalResumesOnFirstEvent() {
        var sources = CursorSources()
        sources.record(p(10), forwarded: false, at: 1, stamp: 1)
        sources.record(p(20), forwarded: true, at: 1.001, stamp: 2)
        let remote = sources.take(at: 1.002)
        XCTAssertTrue(remote.forwarded)
        XCTAssertTrue(remote.reset)
        XCTAssertTrue(remote.localPoints.isEmpty)
        sources.record(p(30), forwarded: false, at: 1.003, stamp: 3)
        sources.record(p(20), forwarded: true, at: 1.004, stamp: 2)
        let local = sources.take(at: 1.005)
        XCTAssertFalse(local.forwarded)
        XCTAssertTrue(local.reset)
        XCTAssertEqual(local.localPoints, [p(30)])
        XCTAssertFalse(sources.take(at: 1.006).reset)
    }

    func testBothHandoffsInOneTickNeverJoinUnrelatedTrajectories() {
        var sources = CursorSources()
        for i in 0..<1000 {
            let now = Double(i) * 0.004
            sources.record(p(1), forwarded: false, at: now)
            sources.record(p(900), forwarded: true, at: now + 0.001)
            sources.record(p(21), forwarded: false, at: now + 0.002)
            let s = sources.take(at: now + 0.003)
            XCTAssertTrue(s.reset)
            XCTAssertFalse(s.forwarded)
            XCTAssertEqual(s.localPoints, [p(21)])
        }
    }

    func testHandoffDiscardsDelayedLocalCallbackAndDoesNotResetEveryRemoteMove() {
        var sources = CursorSources()
        sources.record(p(20), forwarded: false, at: 1, stamp: 10)
        sources.record(p(300), forwarded: true, at: 1.001, stamp: 12)
        sources.record(p(22), forwarded: false, at: 1.002, stamp: 11)
        let first = sources.take(at: 1.003)
        XCTAssertTrue(first.forwarded)
        XCTAssertTrue(first.localPoints.isEmpty)
        sources.record(p(301), forwarded: true, at: 1.004, stamp: 13)
        let second = sources.take(at: 1.005)
        XCTAssertTrue(second.forwarded)
        XCTAssertFalse(second.reset)
        sources.record(p(40), forwarded: false, at: 1.006, stamp: 14)
        XCTAssertFalse(sources.take(at: 1.007).forwarded)
    }

    func testMissingTapAndStalePositionsAreBounded() {
        var sources = CursorSources()
        sources.record(p(1), forwarded: true, at: 0)
        XCTAssertTrue(sources.take(at: 0.1).forwarded)
        XCTAssertFalse(sources.take(at: 0.16).forwarded)
        for x in 1...40 { sources.record(p(Double(x)), forwarded: false, at: 1) }
        XCTAssertEqual(sources.take(at: 1.005).localPoints, (35...40).map { p(Double($0)) })
        sources.record(p(41), forwarded: false, at: 1.01)
        XCTAssertTrue(sources.take(at: 1.03).localPoints.isEmpty)
    }
}
