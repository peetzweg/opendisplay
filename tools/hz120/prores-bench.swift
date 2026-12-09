// prores-bench.swift: CPU-only ProRes frame-size bench (see prores-bench.sh).
//
// Renders a busy 2420x1668 desktop-like picture, encodes it with VideoToolbox's
// SOFTWARE ProRes encoder (proxy / lt / 422), and reports frame sizes plus 1:1
// crops to judge text sharpness. It writes the raw frames for the link test.
//
// Hard rule: no hardware video-encoder block may ever be used. Every session is
// created with an explicit software EncoderID and the hardware flag is read back;
// anything but a confirmed `false` aborts before a single frame is encoded.
// (The hardware encoder panicked this Mac three times; see the .sh header.)
//
// `--sustained <seconds>` adds a second mode: it paces 120 frames/s of the app's
// real capture format (8-bit 4:2:0 `420v`, converted on the CPU with vImage; never
// VTPixelTransferSession) into each software ProRes session and reports latency,
// frame size and CPU cost. Same software-only rules, same IOKit proof.

import Foundation
import CoreGraphics
import CoreText
import CoreVideo
import CoreMedia
import VideoToolbox
import ImageIO
import UniformTypeIdentifiers
import IOKit
import Accelerate

// MARK: - Constants

let pxW = 2420, pxH = 1668
let scale: CGFloat = 2                       // draw in points, 2x like a Retina Mac
let ptW = CGFloat(pxW) / scale, ptH = CGFloat(pxH) / scale
let frameCount = 8
let fps = 120.0
let usbCeilingMBps = 190.0

struct Profile {
    let name: String
    let codec: CMVideoCodecType
    let fourCC: String
}
let profiles = [
    Profile(name: "proxy", codec: kCMVideoCodecType_AppleProRes422Proxy, fourCC: "apco"),
    Profile(name: "lt", codec: kCMVideoCodecType_AppleProRes422LT, fourCC: "apcs"),
    Profile(name: "422", codec: kCMVideoCodecType_AppleProRes422, fourCC: "apcn"),
]
let proresCodecs: [CMVideoCodecType] = profiles.map { $0.codec } + [kCMVideoCodecType_AppleProRes422HQ]

func die(_ msg: String) -> Never {
    FileHandle.standardError.write(Data(("prores-bench: " + msg + "\n").utf8))
    exit(1)
}

func fourCCString(_ c: CMVideoCodecType) -> String {
    let b = [UInt8((c >> 24) & 255), UInt8((c >> 16) & 255), UInt8((c >> 8) & 255), UInt8(c & 255)]
    return String(decoding: b, as: UTF8.self)
}

// MARK: - Encoder list

struct EncoderInfo {
    let codec: CMVideoCodecType
    let id: String
    let name: String
    let hardware: Bool?     // nil when the list entry has no such key
}

func proresEncoders() -> [EncoderInfo] {
    var raw: CFArray?
    guard VTCopyVideoEncoderList(nil, &raw) == noErr, let list = raw as? [[String: Any]] else {
        die("VTCopyVideoEncoderList failed")
    }
    var out: [EncoderInfo] = []
    for e in list {
        guard let codec = (e[kVTVideoEncoderList_CodecType as String] as? NSNumber)?.uint32Value,
              proresCodecs.contains(codec) else { continue }
        out.append(EncoderInfo(
            codec: codec,
            id: e[kVTVideoEncoderList_EncoderID as String] as? String ?? "?",
            name: e[kVTVideoEncoderList_DisplayName as String] as? String ?? "?",
            hardware: (e[kVTVideoEncoderList_IsHardwareAccelerated as String] as? NSNumber)?.boolValue))
    }
    return out
}

// MARK: - Arguments

// MARK: - Media-engine connections (the second, OS-level proof of "software")
//
// The software ProRes encoder doesn't implement the
// UsingHardwareAcceleratedVideoEncoder read-back (Apple's header: "assumed
// false by default"), so the bench also asks IOKit directly: a hardware
// encoder opens a user client on the ProRes engine (AppleProResHW) or the
// H.264/HEVC engine (AppleAVE2Driver, the one that faulted on 2026-12-02).
// The client is created by VideoToolbox's encoder service
// (VTEncoderXPCService), not by the encoding app (seen with `--clients` while
// the streaming app encoded), so the check is not "clients of this process"
// but "any client that wasn't there before this bench made its sessions".
// Another app opening one meanwhile also stops the run: the safe direction.
let mediaEngineDrivers = ["AppleProResHW", "AppleAVE2Driver"]

/// Registry entry ID -> "Driver: creator" for every user client on the media
/// engines. nil when IOKit can't be queried.
func mediaEngineClients() -> [UInt64: String]? {
    var found: [UInt64: String] = [:]
    for driver in mediaEngineDrivers {
        var services: io_iterator_t = 0
        guard IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching(driver), &services) == KERN_SUCCESS else { return nil }
        defer { IOObjectRelease(services) }
        var service = IOIteratorNext(services)
        while service != 0 {
            var children: io_iterator_t = 0
            if IORegistryEntryGetChildIterator(service, kIOServicePlane, &children) == KERN_SUCCESS {
                var child = IOIteratorNext(children)
                while child != 0 {
                    var entryID: UInt64 = 0
                    IORegistryEntryGetRegistryEntryID(child, &entryID)
                    let creator = IORegistryEntryCreateCFProperty(child, "IOUserClientCreator" as CFString,
                                                                  kCFAllocatorDefault, 0)?.takeRetainedValue() as? String
                    found[entryID] = "\(driver): \(creator ?? "unknown creator")"
                    IOObjectRelease(child)
                    child = IOIteratorNext(children)
                }
                IOObjectRelease(children)
            }
            IOObjectRelease(service)
            service = IOIteratorNext(services)
        }
    }
    return found
}

/// The media-engine clients that existed before this bench made any session.
var mediaEngineBaseline: [UInt64: String] = [:]

/// Stops the run if any media-engine client appeared since the baseline.
func requireNoMediaEngine(_ when: String) {
    guard let now = mediaEngineClients() else { die("\(when): cannot query IOKit for media-engine clients; refusing to continue") }
    let new = now.filter { mediaEngineBaseline[$0.key] == nil }.map(\.value)
    guard new.isEmpty else { die("\(when): a hardware media-engine connection appeared (\(new.joined(separator: "; "))); stopping") }
}

var framesDir: String?
var outDir: String?
var listOnly = false
var clientsOnly = false
var sustainedSeconds: Double?
do {
    var it = CommandLine.arguments.dropFirst().makeIterator()
    while let a = it.next() {
        switch a {
        case "--list": listOnly = true
        case "--clients": clientsOnly = true
        case "--frames": framesDir = it.next()
        case "--out": outDir = it.next()
        case "--sustained":
            guard let v = it.next(), let secs = Double(v), secs.isFinite, secs > 0 else { die("--sustained needs a positive number of seconds") }
            sustainedSeconds = secs
        default: die("unknown argument \(a)\nusage: prores-bench --list | --clients | --frames DIR --out DIR | --sustained SECONDS --out DIR")
        }
    }
}

if listOnly {
    for e in proresEncoders() {
        let hw = e.hardware.map { String($0) } ?? "unknown"
        print("\(fourCCString(e.codec))  id=\(e.id)  name=\(e.name)  hardwareAccelerated=\(hw)")
    }
    exit(0)
}
if clientsOnly {
    guard let all = mediaEngineClients() else { die("cannot query IOKit") }
    print(all.isEmpty ? "no user clients on \(mediaEngineDrivers.joined(separator: ", "))"
                      : all.sorted { $0.key < $1.key }.map { "\($0.key)  \($0.value)" }.joined(separator: "\n"))
    exit(0)
}
guard let outDir, sustainedSeconds != nil || framesDir != nil else { die("usage: prores-bench --list | --clients | --frames DIR --out DIR | --sustained SECONDS --out DIR") }
let framesPath = framesDir ?? ""   // unused (and never written) in --sustained mode
guard let baseline = mediaEngineClients() else { die("cannot query IOKit for media-engine clients; refusing to run") }
mediaEngineBaseline = baseline
print("media-engine clients before the run: \(baseline.isEmpty ? "none" : baseline.values.sorted().joined(separator: "; "))")

