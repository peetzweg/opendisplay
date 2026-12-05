// Input recorder: observing end of the touch/Pencil E2E test. Test tooling only.
// recorder --display <substr> --out <dir> [--duration <s>] [--manual] [--windowed]
import AppKit
import Foundation

func fail(_ msg: String, code: Int32) -> Never {
    FileHandle.standardError.write((msg + "\n").data(using: .utf8)!)
    exit(code)
}

struct Options {
    var display: String?
    var out: String = ""
    var duration: Double?
    var manual = false
    var windowed = false
}

func parseArgs() -> Options {
    var o = Options()
    var it = CommandLine.arguments.dropFirst().makeIterator()
    while let a = it.next() {
        switch a {
        case "--display": o.display = it.next()
        case "--out": o.out = it.next() ?? ""
        case "--duration": o.duration = it.next().flatMap(Double.init)
        case "--manual": o.manual = true
        case "--windowed": o.windowed = true
        default: fail("recorder: unknown argument \(a)", code: 64)
        }
    }
    if o.out.isEmpty { fail("recorder: --out <dir> required", code: 64) }
    if o.display == nil && !o.windowed { fail("recorder: --display <substring> required (or --windowed)", code: 64) }
    return o
}

let checklist = [
    "1 tap, double tap", "2 hold = right-click", "3 two-finger tap = right-click",
    "4 scroll, flick, coast", "5 pinch out/in", "6 rotate (two fingers)",
    "7 pencil hover, pressure, tilt, roll", "8 eraser toggle, erase, squeeze back",
    "9 palm rest while drawing", "10 one-finger-drag setting off",
]

func typeName(_ t: NSEvent.EventType) -> String {
    switch t {
    case .leftMouseDown: return "leftMouseDown"
    case .leftMouseUp: return "leftMouseUp"
    case .rightMouseDown: return "rightMouseDown"
    case .rightMouseUp: return "rightMouseUp"
    case .mouseMoved: return "mouseMoved"
    case .leftMouseDragged: return "leftMouseDragged"
    case .rightMouseDragged: return "rightMouseDragged"
    case .otherMouseDown: return "otherMouseDown"
    case .otherMouseUp: return "otherMouseUp"
    case .otherMouseDragged: return "otherMouseDragged"
    case .scrollWheel: return "scrollWheel"
    case .tabletPoint: return "tabletPoint"
    case .tabletProximity: return "tabletProximity"
    case .magnify: return "magnify"
    case .rotate: return "rotate"
    case .swipe: return "swipe"
    case .smartMagnify: return "smartMagnify"
    case .pressure: return "pressure"
    case .gesture: return "gesture"
    case .beginGesture: return "beginGesture"
    case .endGesture: return "endGesture"
    case .directTouch: return "directTouch"
    case .mouseEntered: return "mouseEntered"
    case .mouseExited: return "mouseExited"
    default: return "type\(t.rawValue)"
    }
}

struct Segment { var a: NSPoint; var b: NSPoint; var width: CGFloat; var erase: Bool }

final class CanvasView: NSView {
    var segments: [Segment] = []
    var rings: [NSPoint] = []
    var hud: [String] = []
    var ticked = Set<Int>()
    var manual = false
    override var acceptsFirstResponder: Bool { true }
    override var isOpaque: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.white.setFill(); bounds.fill()
        for s in segments {
            (s.erase ? NSColor.white : NSColor.black).setStroke()
            let p = NSBezierPath(); p.move(to: s.a); p.line(to: s.b)
            p.lineWidth = s.width; p.lineCapStyle = .round; p.stroke()
        }
        NSColor.red.setStroke()
        for c in rings {
            let p = NSBezierPath(ovalIn: NSRect(x: c.x - 12, y: c.y - 12, width: 24, height: 24))
            p.lineWidth = 2; p.stroke()
        }
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.monospacedSystemFont(ofSize: 13, weight: .regular),
            .foregroundColor: NSColor.black]
        var y = bounds.height - 20
        for line in hud {
            (line as NSString).draw(at: NSPoint(x: 10, y: y), withAttributes: attrs); y -= 17
        }
        if manual {
            y -= 10
            for (i, item) in checklist.enumerated() {
                let mark = ticked.contains(i) ? "[x] " : "[ ] "
                (mark + item as NSString).draw(at: NSPoint(x: 10, y: y), withAttributes: attrs); y -= 17
            }
        }
    }
}

