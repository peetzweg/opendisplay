// The local control interface (CONTROL.md), the parts without a socket:
// splitting a byte stream into lines, reading a client's line and writing
// the server's lines. No AppKit and no I/O, so all of it runs in the unit
// tests.

import Foundation

enum ControlProtocol {
    /// `v` in `hello` and `welcome`.
    static let version = 1
    /// A client whose line grows past this is disconnected.
    static let maxLineBytes = 16 * 1024
    /// Further connections are closed at once.
    static let maxClients = 8
    /// Longer client names are cut.
    static let maxNameLength = 64
}

/// Bytes in, complete lines out. A line ends at "\n"; a "\r" before it is
/// dropped, and empty lines are skipped.
struct ControlLineBuffer {
    private var pending = Data()
    let limit: Int

    init(limit: Int = ControlProtocol.maxLineBytes) {
        self.limit = limit
    }

    /// The complete lines in what has arrived so far, or nil once a line is
    /// longer than the limit: the client is then disconnected.
    mutating func append(_ bytes: Data) -> [Data]? {
        pending.append(bytes)
        var lines: [Data] = []
        while let end = pending.firstIndex(of: 0x0A) {
            var line = pending[pending.startIndex..<end]
            if line.last == 0x0D { line = line.dropLast() }
            guard line.count <= limit else { return nil }
            if !line.isEmpty { lines.append(Data(line)) }
            pending = Data(pending[pending.index(after: end)...])
        }
        return pending.count <= limit ? lines : nil
    }
}

/// A client's line. Anything else (not JSON, an unknown `op`, a known `op`
/// whose fields do not fit) is ignored, so the interface can grow.
enum ControlRequest: Equatable {
    case hello(version: Int, client: String)
    case set(id: String, level: Double)

    init?(line: Data) {
        guard let object = try? JSONSerialization.jsonObject(with: line) as? [String: Any],
              let op = object["op"] as? String else { return nil }
        switch op {
        case "hello":
            guard let version = Self.number(object["v"]).flatMap({ Int(exactly: $0) }) else { return nil }
            // The name goes into the log and the menu: one line, short.
            let client = ((object["client"] as? String) ?? "").unicodeScalars
                .filter { !CharacterSet.controlCharacters.contains($0) }
            self = .hello(version: version,
                          client: String(String.UnicodeScalarView(client).prefix(ControlProtocol.maxNameLength)))
        case "set":
            guard let id = object["id"] as? String, let level = Self.number(object["level"]) else { return nil }
            self = .set(id: id, level: min(max(level, 0), 1))
        default:
            return nil
        }
    }

    /// A JSON number. JSONSerialization hands `true` over as a number too.
    private static func number(_ value: Any?) -> Double? {
        guard let number = value as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID() else { return nil }
        let double = number.doubleValue
        return double.isFinite ? double : nil
    }
}

/// One entry of `state`.
struct ControlDisplay: Equatable {
    /// The receiver's `hello.id`: the same over cable, WiFi and renames.
    var id: String
    var name: String
    /// `hello.device`: "iPad", "iPhone", …
    var kind: String
    /// The virtual display, or nil in mirror mode and while it is rebuilt.
    var displayID: UInt32?
    /// "extend" or "mirror".
    var mode: String
    /// The backlight level, or nil when the receiver does not offer it.
    var brightness: Double?
}

/// The server's lines, each one JSON object ending in "\n". Keys come in a
/// fixed order and levels with four decimals, as on the wire.
enum ControlLine {
    static func welcome(app: String, version: String) -> Data {
        line("{\"op\":\"welcome\",\"v\":\(ControlProtocol.version),\"app\":\(string(app)),"
            + "\"version\":\(string(version))}")
    }

    static func state(_ displays: [ControlDisplay]) -> Data {
        let entries = displays.map { display in
            "{\"id\":\(string(display.id)),\"name\":\(string(display.name)),"
                + "\"kind\":\(string(display.kind)),"
                + "\"displayID\":\(display.displayID.map { String($0) } ?? "null"),"
                + "\"mode\":\(string(display.mode)),"
                + "\"brightness\":\(display.brightness.map(level) ?? "null")}"
        }
        return line("{\"op\":\"state\",\"displays\":[\(entries.joined(separator: ","))]}")
    }

    private static func line(_ json: String) -> Data {
        Data((json + "\n").utf8)
    }

    private static func level(_ value: Double) -> String {
        String(format: "%.4f", min(max(value, 0), 1))
    }

    /// A JSON string literal, escaped by JSONSerialization.
    private static func string(_ value: String) -> String {
        guard let data = try? JSONSerialization.data(
            withJSONObject: value, options: [.fragmentsAllowed, .withoutEscapingSlashes]) else { return "\"\"" }
        return String(decoding: data, as: UTF8.self)
    }
}
