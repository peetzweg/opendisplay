// display-bounds: print "x y w h" (global CG points, top-left origin) of the display
// whose NSScreen.localizedName equals argv[1]. `display-bounds --list` prints all names.
// Exit 1 if there is no such display.
import AppKit
import CoreGraphics

var ids = [CGDirectDisplayID](repeating: 0, count: 32)
var count: UInt32 = 0
CGGetActiveDisplayList(32, &ids, &count)
let active = Set(ids.prefix(Int(count)))

let arg = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "--list"
for s in NSScreen.screens {
    guard let n = s.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { continue }
    let id = CGDirectDisplayID(n.uint32Value)
    guard active.contains(id) else { continue }
    let b = CGDisplayBounds(id)
    if arg == "--list" {
        print("\(s.localizedName)\t\(Int(b.origin.x)) \(Int(b.origin.y)) \(Int(b.width)) \(Int(b.height))")
    } else if s.localizedName == arg {
        print("\(Int(b.origin.x)) \(Int(b.origin.y)) \(Int(b.width)) \(Int(b.height))")
        exit(0)
    }
}
exit(arg == "--list" ? 0 : 1)