// MARK: - Step 1: software-only encoder sessions (verified BEFORE any frame exists)

struct Session {
    let profile: Profile
    let session: VTCompressionSession
    let info: EncoderInfo
}

func readBool(_ obj: VTSession, _ key: CFString) -> Bool? {
    // An explicit pointer to the optional: `&v` straight into the raw
    // `valueOut` drew a compiler warning, and this read is the safety check.
    var v: CFTypeRef?
    let status = withUnsafeMutablePointer(to: &v) {
        VTSessionCopyProperty(obj, key: key, allocator: nil, valueOut: UnsafeMutableRawPointer($0))
    }
    guard status == noErr, let value = v, CFGetTypeID(value) == CFBooleanGetTypeID() else { return nil }
    return CFBooleanGetValue((value as! CFBoolean))
}

var softwareProof: [String: String] = [:]

func makeSoftwareSession(_ p: Profile, encoders: [EncoderInfo], sourceFormat: OSType = kCVPixelFormatType_32BGRA) -> Session {
    // Never an encoder the list marks hardware accelerated. On this Mac the software
    // entries carry no IsHardwareAccelerated key at all, so "absent" counts as a
    // candidate; the read-back below is what actually proves it is software.
    guard let enc = encoders.first(where: { $0.codec == p.codec && $0.hardware != true && !$0.id.lowercased().contains("hw") }) else {
        die("no software encoder for \(p.name) (\(p.fourCC)) in VTCopyVideoEncoderList; refusing to use hardware. Run --list.")
    }
    let spec: [CFString: Any] = [
        kVTVideoEncoderSpecification_EncoderID: enc.id,
        kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: false,
    ]
    var sess: VTCompressionSession?
    let st = VTCompressionSessionCreate(
        allocator: nil, width: Int32(pxW), height: Int32(pxH), codecType: p.codec,
        encoderSpecification: spec as CFDictionary,
        imageBufferAttributes: [kCVPixelBufferPixelFormatTypeKey: sourceFormat] as CFDictionary,
        compressedDataAllocator: nil, outputCallback: nil, refcon: nil, compressionSessionOut: &sess)
    guard st == noErr, let sess else { die("cannot create software session for \(p.name) (\(enc.id)): OSStatus \(st)") }

    // Some properties only resolve after prepare. Read first; prepare only with
    // the explicit software EncoderID, and only if the first read was inconclusive.
    var hw = readBool(sess, kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder)
    if hw == nil {
        _ = VTSessionSetProperty(sess, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanFalse)
        _ = VTCompressionSessionPrepareToEncodeFrames(sess)
        hw = readBool(sess, kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder)
    }
    if hw == nil {
        // Not implemented by this encoder ("assumed false by default"). Accept
        // it only with the explicit software EncoderID chosen above and no
        // media-engine connection from this process after prepare.
        requireNoMediaEngine("\(p.name) after session prepare")
        softwareProof[p.name] = "read-back unsupported (Apple: assumed false); explicit software EncoderID; no new media-engine connection after prepare, after frame 0 or after the last frame"
    } else {
        softwareProof[p.name] = "UsingHardwareAcceleratedVideoEncoder read back false"
    }
    guard hw != true else {
        VTCompressionSessionInvalidate(sess)
        die("\(p.name): session reports hardware encoder in use; refusing to encode")
    }
    for (k, v) in [(kVTCompressionPropertyKey_RealTime, kCFBooleanFalse),
                   (kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse)] {
        let r = VTSessionSetProperty(sess, key: k, value: v)
        // ProRes is intra-only: the software encoder answers "not supported"
        // (-12900) for frame reordering, which it never does anyway.
        if r != noErr && r != kVTPropertyNotSupportedErr { die("\(p.name): setting \(k) failed: \(r)") }
    }
    return Session(profile: p, session: sess, info: enc)
}

let encoderList = proresEncoders()
// --sustained makes its own sessions (420v source) per run, so none are made here.
let sessions = sustainedSeconds == nil ? profiles.map { makeSoftwareSession($0, encoders: encoderList) } : []
if sustainedSeconds == nil {
    print("Software encoders confirmed for all profiles: " + profiles.map { "\($0.name): \(softwareProof[$0.name] ?? "?")" }.joined(separator: " | "))
}

// MARK: - Step 2: render the picture

func makePixelBuffer(_ format: OSType = kCVPixelFormatType_32BGRA) -> CVPixelBuffer {
    var pb: CVPixelBuffer?
    let attrs: [CFString: Any] = [kCVPixelBufferIOSurfacePropertiesKey: [String: Any]()]
    guard CVPixelBufferCreate(nil, pxW, pxH, format, attrs as CFDictionary, &pb) == kCVReturnSuccess,
          let pb else { die("CVPixelBufferCreate failed") }
    return pb
}

let srgb = CGColorSpace(name: CGColorSpace.sRGB)!
let bitmapInfo = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue

/// Context over a locked pixel buffer, in top-left-origin point coordinates.
func withContext(_ pb: CVPixelBuffer, _ body: (CGContext) -> Void) {
    CVPixelBufferLockBaseAddress(pb, [])
    defer { CVPixelBufferUnlockBaseAddress(pb, []) }
    let ctx = CGContext(data: CVPixelBufferGetBaseAddress(pb), width: pxW, height: pxH,
                        bitsPerComponent: 8, bytesPerRow: CVPixelBufferGetBytesPerRow(pb),
                        space: srgb, bitmapInfo: bitmapInfo)!
    // Flip so y grows downward like screen coordinates; text is then drawn
    // with a flipped text matrix.
    ctx.translateBy(x: 0, y: CGFloat(pxH))
    ctx.scaleBy(x: scale, y: -scale)
    ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
    body(ctx)
}

func rgb(_ r: Int, _ g: Int, _ b: Int, _ a: CGFloat = 1) -> CGColor {
    CGColor(colorSpace: srgb, components: [CGFloat(r) / 255, CGFloat(g) / 255, CGFloat(b) / 255, a])!
}

func font(_ name: String, _ size: CGFloat) -> CTFont { CTFontCreateWithName(name as CFString, size, nil) }

func drawLine(_ ctx: CGContext, _ s: String, _ f: CTFont, _ color: CGColor, x: CGFloat, baseline: CGFloat) {
    let attrs: [NSAttributedString.Key: Any] = [
        NSAttributedString.Key(kCTFontAttributeName as String): f,
        NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
    ]
    let line = CTLineCreateWithAttributedString(NSAttributedString(string: s, attributes: attrs))
    ctx.textPosition = CGPoint(x: x, y: baseline)
    CTLineDraw(line, ctx)
}

/// Greedy word wrap using CoreText widths; returns the y after the last line.
@discardableResult
func drawParagraph(_ ctx: CGContext, _ text: String, _ f: CTFont, _ color: CGColor,
                   x: CGFloat, y: CGFloat, width: CGFloat, leading: CGFloat) -> CGFloat {
    func w(_ s: String) -> CGFloat {
        let l = CTLineCreateWithAttributedString(NSAttributedString(
            string: s, attributes: [NSAttributedString.Key(kCTFontAttributeName as String): f]))
        return CGFloat(CTLineGetTypographicBounds(l, nil, nil, nil))
    }
    var cur = "", yy = y
    for word in text.split(separator: " ") {
        let trial = cur.isEmpty ? String(word) : cur + " " + word
        if w(trial) > width && !cur.isEmpty {
            drawLine(ctx, cur, f, color, x: x, baseline: yy)
            yy += leading
            cur = String(word)
        } else { cur = trial }
    }
    if !cur.isEmpty { drawLine(ctx, cur, f, color, x: x, baseline: yy); yy += leading }
    return yy
}

