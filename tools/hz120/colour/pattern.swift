// Colour test pattern for the iPad's display (tools/hz120/colour/README.md).
//
//   swift pattern.swift <display-name-substring> <seconds> <layout.json>
//
// Covers the display whose NSScreen name contains the substring with a black
// background and two rows of patches, drawn in the display's own colour space
// so the values reach its framebuffer unchanged:
//   row 1: neutral greys 0, 16, 32, 64, 96, 128, 192, 255 (8-bit)
//   row 2: P3 red, P3 green, P3 blue, and white
// Writes the patch centres (fraction of the display) and the expected 8-bit
// values to layout.json, then stays up for <seconds>.
import AppKit

let args = CommandLine.arguments
guard args.count == 4, let seconds = Double(args[2]) else {
    FileHandle.standardError.write("usage: pattern.swift <display> <seconds> <layout.json>\n".data(using: .utf8)!)
    exit(64)
}
let want = args[1].lowercased()
let found = NSScreen.screens.first(where: { $0.localizedName.lowercased().contains(want) })
if found?.colorSpace?.cgColorSpace == nil {
    FileHandle.standardError.write("no display matching \(want)\n".data(using: .utf8)!)
    exit(2)
}
let screen = found!
let space = screen.colorSpace!.cgColorSpace!

// `space`: the colour space the patch was drawn in (its CGColorSpace name), so
// sample.swift can work out what each patch should read in the screenshot's space.
struct Patch: Codable { let name: String; let cx: Double; let cy: Double; let expect: [Int]; let space: String }
let displaySpaceName = (space.name as String?) ?? "display-icc"
// A display profile without a standard name (the virtual display's own) is
// saved next to the layout, so sample.swift converts with the real profile.
if let icc = space.copyICCData() as Data? {
    try? icc.write(to: URL(fileURLWithPath: args[3]).deletingLastPathComponent().appendingPathComponent("display.icc"))
}
let greys = [0, 16, 32, 64, 96, 128, 192, 255]
var patches: [Patch] = []
for (i, g) in greys.enumerated() {
    patches.append(Patch(name: "grey\(g)", cx: (Double(i) + 0.5) / 8, cy: 0.25, expect: [g, g, g], space: displaySpaceName))
}
let colours: [(String, [Int])] = [("p3red", [255, 0, 0]), ("p3green", [0, 255, 0]),
                                  ("p3blue", [0, 0, 255]), ("white", [255, 255, 255])]
for (i, c) in colours.enumerated() {
    patches.append(Patch(name: c.0, cx: (Double(i) + 0.5) / 4, cy: 0.62, expect: c.1, space: displaySpaceName))
}
// Everyday content: colours authored in sRGB (most of the web and UI). macOS
// converts them into the display's space. `expect` is the value an sRGB
// screenshot shows when the iPad reproduces them faithfully.
let srgbColours: [(String, [Int])] = [("srgbred", [255, 0, 0]), ("srgbgreen", [0, 255, 0]),
                                      ("srgborange", [255, 128, 0]), ("srgbsky", [0, 160, 255])]
for (i, c) in srgbColours.enumerated() {
    patches.append(Patch(name: c.0, cx: (Double(i) + 0.5) / 4, cy: 0.9, expect: c.1, space: CGColorSpace.sRGB as String))
}
let sRGB = CGColorSpace(name: CGColorSpace.sRGB)!
try! JSONEncoder().encode(patches).write(to: URL(fileURLWithPath: args[3]))

final class PatternView: NSView {
    override var isFlipped: Bool { true }
    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        func fill(_ rgb: [Int], _ rect: CGRect, in cs: CGColorSpace = space) {
            let comps = rgb.map { CGFloat($0) / 255 } + [1]
            ctx.setFillColor(CGColor(colorSpace: cs, components: comps)!)
            ctx.fill(rect)
        }
        fill([0, 0, 0], bounds)
        let w = bounds.width, h = bounds.height
        for p in patches {
            let pw = p.name.hasPrefix("grey") ? w / 8 * 0.8 : w / 4 * 0.8
            let ph = h * 0.16
            fill(p.expect, CGRect(x: p.cx * w - pw / 2, y: p.cy * h - ph / 2, width: pw, height: ph),
                 in: p.name.hasPrefix("srgb") ? sRGB : space)
        }
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let window = NSWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false, screen: screen)
window.setFrame(screen.frame, display: true)
window.level = .screenSaver
window.colorSpace = screen.colorSpace
window.contentView = PatternView(frame: NSRect(origin: .zero, size: screen.frame.size))
window.orderFrontRegardless()
DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { exit(0) }
app.run()
