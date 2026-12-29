import Foundation

// Standalone test target does not link the app's file logger.
enum Log {
    static func info(_ message: String) { print(message) }
}

@main struct LinkTest {
    static func main() {
        let q = DispatchQueue(label: "test")
        let link = NativeTouchLink(display: 123)
        q.async {
            precondition(!link.wasActive)
            var sent = false
            link.start(on: q) { ready in
                guard ready else { exit(sent ? 0 : 2) }
                link.single("moved", 0.1, 0.1)
                link.single("began", 0.1, 0.2)
                link.single("moved", 0.3, 0.4)
                link.single("ended", 0.5, 0.6)
                link.single("ended", 0.5, 0.6)
                link.snapshot([
                    ["slot": 0, "phase": "down", "x": 0.3, "y": 0.4],
                    ["slot": 1, "phase": "down", "x": 0.6, "y": 0.4],
                ])
                sent = true
                link.stop()
                precondition(link.wasActive && !link.ready)
            }
        }
        q.asyncAfter(deadline: .now() + 5) { exit(3) }
        dispatchMain()
    }
}
