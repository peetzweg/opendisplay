import XCTest

/// The local control interface (CONTROL.md): lines in, lines out.
final class ControlProtocolTests: XCTestCase {

    private func request(_ json: String) -> ControlRequest? {
        ControlRequest(line: Data(json.utf8))
    }

    private func text(_ data: Data) -> String {
        String(decoding: data, as: UTF8.self)
    }

    // MARK: - Lines

    func testLinesSplitAtNewlineAcrossReads() {
        var buffer = ControlLineBuffer(limit: 100)
        XCTAssertEqual(buffer.append(Data("{\"op\":".utf8)), [])
        XCTAssertEqual(buffer.append(Data("\"hello\"}\n{\"a\":1}\r\n\n{\"b\"".utf8)),
                       [Data("{\"op\":\"hello\"}".utf8), Data("{\"a\":1}".utf8)])
        XCTAssertEqual(buffer.append(Data(":2}\n".utf8)), [Data("{\"b\":2}".utf8)])
    }

    func testALineLongerThanTheLimitEndsTheClient() {
        var buffer = ControlLineBuffer(limit: 8)
        XCTAssertEqual(buffer.append(Data("12345678\n".utf8)), [Data("12345678".utf8)])
        XCTAssertNil(buffer.append(Data("123456789\n".utf8)))
        var unfinished = ControlLineBuffer(limit: 8)
        XCTAssertNil(unfinished.append(Data("123456789".utf8)), "no newline yet, already too long")
    }

    // MARK: - Requests

    func testHello() {
        XCTAssertEqual(request(#"{"op":"hello","v":1,"client":"Lumen"}"#), .hello(version: 1, client: "Lumen"))
        XCTAssertEqual(request(#"{"op":"hello","v":2}"#), .hello(version: 2, client: ""))
        XCTAssertNil(request(#"{"op":"hello","client":"Lumen"}"#), "no version")
        XCTAssertNil(request(#"{"op":"hello","v":1.5}"#))
        XCTAssertNil(request(#"{"op":"hello","v":true}"#))
    }

    func testClientNameIsOneShortLine() {
        let long = String(repeating: "x", count: 200)
        XCTAssertEqual(request("{\"op\":\"hello\",\"v\":1,\"client\":\"\(long)\"}"),
                       .hello(version: 1, client: String(repeating: "x", count: ControlProtocol.maxNameLength)))
        XCTAssertEqual(request(#"{"op":"hello","v":1,"client":"Lu\nmen\u0007"}"#), .hello(version: 1, client: "Lumen"))
    }

    func testSetIsClampedAndNeedsANumber() {
        XCTAssertEqual(request(#"{"op":"set","id":"A","level":0.4}"#), .set(id: "A", level: 0.4))
        XCTAssertEqual(request(#"{"op":"set","id":"A","level":1}"#), .set(id: "A", level: 1))
        XCTAssertEqual(request(#"{"op":"set","id":"A","level":1.7}"#), .set(id: "A", level: 1))
        XCTAssertEqual(request(#"{"op":"set","id":"A","level":-3}"#), .set(id: "A", level: 0))
        XCTAssertNil(request(#"{"op":"set","id":"A","level":"0.4"}"#))
        XCTAssertNil(request(#"{"op":"set","id":"A","level":true}"#))
        XCTAssertNil(request(#"{"op":"set","id":"A"}"#))
        XCTAssertNil(request(#"{"op":"set","level":0.4}"#))
    }

    func testUnknownAndBrokenLinesAreIgnored() {
        XCTAssertNil(request(#"{"op":"rotate","id":"A"}"#))
        XCTAssertNil(request(#"{"id":"A"}"#))
        XCTAssertNil(request(#"["op","set"]"#))
        XCTAssertNil(request("not json"))
        XCTAssertEqual(request(#"{"op":"set","id":"A","level":0.5,"fade":2}"#), .set(id: "A", level: 0.5),
                       "unknown fields are ignored")
    }

    // MARK: - Server lines

    func testWelcome() {
        XCTAssertEqual(text(ControlLine.welcome(app: "OpenDisplay", version: "1.38.0")),
                       #"{"op":"welcome","v":1,"app":"OpenDisplay","version":"1.38.0"}"# + "\n")
    }

    func testStateWritesEveryFieldWithNulls() {
        let state = ControlLine.state([
            ControlDisplay(id: "6F1C", name: "Kim's \"iPad\"", kind: "iPad", displayID: 180, mode: "extend",
                           brightness: 0.62),
            ControlDisplay(id: "B2", name: "iPhone", kind: "iPhone", displayID: nil, mode: "mirror",
                           brightness: nil),
        ])
        XCTAssertEqual(text(state),
                       #"{"op":"state","displays":["#
                       + #"{"id":"6F1C","name":"Kim's \"iPad\"","kind":"iPad","displayID":180,"mode":"extend","#
                       + #""brightness":0.6200},"#
                       + #"{"id":"B2","name":"iPhone","kind":"iPhone","displayID":null,"mode":"mirror","#
                       + #""brightness":null}]}"# + "\n")
        XCTAssertEqual(text(ControlLine.state([])), #"{"op":"state","displays":[]}"# + "\n")
    }

    func testStateIsValidJSONAndOneLine() throws {
        let state = ControlLine.state([
            ControlDisplay(id: "a/b", name: "line\nbreak", kind: "iPad", displayID: 4_294_967_295,
                           mode: "extend", brightness: 1),
        ])
        XCTAssertEqual(state.filter { $0 == 0x0A }.count, 1)
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: state) as? [String: Any])
        let entry = try XCTUnwrap((object["displays"] as? [[String: Any]])?.first)
        XCTAssertEqual(entry["id"] as? String, "a/b")
        XCTAssertEqual(entry["name"] as? String, "line\nbreak")
        XCTAssertEqual(entry["displayID"] as? Int, 4_294_967_295)
        XCTAssertEqual(entry["brightness"] as? Double, 1)
    }
}