let paragraphs = [
    "The display link carries one frame every 8.3 milliseconds, so every byte that leaves the encoder has to fit inside that budget. Text is the hard case: thin strokes, hard edges and small sizes make any lossy codec visible long before photographs do.",
    "A desktop is mostly flat colour with sharp transitions. Windows, menus and sidebars repeat the same rectangles frame after frame, and only the pointer and whatever the user is drawing actually change from one frame to the next.",
    "Intra-only codecs such as ProRes spend the same effort on every frame regardless of motion, which makes their size predictable. That predictability is useful for a fixed-rate cable, as long as the mean and the worst case both stay under the ceiling.",
    "Reading speed on a tablet depends on contrast and hinting more than on resolution. At two times scale a thirteen point body face is twenty six pixels tall, and the counters of small letters are only a few pixels wide.",
    "Measure first, then decide. The numbers below describe a synthetic page, so treat them as an estimate: real windows with photographs, video and gradients will be larger than this page and plain terminals will be smaller.",
]

let codeLines = [
    "func encode(_ frame: Frame) throws -> Data {",
    "    let t0 = DispatchTime.now().uptimeNanoseconds",
    "    var out = Data(capacity: frame.byteCount / 4)",
    "    for plane in frame.planes where plane.isVisible {",
    "        try session.submit(plane, at: frame.pts)",
    "        out.append(session.drain())",
    "    }",
    "    stats.record(bytes: out.count, ns: now() - t0)",
    "    return out   // 0.35 MB expected",
    "}",
    "",
    "let budget = 190.0 / 120.0   // MB per frame",
    "assert(mean < budget, \"over the USB ceiling\")",
    "// TODO: compare proxy, lt and 422 at 120 fps",
]

// Layout in points (top-left origin). Crops are derived from these so they hit the right content.
let titleH: CGFloat = 28, toolH: CGFloat = 36, sideW: CGFloat = 220
let docX: CGFloat = sideW + 24, colW: CGFloat = 470
let rightX: CGFloat = 740, rightW: CGFloat = 450
let photoRect = CGRect(x: rightX, y: 100, width: rightW, height: 300)
let codeRect = CGRect(x: rightX, y: 430, width: rightW, height: 330)

func renderBase(_ ctx: CGContext) {
    // Window background and document area
    ctx.setFillColor(rgb(255, 255, 255)); ctx.fill(CGRect(x: 0, y: 0, width: ptW, height: ptH))

    // Title bar
    let tg = CGGradient(colorsSpace: srgb, colors: [rgb(236, 236, 238), rgb(222, 222, 226)] as CFArray, locations: [0, 1])!
    ctx.saveGState(); ctx.clip(to: CGRect(x: 0, y: 0, width: ptW, height: titleH))
    ctx.drawLinearGradient(tg, start: .zero, end: CGPoint(x: 0, y: titleH), options: []); ctx.restoreGState()
    for (i, c) in [rgb(255, 95, 87), rgb(254, 188, 46), rgb(40, 200, 64)].enumerated() {
        ctx.setFillColor(c); ctx.fillEllipse(in: CGRect(x: 12 + CGFloat(i) * 20, y: 8, width: 12, height: 12))
    }
    drawLine(ctx, "Quarterly notes  -  Edited today", font("HelveticaNeue-Medium", 13), rgb(60, 60, 64), x: ptW / 2 - 100, baseline: 19)

    // Toolbar
    ctx.setFillColor(rgb(246, 246, 248)); ctx.fill(CGRect(x: 0, y: titleH, width: ptW, height: toolH))
    ctx.setFillColor(rgb(210, 210, 214)); ctx.fill(CGRect(x: 0, y: titleH + toolH - 1, width: ptW, height: 1))
    for i in 0..<9 {
        let r = CGRect(x: 14 + CGFloat(i) * 44, y: titleH + 6, width: 34, height: 24)
        ctx.setFillColor(rgb(228, 228, 232)); ctx.addPath(CGPath(roundedRect: r, cornerWidth: 5, cornerHeight: 5, transform: nil)); ctx.fillPath()
        ctx.setStrokeColor(rgb(90, 90, 100)); ctx.setLineWidth(1.4)
        ctx.move(to: CGPoint(x: r.minX + 9, y: r.midY + 4)); ctx.addLine(to: CGPoint(x: r.midX, y: r.midY - 5)); ctx.addLine(to: CGPoint(x: r.maxX - 9, y: r.midY + 4)); ctx.strokePath()
    }
    ctx.setFillColor(rgb(235, 235, 238)); ctx.addPath(CGPath(roundedRect: CGRect(x: ptW - 250, y: titleH + 6, width: 236, height: 24), cornerWidth: 6, cornerHeight: 6, transform: nil)); ctx.fillPath()
    drawLine(ctx, "Search", font("HelveticaNeue", 12), rgb(130, 130, 136), x: ptW - 236, baseline: titleH + 22)

    // Sidebar with list rows and small coloured icons
    let top = titleH + toolH
    ctx.setFillColor(rgb(238, 238, 241)); ctx.fill(CGRect(x: 0, y: top, width: sideW, height: ptH - top))
    ctx.setFillColor(rgb(214, 214, 218)); ctx.fill(CGRect(x: sideW - 1, y: top, width: 1, height: ptH - top))
    let names = ["Inbox", "Today", "Projects", "Drafts", "Sent", "Archive", "Reading list", "Meeting notes", "Sketches", "Receipts",
                 "Travel", "Budget 2027", "Recipes", "Shared with me", "Recently deleted", "Tags", "Design", "Research", "Reports", "Ideas",
                 "Waiting for", "Someday", "Reference", "Templates", "Scratch"]
    let icons = [rgb(0, 122, 255), rgb(255, 149, 0), rgb(52, 199, 89), rgb(175, 82, 222), rgb(255, 59, 48), rgb(90, 200, 250)]
    for (i, n) in names.enumerated() {
        let y = top + 14 + CGFloat(i) * 29
        if i == 2 { ctx.setFillColor(rgb(205, 218, 245)); ctx.addPath(CGPath(roundedRect: CGRect(x: 8, y: y - 4, width: sideW - 16, height: 26), cornerWidth: 6, cornerHeight: 6, transform: nil)); ctx.fillPath() }
        ctx.setFillColor(icons[i % icons.count]); ctx.addPath(CGPath(roundedRect: CGRect(x: 16, y: y, width: 16, height: 16), cornerWidth: 4, cornerHeight: 4, transform: nil)); ctx.fillPath()
        drawLine(ctx, n, font("HelveticaNeue", 13), rgb(30, 30, 34), x: 42, baseline: y + 13)
        drawLine(ctx, String(12 + (i * 7) % 90), font("HelveticaNeue", 11), rgb(130, 130, 138), x: sideW - 34, baseline: y + 13)
    }

    // Left document column: heading, then paragraphs at 13 / 14 / 13 / 16 pt
    let ink = rgb(0, 0, 0)
    drawLine(ctx, "Notes on frame budgets", font("HelveticaNeue-Bold", 22), ink, x: docX, baseline: 124)
    var y: CGFloat = 148
    let sizes: [CGFloat] = [13, 14, 13, 16, 13]
    for (i, p) in paragraphs.enumerated() {
        if i == 3 { drawLine(ctx, "What the numbers mean", font("HelveticaNeue-Bold", 17), ink, x: docX, baseline: y + 4); y += 26 }
        y = drawParagraph(ctx, p, font("HelveticaNeue", sizes[i]), ink, x: docX, y: y, width: colW, leading: sizes[i] * 1.4) + 10
    }
    drawLine(ctx, "Sketch area", font("HelveticaNeue-Bold", 13), ink, x: docX, baseline: 610)
    ctx.setStrokeColor(rgb(200, 200, 205)); ctx.setLineWidth(1)
    ctx.stroke(CGRect(x: docX, y: 620, width: colW, height: 190))

    // Right column heading
    drawLine(ctx, "Figure 1: sample photo", font("HelveticaNeue-Bold", 15), ink, x: rightX, baseline: 92)

    // Photo-like region: smooth gradients and soft shapes only
    ctx.saveGState(); ctx.clip(to: photoRect)
    let sky = CGGradient(colorsSpace: srgb, colors: [rgb(38, 92, 170), rgb(120, 170, 220), rgb(246, 196, 150), rgb(250, 150, 110)] as CFArray, locations: [0, 0.45, 0.8, 1])!
    ctx.drawLinearGradient(sky, start: CGPoint(x: 0, y: photoRect.minY), end: CGPoint(x: 0, y: photoRect.maxY), options: [])
    func blob(_ cx: CGFloat, _ cy: CGFloat, _ r: CGFloat, _ c: (Int, Int, Int), _ a: CGFloat) {
        let g = CGGradient(colorsSpace: srgb, colors: [rgb(c.0, c.1, c.2, a), rgb(c.0, c.1, c.2, 0)] as CFArray, locations: [0, 1])!
        ctx.drawRadialGradient(g, startCenter: CGPoint(x: cx, y: cy), startRadius: 0, endCenter: CGPoint(x: cx, y: cy), endRadius: r, options: [])
    }
    blob(rightX + 330, photoRect.minY + 150, 110, (255, 238, 190), 0.95)   // sun glow
    blob(rightX + 120, photoRect.minY + 70, 90, (255, 255, 255), 0.55)     // clouds
    blob(rightX + 210, photoRect.minY + 95, 120, (255, 255, 255), 0.4)
    blob(rightX + 60, photoRect.minY + 210, 180, (30, 60, 110), 0.5)
    // Soft hills
    for (k, c) in [(rgb(70, 110, 90), CGFloat(0)), (rgb(40, 80, 70), CGFloat(1))].enumerated() {
        let base = photoRect.maxY - 70 + CGFloat(k) * 34
        ctx.setFillColor(c.0)
        ctx.move(to: CGPoint(x: photoRect.minX, y: photoRect.maxY))
        ctx.addLine(to: CGPoint(x: photoRect.minX, y: base))
        ctx.addCurve(to: CGPoint(x: photoRect.maxX, y: base - 10 + c.1 * 20),
                     control1: CGPoint(x: photoRect.minX + 140, y: base - 80 + c.1 * 30),
                     control2: CGPoint(x: photoRect.minX + 300, y: base + 40 - c.1 * 30))
        ctx.addLine(to: CGPoint(x: photoRect.maxX, y: photoRect.maxY)); ctx.closePath(); ctx.fillPath()
    }
    ctx.restoreGState()

    // Code block (monospaced) on a light grey panel
    ctx.setFillColor(rgb(245, 245, 247)); ctx.fill(codeRect)
    ctx.setStrokeColor(rgb(215, 215, 220)); ctx.stroke(codeRect)
    let mono = font("Menlo-Regular", 12)
    let kw = Set(["func", "let", "var", "for", "where", "try", "return", "assert"])
    for (i, l) in codeLines.enumerated() {
        let baseline = codeRect.minY + 22 + CGFloat(i) * 17
        var color = rgb(20, 20, 24)
        if l.trimmingCharacters(in: .whitespaces).hasPrefix("//") { color = rgb(0, 128, 0) }
        else if let first = l.split(separator: " ").first, kw.contains(String(first)) { color = rgb(160, 30, 140) }
        drawLine(ctx, l, mono, color, x: codeRect.minX + 12, baseline: baseline)
    }
}

