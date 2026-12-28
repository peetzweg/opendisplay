import XCTest
import Network

final class VideoDatagramTests: XCTestCase {
    func testLargeDeltasDoNotOscillateBetweenPaths() {
        var path = WirelessFramePath()
        XCTAssertTrue(path.useDatagrams(bytes: 24_000))
        XCTAssertFalse(path.useDatagrams(bytes: 50_000))
        for _ in 0..<7 { XCTAssertFalse(path.useDatagrams(bytes: 7_000)) }
        XCTAssertFalse(path.useDatagrams(bytes: 29_000))
        for _ in 0..<7 { XCTAssertFalse(path.useDatagrams(bytes: 7_000)) }
        XCTAssertTrue(path.useDatagrams(bytes: 7_000))
    }

    func testRetryStaysOnTCPDuringCooldown() {
        var retry = WirelessRetry()
        XCTAssertTrue(retry.allowed(at: 0))
        retry.failed(at: 1)
        XCTAssertFalse(retry.allowed(at: 5))
        XCTAssertTrue(retry.allowed(at: 6))
        retry.failed(at: 7)
        XCTAssertFalse(retry.allowed(at: 16))
        XCTAssertTrue(retry.allowed(at: 17))
        for _ in 0..<12 { retry.failed(at: 30) }
        XCTAssertTrue(retry.allowed(at: 90))
    }

    func testReverseOrderDuplicateAndReplay() throws {
        let tx = VideoPackets()
        var rx = try XCTUnwrap(VideoPackets(secret: tx.secret))
        let input = Data(repeating: 23, count: VideoPackets.maxFrame)
        let parts = try XCTUnwrap(tx.packets(input, sequence: 1))
        XCTAssertNil(rx.accept(parts.last!, floor: 1))
        XCTAssertTrue(parts.allSatisfy { $0.count <= 1200 })
        let frames = parts.reversed().compactMap { rx.accept($0, floor: 1) }
        XCTAssertEqual(frames.map { $0.1 }, [input])
        for part in parts { XCTAssertNil(rx.accept(part, floor: 2)) }
        XCTAssertNil(tx.packets(input + Data([1]), sequence: 2))
    }

    func testWrongSessionTamperingAndMalformedSizes() throws {
        let tx = VideoPackets()
        var rx = try XCTUnwrap(VideoPackets(secret: tx.secret))
        var stale = VideoPackets()
        var part = try XCTUnwrap(tx.packets(Data([1,2,3]), sequence: 1)?.first)
        XCTAssertNil(stale.accept(part, floor: 1))
        for n in 0..<part.count { XCTAssertNil(rx.accept(part.prefix(n), floor: 1)) }
        part[part.count-1] ^= 1
        XCTAssertNil(rx.accept(part, floor: 1))
        part[6] = 255
        XCTAssertNil(rx.accept(part, floor: 1))
        XCTAssertNil(VideoPackets(secret: ""))
    }

    func testLostDeltaBlocksFollowingTCPFrameUntilRepair() {
        var d = VideoDelivery()
        XCTAssertFalse(d.append(.ticket(2)))
        XCTAssertTrue(d.append(.ticket(1)))
        XCTAssertTrue(d.append(.reliable(Data([2]))))
        d.insert(Data([3]), at: 2)
        XCTAssertTrue(d.append(.ticket(2)))
        XCTAssertNil(d.take())
        d.insert(Data([1]), at: 1)
        XCTAssertEqual([d.take(),d.take(),d.take()].compactMap { $0 }, [Data([1]),Data([2]),Data([3])])
        XCTAssertNil(d.take())
        for i in 0..<VideoPackets.window { XCTAssertTrue(d.append(.ticket(UInt32(i+3)))) }
        XCTAssertFalse(d.append(.reliable(Data())))
    }

    func testLoopbackAndMissingFrameTimeout() throws {
        let queue = DispatchQueue(label: "wireless.test")
        let down = VideoDownlink(queue: queue)
        let host = NWEndpoint.Host("127.0.0.1")
        var up: VideoUplink?
        let decoded = expectation(description: "authenticated UDP frame")
        let nack = expectation(description: "missing delta")
        let fallback = expectation(description: "bounded timeout")
        let payload = Data(repeating: 77, count: 18_000)
        down.decode = { data in
            XCTAssertEqual(data, payload)
            decoded.fulfill()
            down.enqueue(.ticket(2))
        }
        down.control = { obj in
            switch obj["type"] as? String {
            case "wvPort":
                let key = VideoPackets(secret: obj["secret"] as! String)!
                let port = NWEndpoint.Port(rawValue: UInt16(obj["port"] as! Int))!
                up = VideoUplink(host: host, port: port, secret: key, peer: nil)
                up?.start(queue)
            case "wvReady":
                up?.confirm()
                XCTAssertEqual(up?.send(payload), 1)
                down.enqueue(.ticket(1))
            case "wvRepair":
                XCTAssertEqual(obj["seq"] as? UInt32, 2)
                nack.fulfill()
            case "wvStop": fallback.fulfill()
            default: XCTFail()
            }
        }
        try queue.sync { try down.start(host: host, peer: false) }
        wait(for: [decoded, nack, fallback], timeout: 5, enforceOrder: true)
        queue.sync {
            down.stop()
            up?.stop()
            down.control = nil
            down.decode = nil
        }
    }
}
