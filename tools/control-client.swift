// A command-line client for the Mac sender's local control interface
// (CONTROL.md): for checking it by hand, and as an example for apps.
//
//   swiftc tools/control-client.swift -o /tmp/control-client
//   /tmp/control-client [--dev] state              print the devices once
//   /tmp/control-client [--dev] watch              print every line until Ctrl-C
//   /tmp/control-client [--dev] set <id> <level>   set a backlight, 0 to 1
//
// --dev talks to the Debug app ("OpenDisplay Dev"), which has its own socket.
import Darwin
import Foundation

setvbuf(stdout, nil, _IOLBF, 0)

func usage() -> Never {
    fputs("usage: control-client [--dev] state | watch | set <id> <level>\n", stderr)
    exit(2)
}

var arguments = Array(CommandLine.arguments.dropFirst())
let dev = arguments.first == "--dev"
if dev { arguments.removeFirst() }
guard let command = arguments.first else { usage() }
let rest = Array(arguments.dropFirst())

/// One request line, written with JSONSerialization so ids are escaped.
func line(_ object: [String: Any]) -> String {
    let data = try! JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
    return String(decoding: data, as: UTF8.self)
}

var requests = [line(["op": "hello", "v": 1, "client": "control-client"])]
switch command {
case "state", "watch":
    guard rest.isEmpty else { usage() }
case "set":
    guard rest.count == 2, let level = Double(rest[1]) else { usage() }
    requests.append(line(["op": "set", "id": rest[0], "level": level]))
default:
    usage()
}

let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
let path = support.appendingPathComponent("OpenDisplay/\(dev ? "control-dev.sock" : "control.sock")").path

let fd = socket(AF_UNIX, SOCK_STREAM, 0)
var address = sockaddr_un()
address.sun_family = sa_family_t(AF_UNIX)
address.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)
withUnsafeMutableBytes(of: &address.sun_path) { raw in
    raw.copyBytes(from: path.utf8.prefix(raw.count - 1))
}
let connected = withUnsafePointer(to: &address) {
    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
        connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
    }
}
guard fd >= 0, connected == 0 else {
    fputs("no OpenDisplay\(dev ? " Dev" : "") listening at \(path)\n", stderr)
    exit(1)
}

for request in requests {
    let bytes = Array((request + "\n").utf8)
    guard write(fd, bytes, bytes.count) == bytes.count else {
        fputs("write failed\n", stderr)
        exit(1)
    }
}

// `set` prints what comes back for one second, then exits.
if command == "set" {
    var timeout = timeval(tv_sec: 1, tv_usec: 0)
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
}

var pending = Data()
var buffer = [UInt8](repeating: 0, count: 4096)
while true {
    let count = read(fd, &buffer, buffer.count)
    if count < 0, errno == EAGAIN, command == "set" { exit(0) }
    guard count > 0 else {
        fputs("OpenDisplay closed the connection\n", stderr)
        exit(count == 0 ? 0 : 1)
    }
    pending.append(contentsOf: buffer[0..<count])
    while let end = pending.firstIndex(of: 0x0A) {
        let text = String(decoding: pending[pending.startIndex..<end], as: UTF8.self)
        pending = Data(pending[pending.index(after: end)...])
        print(text)
        let object = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any]
        // A version this client does not know: disconnect (CONTROL.md).
        if object?["op"] as? String == "welcome", object?["v"] as? Int != 1 {
            fputs("unknown version, disconnecting\n", stderr)
            exit(1)
        }
        if command == "state", object?["op"] as? String == "state" { exit(0) }
    }
}