/// Per-frame difference: a short black pen stroke and a cursor, in the sketch area.
func renderOverlay(_ ctx: CGContext, frame i: Int) {
    let ox = docX + 20 + CGFloat(i) * 48, oy = 660 + CGFloat((i * 37) % 90)
    ctx.setStrokeColor(rgb(0, 0, 0)); ctx.setLineWidth(2.2); ctx.setLineCap(.round); ctx.setLineJoin(.round)
    ctx.move(to: CGPoint(x: ox, y: oy))
    ctx.addCurve(to: CGPoint(x: ox + 38, y: oy + 10), control1: CGPoint(x: ox + 10, y: oy - 18), control2: CGPoint(x: ox + 26, y: oy + 24))
    ctx.strokePath()
    // Cursor arrow, offset from the stroke so frames also differ in a second spot
    let cx = docX + 40 + CGFloat((i * 53) % 400), cy = 700 + CGFloat((i * 29) % 80)
    ctx.beginPath()
    ctx.move(to: CGPoint(x: cx, y: cy)); ctx.addLine(to: CGPoint(x: cx, y: cy + 17)); ctx.addLine(to: CGPoint(x: cx + 4.5, y: cy + 13))
    ctx.addLine(to: CGPoint(x: cx + 8, y: cy + 20)); ctx.addLine(to: CGPoint(x: cx + 10.5, y: cy + 19)); ctx.addLine(to: CGPoint(x: cx + 7, y: cy + 12))
    ctx.addLine(to: CGPoint(x: cx + 12, y: cy + 12)); ctx.closePath()
    ctx.setFillColor(rgb(0, 0, 0)); ctx.setStrokeColor(rgb(255, 255, 255)); ctx.setLineWidth(1.2)
    ctx.drawPath(using: .fillStroke)
}

func copyPixels(_ src: CVPixelBuffer, to dst: CVPixelBuffer) {
    CVPixelBufferLockBaseAddress(src, .readOnly); CVPixelBufferLockBaseAddress(dst, [])
    defer { CVPixelBufferUnlockBaseAddress(src, .readOnly); CVPixelBufferUnlockBaseAddress(dst, []) }
    let sb = CVPixelBufferGetBytesPerRow(src), db = CVPixelBufferGetBytesPerRow(dst)
    let sp = CVPixelBufferGetBaseAddress(src)!, dp = CVPixelBufferGetBaseAddress(dst)!
    for row in 0..<pxH { memcpy(dp + row * db, sp + row * sb, min(sb, db)) }
}

/// Frames above this size are flagged "OVER 1.2 MB" in every report line.
let overLimitBytes = 1_200_000
func overFlag(_ bytes: Int) -> String { bytes > overLimitBytes ? " OVER 1.2 MB" : "" }

/// The most detailed realistic desktop: maximum STRUCTURED detail, fully
/// deterministic (no random numbers, no noise, no dithering). A smooth
/// multi-colour gradient fills the frame; over it go ~2500 small coloured UI
/// elements, a 1-px grid, and dense 9-11 pt text in several colours.
let detailedWords: [String] = (paragraphs + codeLines).joined(separator: " ").split(separator: " ").map(String.init)

