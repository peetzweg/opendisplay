// Read the iPad screenshot's raw pixel values at the pattern's patches and
// compare them with what was drawn (tools/hz120/colour/README.md).
//
//   swift sample.swift <screenshot.png> <layout.json>
//
// Raw values, no colour conversion: the screenshot holds the iPad panel's
// own values, and the pattern drew Display P3 values on a P3 display, so a
// faithful pipeline returns what was drawn (within compression error).
// Handles a portrait screenshot of a landscape display by trying both
// rotations and keeping the one whose patches match the pattern's layout.
import Foundation
import CoreGraphics
import ImageIO

struct Patch: Codable { let name: String; let cx: Double; let cy: Double; let expect: [Int]; let space: String? }
let args = CommandLine.arguments
guard args.count == 3,
      let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: args[1]) as CFURL, nil),
      let image = CGImageSourceCreateImageAtIndex(src, 0, nil),
      let data = image.dataProvider?.data as Data?,
      let patches = try? JSONDecoder().decode([Patch].self, from: Data(contentsOf: URL(fileURLWithPath: args[2])))
else { print("usage: sample.swift <screenshot.png> <layout.json>"); exit(64) }

let bpp = image.bitsPerPixel / 8, bpr = image.bytesPerRow, bpc = image.bitsPerComponent
let alphaFirst = [.first, .premultipliedFirst, .noneSkipFirst].contains(image.alphaInfo)
let little = image.bitmapInfo.contains(.byteOrder32Little)
func pixel(_ x: Int, _ y: Int) -> [Int] {
    // Median of a 9x9 block, so compression noise and the cursor don't decide.
    var r: [Int] = [], g: [Int] = [], b: [Int] = []
    for dy in -4...4 { for dx in -4...4 {
        let px = min(max(x + dx, 0), image.width - 1), py = min(max(y + dy, 0), image.height - 1)
        let o = py * bpr + px * bpp
        var c: [Int]
        if bpc == 16 {
            c = (0..<(bpp / 2)).map { i in Int(data[o + 2 * i]) | Int(data[o + 2 * i + 1]) << 8 }.map { $0 >> 8 }
        } else {
            c = (0..<bpp).map { Int(data[o + $0]) }
        }
        if little { c.reverse() }                 // BGRA in memory → ARGB
        if alphaFirst || little { c.removeFirst() } // drop alpha in front
        r.append(c[0]); g.append(c[1]); b.append(c[2])
    } }
    func med(_ v: [Int]) -> Int { v.sorted()[v.count / 2] }
    return [med(r), med(g), med(b)]
}

// Candidate mappings from display fraction (cx, cy) to screenshot pixels.
let W = Double(image.width), H = Double(image.height)
let mappings: [(String, (Double, Double) -> (Int, Int))] = [
    ("as is", { (Int($0 * W), Int($1 * H)) }),
    ("rotated cw", { (Int((1 - $1) * W), Int($0 * H)) }),
    ("rotated ccw", { (Int($1 * W), Int((1 - $0) * H)) }),
]
func score(_ m: (Double, Double) -> (Int, Int)) -> Int {
    patches.reduce(0) { acc, p in
        let (x, y) = m(p.cx, p.cy); let v = pixel(x, y)
        return acc + zip(v, p.expect).map { abs($0 - $1) }.reduce(0, +)
    }
}
let best = mappings.min { score($0.1) < score($1.1) }!

// What each patch should read in the screenshot's own colour space: the drawn
// values converted from the patch's space (a generic display space counts as
// sRGB). Out-of-gamut results clamp, as a real conversion would. Greys are
// neutral in every space used here, so they keep their drawn values.
let shotSpace = image.colorSpace ?? CGColorSpace(name: CGColorSpace.sRGB)!
func expected(_ p: Patch) -> [Int] {
    if p.name.hasPrefix("grey") { return p.expect }
    let iccURL = URL(fileURLWithPath: args[2]).deletingLastPathComponent().appendingPathComponent("display.icc")
    let src: CGColorSpace?
    if p.space == "display-icc", let icc = try? Data(contentsOf: iccURL) {
        src = CGColorSpace(iccData: icc as CFData)
    } else {
        let name = (p.space == nil || p.space == "display") ? CGColorSpace.sRGB as String : p.space!
        src = CGColorSpace(name: name as CFString)
    }
    guard let src,
          let c = CGColor(colorSpace: src, components: p.expect.map { CGFloat($0) / 255 } + [1]),
          let conv = c.converted(to: shotSpace, intent: .relativeColorimetric, options: nil),
          let comps = conv.components, comps.count >= 3 else { return p.expect }
    return comps.prefix(3).map { Int((min(max($0, 0), 1) * 255).rounded()) }
}
print("screenshot \(image.width)x\(image.height), \(bpc)-bit, \(image.colorSpace?.name as String? ?? "?"), mapping: \(best.0)")
print(String(format: "%-8@ %-15@ %-15@ %@", "patch" as NSString, "expected" as NSString, "shown" as NSString, "error" as NSString))
var worstGrey = 0, worstColour = 0
for p in patches {
    let (x, y) = best.1(p.cx, p.cy)
    let v = pixel(x, y)
    let want = expected(p)
    let err = zip(v, want).map { abs($0 - $1) }.max()!
    if p.name.hasPrefix("grey") { worstGrey = max(worstGrey, err) } else { worstColour = max(worstColour, err) }
    print(String(format: "%-10@ %-15@ %-15@ %d", p.name as NSString, "\(want)" as NSString, "\(v)" as NSString, err))
}
print("worst grey error \(worstGrey), worst colour error \(worstColour) (8-bit levels)")
