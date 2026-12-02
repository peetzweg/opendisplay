import AppKit
// For each display: physical size, colour space, and where pure Display P3
// red/green land in the display's own space. Inside 0...1 means the display
// can show them (P3); outside means they're clipped (sRGB-like).
for screen in NSScreen.screens {
    let id = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as! CGDirectDisplayID
    let mm = CGDisplayScreenSize(id)
    guard let cs = screen.colorSpace else { continue }
    func land(_ c: NSColor) -> String {
        guard let conv = c.usingColorSpace(cs) else { return "?" }
        return String(format: "(%.3f, %.3f, %.3f)", conv.redComponent, conv.greenComponent, conv.blueComponent)
    }
    let sRGBRed = NSColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
    print("\(screen.localizedName): \(Int(mm.width.rounded()))x\(Int(mm.height.rounded())) mm, space '\(cs.localizedName ?? "?")'")
    print("   P3 red -> \(land(NSColor(displayP3Red: 1, green: 0, blue: 0, alpha: 1)))  P3 green -> \(land(NSColor(displayP3Red: 0, green: 1, blue: 0, alpha: 1)))  sRGB red -> \(land(sRGBRed))")
}