func renderDetailed(_ ctx: CGContext) {
    // 1. Full-frame smooth gradient through seven colours.
    let stops = [rgb(24, 60, 140), rgb(40, 150, 200), rgb(70, 190, 120), rgb(240, 210, 90),
                 rgb(235, 120, 70), rgb(190, 60, 140), rgb(90, 60, 170)]
    let locs = (0..<stops.count).map { CGFloat($0) / CGFloat(stops.count - 1) }
    let grad = CGGradient(colorsSpace: srgb, colors: stops as CFArray, locations: locs)!
    ctx.drawLinearGradient(grad, start: .zero, end: CGPoint(x: ptW, y: ptH), options: [])

    // 2. Many small coloured UI elements, one or two per 20 pt cell.
    let palette = [rgb(0, 122, 255), rgb(255, 149, 0), rgb(52, 199, 89), rgb(175, 82, 222),
                   rgb(255, 59, 48), rgb(90, 200, 250), rgb(255, 204, 0), rgb(255, 255, 255), rgb(30, 30, 34)]
    let cell: CGFloat = 20
    let cols = Int(ptW / cell), rows = Int(ptH / cell)
    for r in 0..<rows {
        for c in 0..<cols {
            let x = CGFloat(c) * cell, y = CGFloat(r) * cell
            let k = r * 7 + c * 3
            if (r + c) % 3 != 0 {
                ctx.setFillColor(palette[k % palette.count])
                ctx.addPath(CGPath(roundedRect: CGRect(x: x + 3, y: y + 3, width: 9, height: 5), cornerWidth: 1.5, cornerHeight: 1.5, transform: nil))
                ctx.fillPath()
            }
            if (r + 2 * c) % 2 == 0 {
                ctx.setFillColor(palette[(k + 4) % palette.count])
                ctx.fillEllipse(in: CGRect(x: x + 13, y: y + 12, width: 4, height: 4))
            }
        }
    }

    // 3. Thin 1-px grid (0.5 pt at 2x), offset a quarter point so it covers exactly one pixel row/column.
    ctx.setStrokeColor(rgb(255, 255, 255, 0.35)); ctx.setLineWidth(0.5)
    for c in 0...cols { ctx.move(to: CGPoint(x: CGFloat(c) * cell + 0.25, y: 0)); ctx.addLine(to: CGPoint(x: CGFloat(c) * cell + 0.25, y: ptH)) }
    for r in 0...rows { ctx.move(to: CGPoint(x: 0, y: CGFloat(r) * cell + 0.25)); ctx.addLine(to: CGPoint(x: ptW, y: CGFloat(r) * cell + 0.25)) }
    ctx.strokePath()

    // 4. Dense text: four columns, 9/10/11 pt cycling per line, several colours.
    let sizes: [CGFloat] = [9, 10, 11]
    let faces = sizes.map { font("HelveticaNeue", $0) }
    let monos = sizes.map { font("Menlo-Regular", $0) }
    let inks = [rgb(255, 255, 255), rgb(0, 0, 0), rgb(255, 240, 120), rgb(10, 20, 60), rgb(200, 255, 220), rgb(60, 0, 40)]
    func width(_ s: String, _ f: CTFont) -> CGFloat {
        let l = CTLineCreateWithAttributedString(NSAttributedString(
            string: s, attributes: [NSAttributedString.Key(kCTFontAttributeName as String): f]))
        return CGFloat(CTLineGetTypographicBounds(l, nil, nil, nil))
    }
    let gutter: CGFloat = 8, colCount = 4
    let colWidth = (ptW - gutter * CGFloat(colCount - 1) - 8) / CGFloat(colCount)
    let leading: CGFloat = 12.2
    let lineCount = Int((ptH - 18) / leading)
    var n = 0
    for col in 0..<colCount {
        for row in 0..<lineCount {
            let f = (n % 5 == 4 ? monos : faces)[row % 3]
            var line = "", w = (n * 11) % detailedWords.count
            while true {
                let trial = line.isEmpty ? detailedWords[w] : line + " " + detailedWords[w]
                if width(trial, f) > colWidth && !line.isEmpty { break }
                line = trial; w = (w + 1) % detailedWords.count
            }
            drawLine(ctx, line, f, inks[(n / 3) % inks.count],
                     x: 4 + CGFloat(col) * (colWidth + gutter), baseline: 14 + CGFloat(row) * leading)
            n += 1
        }
    }
}

let basePB = makePixelBuffer()
withContext(basePB) { renderBase($0) }
let sourceFrames: [CVPixelBuffer] = (0..<frameCount).map { i in
    let pb = makePixelBuffer()
    copyPixels(basePB, to: pb)
    withContext(pb) { renderOverlay($0, frame: i) }
    return pb
}
let detailedPB = makePixelBuffer()
withContext(detailedPB) { renderDetailed($0) }
let detailedFrames: [CVPixelBuffer] = (0..<frameCount).map { i in
    let pb = makePixelBuffer()
    copyPixels(detailedPB, to: pb)
    withContext(pb) { renderOverlay($0, frame: i) }
    return pb
}

// MARK: - Sustained mode (--sustained <seconds>)

let sustainedTolerance = 0.97          // achieved fps / 120 needed for "keeps up"
let maxInFlight = 4
let yuvFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange   // 420v, the app's capture format

/// A calm page: white, title bar, a heading and a few lines of text. Same pen
/// stroke / cursor overlay as the busy picture, no noise.
func renderPlain(_ ctx: CGContext) {
    ctx.setFillColor(rgb(255, 255, 255)); ctx.fill(CGRect(x: 0, y: 0, width: ptW, height: ptH))
    let tg = CGGradient(colorsSpace: srgb, colors: [rgb(236, 236, 238), rgb(222, 222, 226)] as CFArray, locations: [0, 1])!
    ctx.saveGState(); ctx.clip(to: CGRect(x: 0, y: 0, width: ptW, height: titleH))
    ctx.drawLinearGradient(tg, start: .zero, end: CGPoint(x: 0, y: titleH), options: []); ctx.restoreGState()
    for (i, c) in [rgb(255, 95, 87), rgb(254, 188, 46), rgb(40, 200, 64)].enumerated() {
        ctx.setFillColor(c); ctx.fillEllipse(in: CGRect(x: 12 + CGFloat(i) * 20, y: 8, width: 12, height: 12))
    }
    drawLine(ctx, "Untitled  -  Edited today", font("HelveticaNeue-Medium", 13), rgb(60, 60, 64), x: ptW / 2 - 100, baseline: 19)
    let ink = rgb(0, 0, 0)
    drawLine(ctx, "Meeting notes", font("HelveticaNeue-Bold", 22), ink, x: docX, baseline: 124)
    var y: CGFloat = 156
    for l in ["Agenda for the week: review the frame budget numbers.",
              "Decide which profile to ship once the sustained test is done.",
              "Follow up on cursor latency over the cable.",
              "Next sync on Thursday."] {
        drawLine(ctx, l, font("HelveticaNeue", 14), ink, x: docX, baseline: y); y += 22
    }
    drawLine(ctx, "Sketch area", font("HelveticaNeue-Bold", 13), ink, x: docX, baseline: 610)
    ctx.setStrokeColor(rgb(200, 200, 205)); ctx.setLineWidth(1)
    ctx.stroke(CGRect(x: docX, y: 620, width: colW, height: 190))
}

/// BT.709 video-range BGRA -> 420v, on the CPU with vImage (never
/// VTPixelTransferSession, which may use the hardware scaler).
let bgraToYuvInfo: vImage_ARGBToYpCbCr = {
    var info = vImage_ARGBToYpCbCr()
    var range = vImage_YpCbCrPixelRange(Yp_bias: 16, CbCr_bias: 128, YpRangeMax: 235, CbCrRangeMax: 240,
                                        YpMax: 235, YpMin: 16, CbCrMax: 240, CbCrMin: 16)
    let e = vImageConvert_ARGBToYpCbCr_GenerateConversion(kvImage_ARGBToYpCbCrMatrix_ITU_R_709_2, &range, &info,
                                                          kvImageARGB8888, kvImage420Yp8_CbCr8, vImage_Flags(kvImageNoFlags))
    if e != kvImageNoError { die("vImage conversion setup failed: \(e)") }
    return info
}()

func convertTo420v(_ src: CVPixelBuffer) -> CVPixelBuffer {
    let dst = makePixelBuffer(yuvFormat)
    guard CVPixelBufferGetPlaneCount(dst) == 2 else { die("420v buffer does not have 2 planes") }
    CVPixelBufferLockBaseAddress(src, .readOnly); CVPixelBufferLockBaseAddress(dst, [])
    defer { CVPixelBufferUnlockBaseAddress(src, .readOnly); CVPixelBufferUnlockBaseAddress(dst, []) }
    var s = vImage_Buffer(data: CVPixelBufferGetBaseAddress(src), height: vImagePixelCount(pxH),
                          width: vImagePixelCount(pxW), rowBytes: CVPixelBufferGetBytesPerRow(src))
    var yp = vImage_Buffer(data: CVPixelBufferGetBaseAddressOfPlane(dst, 0), height: vImagePixelCount(CVPixelBufferGetHeightOfPlane(dst, 0)),
                           width: vImagePixelCount(CVPixelBufferGetWidthOfPlane(dst, 0)), rowBytes: CVPixelBufferGetBytesPerRowOfPlane(dst, 0))
    var cbcr = vImage_Buffer(data: CVPixelBufferGetBaseAddressOfPlane(dst, 1), height: vImagePixelCount(CVPixelBufferGetHeightOfPlane(dst, 1)),
                             width: vImagePixelCount(CVPixelBufferGetWidthOfPlane(dst, 1)), rowBytes: CVPixelBufferGetBytesPerRowOfPlane(dst, 1))
    // Memory order of the source is B,G,R,A; vImage wants A,R,G,B.
    let permute: [UInt8] = [3, 2, 1, 0]
    var info = bgraToYuvInfo
    let e = vImageConvert_ARGB8888To420Yp8_CbCr8(&s, &yp, &cbcr, &info, permute, vImage_Flags(kvImageNoFlags))
    guard e == kvImageNoError else { die("vImage BGRA -> 420v failed: \(e)") }
    CVBufferSetAttachment(dst, kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_709_2, .shouldPropagate)
    CVBufferSetAttachment(dst, kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_709_2, .shouldPropagate)
    CVBufferSetAttachment(dst, kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_ITU_R_709_2, .shouldPropagate)
    return dst
}