final class KeyableWindow: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
}

final class Recorder: NSObject, NSApplicationDelegate {
    let opts: Options
    var window: NSWindow!
    var view: CanvasView!
    var trace: FileHandle!
    var monitor: Any?
    var sigSources: [DispatchSourceSignal] = []
    var readyWritten = false
    var finished = false
    var eraser = false
    var last: NSPoint?
    var counts = (click: 0, scroll: 0, magnify: 0, rotate: 0)
    var lastType = "-", lastPressure = 0.0, lastTilt = (0.0, 0.0), lastRot = 0.0

    init(_ o: Options) { opts = o }

    func applicationDidFinishLaunching(_ n: Notification) {
        try? FileManager.default.createDirectory(atPath: opts.out, withIntermediateDirectories: true)
        let tracePath = opts.out + "/trace.jsonl"
        FileManager.default.createFile(atPath: tracePath, contents: nil)
        trace = FileHandle(forWritingAtPath: tracePath)
        for s in [SIGINT, SIGTERM] {
            signal(s, SIG_IGN)
            let src = DispatchSource.makeSignalSource(signal: s, queue: .main)
            src.setEventHandler { [weak self] in self?.finish() }
            src.resume(); sigSources.append(src)
        }
        if opts.windowed { openWindow(on: NSScreen.main ?? NSScreen.screens[0]); return }
        let deadline = Date().addingTimeInterval(30)
        func poll() -> Bool {
            if let s = NSScreen.screens.first(where: { $0.localizedName.range(of: opts.display!, options: .caseInsensitive) != nil }) {
                openWindow(on: s); return true
            }
            return false
        }
        if poll() { return }
        Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] t in
            guard let self = self else { t.invalidate(); return }
            if self.window != nil { t.invalidate(); return }
            if poll() { t.invalidate() }
            else if Date() > deadline {
                fail("recorder: display matching '\(self.opts.display!)' not found within 30 s. Screens: "
                     + NSScreen.screens.map { $0.localizedName }.joined(separator: ", "), code: 2)
            }
        }
    }

    func openWindow(on screen: NSScreen) {
        let style: NSWindow.StyleMask = opts.windowed ? [.titled, .closable] : [.borderless]
        window = KeyableWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400),
                               styleMask: style, backing: .buffered, defer: false)
        if opts.windowed {
            window.title = "recorder"
            let f = screen.visibleFrame
            window.setFrame(NSRect(x: f.midX - 300, y: f.midY - 200, width: 600, height: 400), display: true)
        } else {
            window.level = .statusBar
            window.setFrame(screen.frame, display: true)
            window.hasShadow = false
        }
        window.isReleasedWhenClosed = false
        window.acceptsMouseMovedEvents = true
        window.backgroundColor = .white
        window.appearance = NSAppearance(named: .aqua)
        view = CanvasView(frame: window.contentView!.bounds)
        view.autoresizingMask = [.width, .height]
        view.manual = opts.manual
        window.contentView = view
        window.makeFirstResponder(view)
        updateHUD()
        NotificationCenter.default.addObserver(forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main) { [weak self] _ in
            self?.markReady()
        }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .any) { [weak self] e in
            self?.handle(e); return e
        }
        NSApp.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
        if window.isKeyWindow { markReady() }
        // Fallback so the driver never hangs on a window that refuses key status.
        DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in
            guard let self = self, !self.readyWritten else { return }
            FileHandle.standardError.write("recorder: warning, window not key after 5 s; writing ready anyway\n".data(using: .utf8)!)
            self.markReady()
        }
        if let d = opts.duration {
            DispatchQueue.main.asyncAfter(deadline: .now() + d) { [weak self] in self?.finish() }
        }
    }

    func markReady() {
        if readyWritten { return }
        readyWritten = true
        FileManager.default.createFile(atPath: opts.out + "/ready", contents: Data())
    }

    func updateHUD() {
        view.hud = [
            "last: \(lastType)  tool: \(eraser ? "eraser" : "pen")",
            String(format: "pressure %.3f  tilt %.3f,%.3f  rotation %.1f", lastPressure, lastTilt.0, lastTilt.1, lastRot),
            "clicks \(counts.click)  scrolls \(counts.scroll)  magnify \(counts.magnify)  rotate \(counts.rotate)",
        ]
        view.needsDisplay = true
    }

    func norm(_ e: NSEvent) -> NSPoint? {
        guard let v = view else { return nil }
        let p = e.window === window ? v.convert(e.locationInWindow, from: nil) : e.locationInWindow
        let w = max(v.bounds.width, 1), h = max(v.bounds.height, 1)
        return NSPoint(x: Double(p.x / w), y: Double(1 - p.y / h))
    }

    func viewPoint(_ e: NSEvent) -> NSPoint {
        e.window === window ? view.convert(e.locationInWindow, from: nil) : e.locationInWindow
    }

    func handle(_ e: NSEvent) {
        let t = e.type
        switch t {
        case .keyDown:
            if e.keyCode == 53 { finish() }
            return
        case .keyUp, .flagsChanged, .appKitDefined, .systemDefined, .applicationDefined, .periodic, .cursorUpdate:
            return
        default: break
        }
        var d: [String: Any] = ["wall": Date().timeIntervalSince1970, "type": typeName(t)]
        let mouseTypes: Set<NSEvent.EventType> = [.leftMouseDown, .leftMouseUp, .leftMouseDragged, .rightMouseDown,
            .rightMouseUp, .rightMouseDragged, .otherMouseDown, .otherMouseUp, .otherMouseDragged, .mouseMoved]
        let isDown: Bool = [.leftMouseDown, .rightMouseDown, .otherMouseDown].contains(t)
        let isUp: Bool = [.leftMouseUp, .rightMouseUp, .otherMouseUp].contains(t)
        let isDrag: Bool = [.leftMouseDragged, .rightMouseDragged, .otherMouseDragged].contains(t)

        func putDevice() {
            switch e.pointingDeviceType {
            case .pen: d["device"] = "pen"
            case .eraser: d["device"] = "eraser"
            case .cursor: d["device"] = "cursor"
            default: d["device"] = "unknown"
            }
            d["entering"] = e.isEnteringProximity
            if e.isEnteringProximity { eraser = (e.pointingDeviceType == .eraser) } else { eraser = false }
        }
        var tablet = false

        if mouseTypes.contains(t) {
            let sub = e.subtype
            d["subtype"] = sub == .tabletPoint ? "tabletPoint" : (sub == .tabletProximity ? "tabletProximity" : "mouse")
            d["button"] = e.buttonNumber
            if isDown || isUp { d["clickCount"] = e.clickCount }
            d["pressure"] = Double(e.pressure)
            lastPressure = Double(e.pressure)
            if let n = norm(e) { d["nx"] = n.x; d["ny"] = n.y }
            if sub == .tabletPoint {
                tablet = true
                d["tiltX"] = Double(e.tilt.x); d["tiltY"] = Double(e.tilt.y)
                d["rotation"] = Double(e.rotation)
                lastTilt = (Double(e.tilt.x), Double(e.tilt.y)); lastRot = Double(e.rotation)
            } else if sub == .tabletProximity {
                putDevice()
            }
        } else {
            switch t {
            case .tabletPoint:
                tablet = true
                d["pressure"] = Double(e.pressure); lastPressure = Double(e.pressure)
                d["tiltX"] = Double(e.tilt.x); d["tiltY"] = Double(e.tilt.y)
                d["rotation"] = Double(e.rotation)
                d["button"] = e.buttonNumber
                lastTilt = (Double(e.tilt.x), Double(e.tilt.y)); lastRot = Double(e.rotation)
                if let n = norm(e) { d["nx"] = n.x; d["ny"] = n.y }
            case .tabletProximity:
                putDevice()
            case .pressure:
                d["pressure"] = Double(e.pressure); lastPressure = Double(e.pressure)
            case .scrollWheel:
                counts.scroll += 1
                d["dx"] = Double(e.scrollingDeltaX); d["dy"] = Double(e.scrollingDeltaY)
                d["precise"] = e.hasPreciseScrollingDeltas
                d["phase"] = Int(e.phase.rawValue); d["momentumPhase"] = Int(e.momentumPhase.rawValue)
                if let n = norm(e) { d["nx"] = n.x; d["ny"] = n.y }
            case .magnify:
                counts.magnify += 1
                d["magnification"] = Double(e.magnification); d["phase"] = Int(e.phase.rawValue)
                if let n = norm(e) { d["nx"] = n.x; d["ny"] = n.y }
            case .rotate:
                counts.rotate += 1
                d["gestureRotation"] = Double(e.rotation); d["phase"] = Int(e.phase.rawValue)
                if let n = norm(e) { d["nx"] = n.x; d["ny"] = n.y }
            case .swipe, .smartMagnify:
                if let n = norm(e) { d["nx"] = n.x; d["ny"] = n.y }
            default: break
            }
        }
        writeLine(d)

        lastType = typeName(t)
        if isDown { counts.click += 1 }
        draw(e, t: t, isDown: isDown, isDrag: isDrag, isUp: isUp, tablet: tablet)
        tick(e, t: t, isDown: isDown)
        updateHUD()
    }

    func draw(_ e: NSEvent, t: NSEvent.EventType, isDown: Bool, isDrag: Bool, isUp: Bool, tablet: Bool) {
        let p = viewPoint(e)
        if t == .rightMouseDown { view.rings.append(p) }
        if t == .leftMouseDown || t == .otherMouseDown { last = p }
        if isDrag || (t == .tabletPoint && last != nil) {
            guard t == .leftMouseDragged || t == .tabletPoint, let a = last else { return }
            let w: CGFloat = eraser ? 20 : (tablet ? 1 + 12 * CGFloat(e.pressure) : 2)
            view.segments.append(Segment(a: a, b: p, width: w, erase: eraser))
            last = p
        }
        if isUp { last = nil }
    }

    func tick(_ e: NSEvent, t: NSEvent.EventType, isDown: Bool) {
        var items: [Int] = []
        if isDown && t == .leftMouseDown && e.clickCount >= 2 { items.append(0) }
        if t == .rightMouseDown { items += [1, 2] }
        if t == .scrollWheel && e.momentumPhase != [] { items.append(3) }
        if t == .magnify { items.append(4) }
        if t == .rotate { items.append(5) }
        if t == .tabletPoint || (t == .leftMouseDragged && e.subtype == .tabletPoint), e.pressure > 0.8 { items.append(6) }
        if eraser { items.append(7) }
        view.ticked.formUnion(items)
    }

    func writeLine(_ d: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: d, options: [.sortedKeys]) else { return }
        trace.write(data); trace.write(Data([0x0a]))
    }

    func finish() {
        if finished { return }
        finished = true
        if let m = monitor { NSEvent.removeMonitor(m) }
        if let v = view {
            v.frame = v.bounds
            if let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) {
                v.cacheDisplay(in: v.bounds, to: rep)
                if let png = rep.representation(using: .png, properties: [:]) {
                    try? png.write(to: URL(fileURLWithPath: opts.out + "/canvas.png"))
                }
            }
        }
        try? trace?.synchronize()
        try? trace?.close()
        exit(0)
    }
}

@main
struct Main {
    static func main() {
        let o = parseArgs()
        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        let r = Recorder(o)
        app.delegate = r
        withExtendedLifetime(r) { app.run() }
    }
}
