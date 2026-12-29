import Darwin
import Foundation

// One USB connection owns both the helper and its private pipe. Sender queue only.
final class NativeTouchLink {
    static var available: Bool {
        if #available(macOS 27.3, *) {
            return Bundle.main.url(forAuxiliaryExecutable: "TouchBridge") != nil
        }
        return false
    }

    static var enabled: Bool {
        available && UserDefaults.standard.bool(forKey: "NativeUSBTouch")
    }

    let display: UInt32
    private let process = Process()
    private let input = Pipe()
    private let output = Pipe()
    private var down = false
    private(set) var ready = false
    // The helper may exit before capture recovery observes the lock.
    private(set) var wasActive = false

    init(display: UInt32) { self.display = display }

    func start(on queue: DispatchQueue, changed: @escaping (Bool) -> Void) {
        guard let tool = Bundle.main.url(forAuxiliaryExecutable: "TouchBridge") else {
            changed(false)
            return
        }
        process.executableURL = tool
        process.arguments = [String(display)]
        process.standardInput = input
        process.standardOutput = output
        process.environment = ["PATH": "/usr/bin:/bin"]
        let fd = input.fileHandleForWriting.fileDescriptor
        guard fcntl(fd, F_SETNOSIGPIPE, 1) == 0, fcntl(fd, F_SETFL, O_NONBLOCK) == 0 else {
            changed(false)
            return
        }
        do { try process.run() } catch {
            changed(false)
            return
        }
        let reader = output.fileHandleForReading
        DispatchQueue.global().async { [weak self] in
            let reply = reader.readData(ofLength: 6)
            if reply == Data("login\n".utf8) {
                Log.info("Native USB touch control request failed")
            } else if reply == Data("match\n".utf8) {
                Log.info("Native USB touch display or capabilities mismatch")
            } else if reply == Data("ready\n".utf8) {
                queue.async { [weak self] in
                    guard let self, self.process.isRunning else { return }
                    self.wasActive = true
                    self.ready = true
                    changed(true)
                }
            }
            _ = reader.readDataToEndOfFile()
            queue.async { [weak self] in
                guard let self else { return }
                self.ready = false
                changed(false)
            }
        }
    }

    private func write(_ points: [[String: Any]]) {
        guard ready else { return }
        guard (1...2).contains(points.count),
            var data = try? JSONSerialization.data(withJSONObject: points), data.count < 512
        else {
            stop()
            return
        }
        data.append(10)
        let written = data.withUnsafeBytes {
            Darwin.write(input.fileHandleForWriting.fileDescriptor, $0.baseAddress, $0.count)
        }
        if written != data.count { stop() }
    }

    func snapshot(_ points: [[String: Any]]) {
        guard !down else { return }
        write(points)
    }

    func single(_ phase: String, _ x: Double, _ y: Double) {
        guard let state = ["began": "down", "moved": "held", "ended": "up", "cancelled": "cancelled"][phase],
            (phase == "began") != down
        else { return }
        down = phase == "began" || phase == "moved"
        write([["slot": 0, "phase": state, "x": x, "y": y]])
    }

    func stop() {
        ready = false
        try? input.fileHandleForWriting.close()
        if process.isRunning {
            let child = process
            DispatchQueue.global().asyncAfter(deadline: .now() + 1) {
                if child.isRunning { child.terminate() }
            }
        }
    }

    deinit { stop() }
}