// CPU time. proc_pid_rusage reports mach ticks (24 MHz on Apple Silicon), so the
// value is scaled with mach_timebase_info; the report prints a unit check
// (proc_pid_rusage vs getrusage on this very process, expected ~1.00).
let machTimebase: mach_timebase_info_data_t = { var t = mach_timebase_info_data_t(); mach_timebase_info(&t); return t }()

func procCPUns(_ pid: pid_t) -> UInt64? {
    var ri = rusage_info_v2()
    let r = withUnsafeMutablePointer(to: &ri) {
        $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V2, $0) }
    }
    guard r == 0 else { return nil }
    return (ri.ri_user_time &+ ri.ri_system_time) &* UInt64(machTimebase.numer) / UInt64(machTimebase.denom)
}

func selfCPUns() -> UInt64 {
    var u = rusage()
    getrusage(RUSAGE_SELF, &u)
    func ns(_ t: timeval) -> UInt64 { UInt64(t.tv_sec) * 1_000_000_000 + UInt64(t.tv_usec) * 1000 }
    return ns(u.ru_utime) + ns(u.ru_stime)
}

/// CPU ns per live VTEncoderXPCService process. proc_name truncates long names,
/// so match the prefix.
func xpcCPUns() -> [pid_t: UInt64] {
    let n = proc_listallpids(nil, 0)
    guard n > 0 else { return [:] }
    var pids = [pid_t](repeating: 0, count: Int(n) + 64)
    let got = proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.size))
    var out: [pid_t: UInt64] = [:]
    for pid in pids.prefix(max(0, Int(got))) where pid > 0 {
        var name = [CChar](repeating: 0, count: 256)
        guard proc_name(pid, &name, UInt32(name.count)) > 0, String(cString: name).hasPrefix("VTEncoderXPCServ") else { continue }
        if let t = procCPUns(pid) { out[pid] = t }
    }
    return out
}

final class RunStats {
    let lock = NSLock()
    var inFlight = 0, encoded = 0, failed = 0
    var latencyMs: [Double] = [], sizes: [Int] = []
}

struct SustainedResult {
    let picture: String, profile: Profile, info: EncoderInfo
    var submitted = 0, encoded = 0, skipped = 0, failed = 0
    var wall = 0.0, fps = 0.0
    var p50 = 0.0, p95 = 0.0, maxMs = 0.0
    var meanKB = 0.0, maxKB = 0.0, mbps = 0.0
    var maxBytes = 0, overCount = 0
    var selfCores = 0.0, xpcCores = 0.0
    var keepsUp = false
}

func percentile(_ sorted: [Double], _ q: Double) -> Double {
    guard !sorted.isEmpty else { return 0 }
    return sorted[min(sorted.count - 1, max(0, Int((q * Double(sorted.count)).rounded(.up)) - 1))]
}

func machTicks(ns: UInt64) -> UInt64 { ns * UInt64(machTimebase.denom) / UInt64(machTimebase.numer) }

func runSustainedOne(picture: String, frames: [CVPixelBuffer], profile: Profile, encoders: [EncoderInfo], seconds: Double) -> SustainedResult {
    let s = makeSoftwareSession(profile, encoders: encoders, sourceFormat: yuvFormat)
    var r = SustainedResult(picture: picture, profile: profile, info: s.info)
    let label = "\(picture)/\(profile.name)"
    let stats = RunStats()
    let ticks = Int((seconds * fps).rounded())
    let periodNs = 1e9 / fps

    let cpuSelf0 = selfCPUns(), xpc0 = xpcCPUns()
    let wall0 = DispatchTime.now().uptimeNanoseconds
    let start = mach_absolute_time()
    var lastCheck = wall0
    var checkedFirst = false

    for tick in 0..<ticks {
        mach_wait_until(start + machTicks(ns: UInt64(Double(tick) * periodNs)))
        stats.lock.lock()
        let pending = stats.inFlight, haveOutput = stats.encoded > 0
        stats.lock.unlock()
        if haveOutput && !checkedFirst { requireNoMediaEngine("\(label) after first output"); checkedFirst = true }
        let nowNs = DispatchTime.now().uptimeNanoseconds
        if nowNs - lastCheck >= 1_000_000_000 { requireNoMediaEngine("\(label) during run"); lastCheck = nowNs }
        if pending >= maxInFlight { r.skipped += 1; continue }

        stats.lock.lock(); stats.inFlight += 1; stats.lock.unlock()
        let t0 = nowMs()
        let st = VTCompressionSessionEncodeFrame(
            s.session, imageBuffer: frames[r.submitted % frameCount],
            presentationTimeStamp: CMTime(value: CMTimeValue(r.submitted), timescale: 120),
            duration: CMTime(value: 1, timescale: 120), frameProperties: nil, infoFlagsOut: nil,
            outputHandler: { status, _, sb in
                let dt = nowMs() - t0
                var len = 0
                if status == noErr, let sb, let block = CMSampleBufferGetDataBuffer(sb) { len = CMBlockBufferGetDataLength(block) }
                stats.lock.lock()
                stats.inFlight -= 1
                if len > 0 { stats.encoded += 1; stats.latencyMs.append(dt); stats.sizes.append(len) } else { stats.failed += 1 }
                stats.lock.unlock()
            })
        guard st == noErr else { die("\(label) frame \(r.submitted): encode failed \(st) (does the software encoder take 420v directly?)") }
        r.submitted += 1
    }
    // One drain at the end (never per frame); in-flight work is capped at 4 frames.
    _ = VTCompressionSessionCompleteFrames(s.session, untilPresentationTimeStamp: .invalid)
    let wallNs = DispatchTime.now().uptimeNanoseconds - wall0
    let cpuSelf = selfCPUns() - cpuSelf0, xpc1 = xpcCPUns()
    requireNoMediaEngine("\(label) at the end")
    VTCompressionSessionInvalidate(s.session)

    var xpcNs: UInt64 = 0
    for (pid, t) in xpc1 { xpcNs += t &- min(t, xpc0[pid] ?? 0) }   // a pid born during the run counts in full
    stats.lock.lock(); defer { stats.lock.unlock() }
    r.encoded = stats.encoded; r.failed = stats.failed
    r.wall = Double(wallNs) / 1e9
    r.fps = Double(r.encoded) / r.wall
    let lat = stats.latencyMs.sorted()
    r.p50 = percentile(lat, 0.50); r.p95 = percentile(lat, 0.95); r.maxMs = lat.last ?? 0
    let kb = stats.sizes.map { Double($0) / 1000 }
    r.meanKB = kb.isEmpty ? 0 : kb.reduce(0, +) / Double(kb.count); r.maxKB = kb.max() ?? 0
    r.mbps = r.meanKB * r.fps / 1000
    r.maxBytes = stats.sizes.max() ?? 0
    r.overCount = stats.sizes.filter { $0 > overLimitBytes }.count
    r.selfCores = Double(cpuSelf) / 1e9 / r.wall
    r.xpcCores = Double(xpcNs) / 1e9 / r.wall
    r.keepsUp = r.skipped == 0 && r.failed == 0 && r.encoded == r.submitted && r.fps >= sustainedTolerance * fps
    return r
}

