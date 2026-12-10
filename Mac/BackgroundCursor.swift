// Compiled into the Mac sender and the Mac receiver.
//
// Hide and show the system cursor from an app that is not frontmost.
// CGDisplayHideCursor is honored only for the active app; the WindowServer
// connection property below lifts that. It is private API (the same switch
// Synergy and Deskflow use on macOS), looked up at run time so a system
// without it costs nothing but the hiding.

import CoreGraphics
import Darwin
import Foundation

enum BackgroundCursor {
    private static let lock = NSLock()
    private static var hidden = false

    private static let allowed: Bool = {
        typealias ConnectionFn = @convention(c) () -> Int32
        typealias SetPropertyFn = @convention(c) (Int32, Int32, CFString, CFTypeRef) -> Int32
        let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
        guard let conn = dlsym(rtldDefault, "_CGSDefaultConnection"),
              let set = dlsym(rtldDefault, "CGSSetConnectionProperty") else { return false }
        let cid = unsafeBitCast(conn, to: ConnectionFn.self)()
        return unsafeBitCast(set, to: SetPropertyFn.self)(
            cid, cid, "SetsCursorInBackground" as CFString, kCFBooleanTrue) == 0
    }()

    /// Balanced with `show()`: a second hide is a no-op, so callers never
    /// have to count.
    static func hide() {
        lock.lock(); defer { lock.unlock() }
        guard !hidden, allowed else { return }
        hidden = true
        CGDisplayHideCursor(CGMainDisplayID())
    }

    static func show() {
        lock.lock(); defer { lock.unlock() }
        guard hidden else { return }
        hidden = false
        CGDisplayShowCursor(CGMainDisplayID())
    }
}
