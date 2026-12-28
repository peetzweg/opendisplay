// Fake OpenDisplay receiver — speaks just enough of the wire protocol to
// stand in for a third device: sends hello + pings, consumes video frames,
// reports receive rate. For Mac-side scale testing only.
import Foundation
import Network

let port: UInt16 = 9000
let listener = try! NWListener(using: .tcp, on: NWEndpoint.Port(rawValue: port)!)

func frame(_ json: String) -> Data {
    let payload = Data(json.utf8)
    var header = UInt32(payload.count).bigEndian
    var d = Data(bytes: &header, count: 4)
    d.append(payload)
    return d
}

// Pass "rotate" as arg 1 to announce a portrait re-hello 20s after connect
// (and back to landscape at 45s) — simulates device rotation for testing
// the Mac's rebuild path without physical hardware.
let args = Set(CommandLine.arguments.dropFirst())
let simulateRotation = args.contains("rotate")

// Pass "brightness" to offer backlight control (PROTOCOL.md 6.9): prints each
// brightness message from the Mac, reports every level it sets, and 15s after
// the Mac first asks moves the level itself, as Control Center would.
let offersBrightness = args.contains("brightness")

func hello(wide: Int, high: Int, level: Double) -> String {
    let brightness = offersBrightness ? ",\"brightness\":{\"level\":\(level)}" : ""
    return "{\"type\":\"hello\",\"pixelsWide\":\(wide),\"pixelsHigh\":\(high),\"scale\":2,\"device\":\"iPad\",\"id\":\"FAKE-3\"\(brightness)}"
}

listener.newConnectionHandler = { conn in
    print("connection from \(conn.endpoint)")
    var frames = 0, bytes = 0
    var windowStart = Date()
    var level = 0.5
    var asked = false
    conn.start(queue: .global())
    // iPad Pro 12.9" panel: 2732x2048 @2x
    conn.send(content: frame(hello(wide: 2732, high: 2048, level: level)),
              completion: .contentProcessed { _ in })
    func report() {
        conn.send(content: frame("{\"type\":\"brightness\",\"level\":\(level)}"),
                  completion: .contentProcessed { _ in })
    }
    func brightness(_ payload: Data) {
        guard offersBrightness, payload.first == UInt8(ascii: "{"),
              let obj = try? JSONSerialization.jsonObject(with: payload) as? [String: Any],
              obj["type"] as? String == "brightness" else { return }
        print("brightness from the Mac: \(String(decoding: payload, as: UTF8.self))")
        if let set = obj["level"] as? Double {
            level = min(max(set, 0), 1)
            report()
        }
        guard !asked else { return }
        asked = true
        DispatchQueue.global().asyncAfter(deadline: .now() + 15) {
            level = 0.8
            print("moving the level on the device -> \(level)")
            report()
        }
    }
    if simulateRotation {
        DispatchQueue.global().asyncAfter(deadline: .now() + 20) {
            print("simulating rotation -> portrait")
            conn.send(content: frame(hello(wide: 2048, high: 2732, level: level)),
                      completion: .contentProcessed { _ in })
        }
        DispatchQueue.global().asyncAfter(deadline: .now() + 45) {
            print("simulating rotation -> landscape")
            conn.send(content: frame(hello(wide: 2732, high: 2048, level: level)),
                      completion: .contentProcessed { _ in })
        }
    }
    let timer = DispatchSource.makeTimerSource(queue: .global())
    timer.schedule(deadline: .now() + 1, repeating: 2)
    timer.setEventHandler {
        let t = Date().timeIntervalSince1970 * 1000
        conn.send(content: frame("{\"type\":\"ping\",\"t\":\(t)}"),
                  completion: .contentProcessed { _ in })
    }
    timer.resume()
    func readLoop() {
        conn.receive(minimumIncompleteLength: 4, maximumLength: 4) { data, _, _, err in
            guard let data, data.count == 4, err == nil else { print("closed"); timer.cancel(); return }
            let len = Int(UInt32(bigEndian: data.withUnsafeBytes { $0.loadUnaligned(as: UInt32.self) }))
            guard len > 0, len < 1 << 24 else { print("bad length \(len)"); timer.cancel(); return }
            conn.receive(minimumIncompleteLength: len, maximumLength: len) { payload, _, _, err in
                guard let payload, payload.count == len, err == nil else { print("closed"); timer.cancel(); return }
                brightness(payload)
                frames += 1
                bytes += len
                let el = Date().timeIntervalSince(windowStart)
                if el >= 5 {
                    print(String(format: "recv %.0f frames/s  %.1f Mbit/s",
                                 Double(frames) / el, Double(bytes) * 8 / el / 1_000_000))
                    frames = 0; bytes = 0; windowStart = Date()
                }
                readLoop()
            }
        }
    }
    readLoop()
}
listener.start(queue: .global())
print("fake receiver listening on \(port)")
RunLoop.main.run()