func runSustained(seconds: Double, out: String, busyBGRA: [CVPixelBuffer], detailedBGRA: [CVPixelBuffer], encoders: [EncoderInfo]) -> Never {
    try? FileManager.default.createDirectory(atPath: out, withIntermediateDirectories: true)

    // Pre-convert once so the CPU numbers are the encoder's, not the test's conversion.
    let busy = busyBGRA.map(convertTo420v)
    let plainBase = makePixelBuffer(), scratch = makePixelBuffer()
    withContext(plainBase) { renderPlain($0) }
    let plain: [CVPixelBuffer] = (0..<frameCount).map { i in
        copyPixels(plainBase, to: scratch)
        withContext(scratch) { renderOverlay($0, frame: i) }
        return convertTo420v(scratch)
    }

    let detailed = detailedBGRA.map(convertTo420v)

    let selfPid = getpid()
    let selfTicksNs0 = procCPUns(selfPid) ?? 0, selfRu0 = selfCPUns()
    var results: [SustainedResult] = []
    for (picture, frames) in [("busy", busy), ("plain", plain), ("detailed", detailed)] {
        for p in profiles {
            let r = runSustainedOne(picture: picture, frames: frames, profile: p, encoders: encoders, seconds: seconds)
            results.append(r)
            print("done \(picture)/\(p.name): \(r.encoded)/\(r.submitted) encoded, \(r.skipped) skipped")
        }
    }
    let ruDelta = Double(selfCPUns() - selfRu0)
    let unitCheck = ruDelta > 0 ? Double((procCPUns(selfPid) ?? 0) &- selfTicksNs0) / ruDelta : 0

    func f(_ v: Double, _ d: Int = 1) -> String { String(format: "%.\(d)f", v) }
    var rep = "ProRes SUSTAINED bench, \(pxW)x\(pxH), 420v source (vImage BT.709 video range), paced at \(Int(fps))/s for \(f(seconds, 1)) s per run, software encoder only\n"
    rep += "Max \(maxInFlight) frames in flight; a tick with 4 pending is skipped. Latency = submit -> output handler. Sizes in decimal units (1 KB = 1000 B).\n"
    rep += "Cores = CPU seconds / wall seconds. bench = this process; xpc = all VTEncoderXPCService processes.\n"
    rep += "Software proof: " + profiles.map { "\($0.name): \(softwareProof[$0.name] ?? "?")" }.joined(separator: " | ") + "\n"
    rep += "CPU unit check, proc_pid_rusage(self) / getrusage(self): \(f(unitCheck, 2)) (expect ~1.00)\n\n"
    for r in results {
        rep += "== \(r.picture) / \(r.profile.name) (\(r.profile.fourCC)) ==\n"
        rep += "encoder: id=\(r.info.id)\n"
        rep += "frames: submitted \(r.submitted), encoded \(r.encoded), skipped \(r.skipped)" + (r.failed > 0 ? ", failed \(r.failed)" : "") + "\n"
        rep += "achieved \(f(r.fps)) fps over \(f(r.wall, 2)) s\n"
        rep += "latency ms: p50 \(f(r.p50, 2)), p95 \(f(r.p95, 2)), max \(f(r.maxMs, 2))\n"
        rep += "size KB: mean \(f(r.meanKB)), max \(f(r.maxKB)) (\(r.maxBytes) B)\(overFlag(r.maxBytes)); \(f(r.mbps)) MB/s at the achieved rate\n"
        rep += "frames over 1,200,000 B: \(r.overCount) of \(r.encoded)" + (r.overCount > 0 ? "  OVER 1.2 MB" : "") + "\n"
        rep += "cores: bench \(f(r.selfCores, 2)), VTEncoderXPCService \(f(r.xpcCores, 2))\n"
        rep += "verdict: " + (r.keepsUp ? "keeps up at 120/s" : "falls behind") + "\n\n"
    }
    rep += "== max frame per profile, over all pictures ==\n"
    for p in profiles {
        let mine = results.filter { $0.profile.name == p.name }
        let m = mine.map(\.maxBytes).max() ?? 0
        let where_ = mine.first { $0.maxBytes == m }?.picture ?? "?"
        rep += "\(p.name): max \(m) B (\(f(Double(m) / 1e6, 3)) MB, \(where_) picture)\(overFlag(m))\n"
    }
    print(rep)
    try? rep.write(toFile: out + "/report.txt", atomically: true, encoding: .utf8)
    exit(0)
}

if let secs = sustainedSeconds {
    runSustained(seconds: secs, out: outDir, busyBGRA: sourceFrames, detailedBGRA: detailedFrames, encoders: encoderList)
}

// MARK: - Step 3: encode (synchronously) and write files

struct ProfileResult {
    let profile: Profile
    let info: EncoderInfo
    var sizes: [Int] = []
    var millis: [Double] = []
    var detailedSizes: [Int] = []      // the "detailed" picture; sizes only, no files written
    var detailedMillis: [Double] = []
    var files: [String] = []
    var firstSample: CMSampleBuffer?
}

try? FileManager.default.createDirectory(atPath: framesPath, withIntermediateDirectories: true)
try? FileManager.default.createDirectory(atPath: outDir, withIntermediateDirectories: true)

func nowMs() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1e6 }

var results: [ProfileResult] = []
for s in sessions {
    var r = ProfileResult(profile: s.profile, info: s.info)
    for (picture, frames) in [("busy", sourceFrames), ("detailed", detailedFrames)] {
    let isBusy = picture == "busy"
    for i in 0..<frameCount {
        var sample: CMSampleBuffer?
        let t0 = nowMs()
        let st = VTCompressionSessionEncodeFrame(
            s.session, imageBuffer: frames[i],
            presentationTimeStamp: CMTime(value: CMTimeValue(i + (isBusy ? 0 : frameCount)), timescale: 120),
            duration: CMTime(value: 1, timescale: 120), frameProperties: nil, infoFlagsOut: nil,
            outputHandler: { status, _, sb in if status == noErr { sample = sb } })
        guard st == noErr else { die("\(s.profile.name) frame \(i): encode failed \(st). If this is a pixel-format error the software encoder does not take BGRA directly and a conversion step is needed.") }
        _ = VTCompressionSessionCompleteFrames(s.session, untilPresentationTimeStamp: .invalid)
        let dt = nowMs() - t0
        guard let sample, let block = CMSampleBufferGetDataBuffer(sample) else { die("\(s.profile.name) frame \(i): no output sample") }
        let len = CMBlockBufferGetDataLength(block)
        var bytes = Data(count: len)
        let cs = bytes.withUnsafeMutableBytes { CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: len, destination: $0.baseAddress!) }
        guard cs == kCMBlockBufferNoErr else { die("\(s.profile.name) frame \(i): cannot read data buffer \(cs)") }
        if isBusy {
            let file = "\(s.profile.name)-\(i).prores"
            do { try bytes.write(to: URL(fileURLWithPath: framesPath).appendingPathComponent(file)) } catch { die("write \(file): \(error)") }
            r.sizes.append(len); r.millis.append(dt); r.files.append(file)
        } else {
            r.detailedSizes.append(len); r.detailedMillis.append(dt)
        }
        if i == 0 {
            if isBusy { r.firstSample = sample }
            requireNoMediaEngine("\(s.profile.name) after \(picture) frame 0")
        }
    }
    }
    requireNoMediaEngine("\(s.profile.name) after all frames")
    VTCompressionSessionInvalidate(s.session)
    results.append(r)
}

struct FrameSet: Codable {   // must match Shared/LinkTest.swift FrameSet
    struct Profile: Codable { let name: String; let codec: String; let width: Int; let height: Int; let files: [String] }
    let profiles: [Profile]
}
let fs = FrameSet(profiles: results.map { .init(name: $0.profile.name, codec: $0.profile.fourCC, width: pxW, height: pxH, files: $0.files) })
do {
    try JSONEncoder().encode(fs).write(to: URL(fileURLWithPath: framesPath).appendingPathComponent("frames.json"))
} catch { die("frames.json: \(error)") }

// MARK: - Step 4: quality crops (software decode only)

// 1:1 pixel crops, 700x450. Derived from the layout constants above.
let cropSize = CGSize(width: 700, height: 450)
let crops: [(String, CGRect)] = [
    ("text", CGRect(x: (docX - 4) * scale, y: 104 * scale, width: cropSize.width, height: cropSize.height)),
    ("code", CGRect(x: (codeRect.minX - 4) * scale, y: (codeRect.minY - 4) * scale, width: cropSize.width, height: cropSize.height)),
    ("photo", CGRect(x: (photoRect.minX + 40) * scale, y: (photoRect.minY - 20) * scale, width: cropSize.width, height: cropSize.height)),
]

func writePNGs(_ pb: CVPixelBuffer, label: String) {
    CVPixelBufferLockBaseAddress(pb, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
    guard CVPixelBufferGetPixelFormatType(pb) == kCVPixelFormatType_32BGRA,
          let ctx = CGContext(data: CVPixelBufferGetBaseAddress(pb), width: CVPixelBufferGetWidth(pb), height: CVPixelBufferGetHeight(pb),
                              bitsPerComponent: 8, bytesPerRow: CVPixelBufferGetBytesPerRow(pb), space: srgb, bitmapInfo: bitmapInfo),
          let full = ctx.makeImage() else { print("crop \(label): buffer is not BGRA, skipped"); return }
    for (name, rect) in crops {
        guard let img = full.cropping(to: rect) else { continue }   // CGImage crop: top-left origin
        let url = URL(fileURLWithPath: outDir).appendingPathComponent("crop-\(name)-\(label).png")
        guard let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else { continue }
        CGImageDestinationAddImage(dest, img, nil)
        CGImageDestinationFinalize(dest)
    }
}

var imageNotes: [String] = []
writePNGs(sourceFrames[0], label: "source")
for r in results {
    guard let sample = r.firstSample, let fd = CMSampleBufferGetFormatDescription(sample) else { continue }
    let spec: [CFString: Any] = [kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder: false]
    var ds: VTDecompressionSession?
    let st = VTDecompressionSessionCreate(allocator: nil, formatDescription: fd, decoderSpecification: spec as CFDictionary,
                                          imageBufferAttributes: [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA] as CFDictionary,
                                          outputCallback: nil, decompressionSessionOut: &ds)
    guard st == noErr, let ds else { imageNotes.append("\(r.profile.name): decoder session failed (\(st)); images skipped"); continue }
    // Software decode must be confirmed, not assumed: by the read-back when
    // the decoder implements it, else (like the software encoder) by no new
    // media-engine connection after creating the session and after decoding.
    let readBack = readBool(ds, kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder)
    let newBefore = mediaEngineClients().map { $0.filter { mediaEngineBaseline[$0.key] == nil }.map(\.value) }
    guard readBack == false || (readBack == nil && newBefore?.isEmpty == true) else {
        imageNotes.append("\(r.profile.name): could not confirm a software decoder; images skipped (no hardware decode used)")
        VTDecompressionSessionInvalidate(ds); continue
    }
    var decoded: CVImageBuffer?
    let dst = VTDecompressionSessionDecodeFrame(ds, sampleBuffer: sample, flags: [], infoFlagsOut: nil,
                                                outputHandler: { status, _, img, _, _ in if status == noErr { decoded = img } })
    VTDecompressionSessionWaitForAsynchronousFrames(ds)
    let newAfter = mediaEngineClients().map { $0.filter { mediaEngineBaseline[$0.key] == nil }.map(\.value) }
    VTDecompressionSessionInvalidate(ds)
    guard newAfter?.isEmpty == true else {
        imageNotes.append("\(r.profile.name): a media-engine connection appeared while decoding (\(newAfter?.joined(separator: "; ") ?? "IOKit query failed")); images skipped")
        continue
    }
    guard dst == noErr, let decoded else { imageNotes.append("\(r.profile.name): decode failed (\(dst)); images skipped"); continue }
    writePNGs(decoded, label: r.profile.name)
    imageNotes.append("\(r.profile.name): decoded with the software decoder (" + (readBack == false ? "hardware=false read back" : "read-back unsupported; no new media-engine connection") + ")")
}

// MARK: - Step 5: report

func fmt(_ v: Double, _ d: Int = 2) -> String { String(format: "%.\(d)f", v) }
var rep = "ProRes frame-size bench, \(pxW)x\(pxH), \(frameCount) frames, software encoder only\n"
rep += "Sizes use decimal units (1 KB = 1000 B, 1 MB = 1e6 B). Rates assume \(Int(fps)) frames/s.\n"
rep += "Ceiling: \(Int(usbCeilingMBps)) MB/s measured USB limit (0.35 MB and 1 MB frames arrived in ~5 ms at 120/s).\n\n"
for r in results {
    let kb = r.sizes.map { Double($0) / 1000 }
    let mean = kb.reduce(0, +) / Double(kb.count), mx = kb.max()!
    let meanMBps = mean * fps / 1000, maxMBps = mx * fps / 1000
    let t = r.millis
    rep += "== \(r.profile.name) (\(r.profile.fourCC)) ==\n"
    rep += "encoder: id=\(r.info.id) name=\(r.info.name) software: \(softwareProof[r.profile.name] ?? "?")\n"
    rep += "frame KB (busy): " + zip(r.sizes, kb).map { fmt($1, 1) + overFlag($0) }.joined(separator: ", ") + "\n"
    rep += "mean \(fmt(mean, 1)) KB, max \(fmt(mx, 1)) KB (\(r.sizes.max()!) B)\(overFlag(r.sizes.max()!))\n"
    rep += "at \(Int(fps))/s: mean \(fmt(meanMBps, 1)) MB/s = \(fmt(meanMBps * 8, 0)) Mbps; max \(fmt(maxMBps, 1)) MB/s = \(fmt(maxMBps * 8, 0)) Mbps\n"
    rep += "software encode time per frame: mean \(fmt(t.reduce(0, +) / Double(t.count), 1)) ms, max \(fmt(t.max()!, 1)) ms (CPU encoder; the hardware engine's time will differ)\n"
    rep += "120 fps of mean-size frames \(meanMBps < usbCeilingMBps ? "FITS" : "DOES NOT FIT") under \(Int(usbCeilingMBps)) MB/s"
    rep += "; worst-case frames \(maxMBps < usbCeilingMBps ? "fit" : "do not fit")\n"

    // The detailed picture: dense text + gradient + grid + small UI elements.
    let dkb = r.detailedSizes.map { Double($0) / 1000 }
    let dmean = dkb.reduce(0, +) / Double(dkb.count), dmx = dkb.max()!
    let dmeanMBps = dmean * fps / 1000, dmaxMBps = dmx * fps / 1000
    rep += "frame KB (detailed): " + zip(r.detailedSizes, dkb).map { fmt($1, 1) + overFlag($0) }.joined(separator: ", ") + "\n"
    rep += "detailed: mean \(fmt(dmean, 1)) KB, max \(fmt(dmx, 1)) KB (\(r.detailedSizes.max()!) B)\(overFlag(r.detailedSizes.max()!))\n"
    rep += "detailed at \(Int(fps))/s: mean \(fmt(dmeanMBps, 1)) MB/s; max \(fmt(dmaxMBps, 1)) MB/s; software encode mean \(fmt(r.detailedMillis.reduce(0, +) / Double(r.detailedMillis.count), 1)) ms\n"
    let overall = max(r.sizes.max()!, r.detailedSizes.max()!)
    rep += "max frame, busy + detailed: \(overall) B (\(fmt(Double(overall) / 1e6, 3)) MB)\(overFlag(overall))\n\n"
}
rep += "Quality crops (700x450 px, 1:1) in \(outDir): crop-{text,code,photo}-{source,proxy,lt,422}.png\n"
rep += imageNotes.map { "  " + $0 }.joined(separator: "\n") + "\n"
rep += "Frames for the link test: \(framesPath) (frames.json + *.prores)\n"
print(rep)
try? rep.write(toFile: outDir + "/report.txt", atomically: true, encoding: .utf8)
