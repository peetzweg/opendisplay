import AppKit
import QuartzCore
import CoreText

/// Pencil-to-glass latency probe canvas (see Shared/PencilProbe.swift). A
/// borderless white window over the virtual display that draws the injected
/// stroke and a barcode of the newest probe id it received, so the iPad can
/// read the id back out of the decoded video. Debug only: shown solely when
/// the app is launched with `-pencilProbe YES`.
@MainActor
enum PencilProbeCanvas {
    private static var window: NSWindow?
    private static var showGeneration = 0
    /// `-pencilProbeBackground text` (UserDefaults string): a static, busy,
    /// desktop-like background under the stroke, so a codec that re-sends the
    /// whole picture every frame (ProRes) isn't flattered by plain white.
    /// Absent or `white`: plain white.
    static var backgroundName: String {
        UserDefaults.standard.string(forKey: "pencilProbeBackground")?.lowercased() == "text" ? "text" : "white"
    }

    /// Read from the network/message queue to decide whether synthetic iPad
    /// strokes may be injected, so it can't live behind the main actor.
    private final class Flag: @unchecked Sendable {
        private let lock = NSLock()
        private var value = false
        var isSet: Bool { lock.lock(); defer { lock.unlock() }; return value }
        func set(_ v: Bool) { lock.lock(); value = v; lock.unlock() }
    }
    private static let showingFlag = Flag()
    nonisolated static var isShowing: Bool { showingFlag.isSet }

    static func show(on displayID: CGDirectDisplayID) {
        // Called again when the stream's dimensions change: reuse the window.
        showGeneration += 1
        let generation = showGeneration
        Task { @MainActor in
            // The screen may register a beat after the virtual display appears.
            for _ in 0..<10 {
                guard generation == showGeneration else { return }
                if let screen = NSScreen.screens.first(where: {
                    ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID) == displayID
                }) {
                    present(on: screen)
                    Log.info("pencil probe canvas shown on display \(displayID)")
                    return
                }
                try? await Task.sleep(for: .milliseconds(300))
            }
            Log.info("pencil probe canvas: screen for display \(displayID) never appeared")
        }
    }

    private static func present(on screen: NSScreen) {
        let w: NSWindow
        if let existing = window {
            w = existing
        } else {
            w = NSWindow(contentRect: screen.frame, styleMask: [.borderless],
                         backing: .buffered, defer: false)
            // Above the menu bar and every other window on the display, so the
            // injected clicks land here and nowhere else.
            w.level = .screenSaver
            w.backgroundColor = .white
            w.isOpaque = true
            w.hasShadow = false
            w.ignoresMouseEvents = false
            w.isReleasedWhenClosed = false
            w.contentView = ProbeView(frame: CGRect(origin: .zero, size: screen.frame.size),
                                      background: backgroundName)
            Log.info("pencil probe canvas: background \(backgroundName)")
            window = w
        }
        w.setFrame(screen.frame, display: true)
        w.orderFrontRegardless()
        // Handle every injected drag, not AppKit's merged ones. A merged
        // drag carries the newest position but not necessarily the newest
        // event's `eventSourceUserData`, so the barcode could show an older
        // sample than the tip the canvas drew. That hid Pencil prediction
        // (2026-12-02: the canvas saw ~480 drags per 5 s of ~960 sent). Only
        // the probe's own app is affected, and only while the canvas is up.
        if NSEvent.isMouseCoalescingEnabled {
            NSEvent.isMouseCoalescingEnabled = false
            Log.info("pencil probe canvas: mouse coalescing off")
        }
        showingFlag.set(true)
    }
}

private final class ProbeView: NSView {
    private let strokeLayer = CAShapeLayer()
    private let backgroundLayer = CALayer()
    private let background: String
    private var renderedBackgroundSize: CGSize = .zero
    private var blockLayers: [CALayer] = []
    private var shownID: UInt16 = PencilProbe.readyID
    private var path = CGMutablePath()
    private var pointCount = 0
    private static let maxPoints = 4000

    private var received = 0
    private var tagged = 0
    private var windowReceived = 0
    private var windowTagged = 0
    /// Start of the current log window; nil until the first event.
    private var lastLog: Date?
    private var loggedFirst = false

    init(frame: NSRect, background: String) {
        self.background = background
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = NSColor.white.cgColor
        backgroundLayer.actions = ["contents": NSNull(), "frame": NSNull(), "position": NSNull(), "bounds": NSNull()]
        backgroundLayer.contentsGravity = .resize
        layer?.addSublayer(backgroundLayer)   // under the stroke and the barcode
        strokeLayer.strokeColor = NSColor.black.cgColor
        strokeLayer.fillColor = nil
        strokeLayer.lineWidth = 3
        strokeLayer.lineCap = .round
        strokeLayer.lineJoin = .round
        layer?.addSublayer(strokeLayer)
        let colours = PencilProbe.blocks(for: PencilProbe.readyID)
        for i in 0..<PencilProbe.blockCount {
            let b = CALayer()
            b.backgroundColor = (colours[i] ? NSColor.white : NSColor.black).cgColor
            b.actions = ["backgroundColor": NSNull(), "frame": NSNull(), "position": NSNull(), "bounds": NSNull()]
            layer?.addSublayer(b)   // added after the stroke layer: on top of it
            blockLayers.append(b)
        }
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        strokeLayer.frame = bounds
        backgroundLayer.frame = bounds
        if background == "text", bounds.size != renderedBackgroundSize, bounds.width > 0, bounds.height > 0 {
            // Rendered once; again only when the size changes.
            renderedBackgroundSize = bounds.size
            backgroundLayer.contentsScale = window?.backingScaleFactor ?? 1
            backgroundLayer.contents = Self.renderTextBackground(size: bounds.size,
                                                                 scale: backgroundLayer.contentsScale)
        }
        // The barcode row is centred vertically, so y-up vs y-down is the same place.
        for (i, b) in blockLayers.enumerated() {
            let r = PencilProbe.blockRect(i)
            b.frame = CGRect(x: r.x * bounds.width, y: r.y * bounds.height,
                             width: r.width * bounds.width, height: r.height * bounds.height)
        }
        CATransaction.commit()
    }

    override func mouseDown(with event: NSEvent) { handle(event, reset: true) }
    override func mouseDragged(with event: NSEvent) { handle(event, reset: false) }
    override func mouseUp(with event: NSEvent) { handle(event, reset: false) }
    override func tabletPoint(with event: NSEvent) {}
    override func tabletProximity(with event: NSEvent) {}

    private func handle(_ event: NSEvent, reset: Bool) {
        let p = convert(event.locationInWindow, from: nil)
        let tag = event.cgEvent?.getIntegerValueField(.eventSourceUserData) ?? 0

        CATransaction.begin()
        CATransaction.setDisableActions(true)   // implicit 0.25 s animations would corrupt the measurement
        if reset {
            path = CGMutablePath()
            path.move(to: p)
            pointCount = 1
        } else {
            if pointCount >= Self.maxPoints {
                path = CGMutablePath()
                path.move(to: p)
                pointCount = 1
            } else {
                path.addLine(to: p)
                pointCount += 1
            }
        }
        strokeLayer.path = path
        if tag != 0 {
            let id = UInt16(truncatingIfNeeded: tag)
            if id != shownID {
                shownID = id
                let colours = PencilProbe.blocks(for: id)
                for i in 0..<blockLayers.count {
                    blockLayers[i].backgroundColor = (colours[i] ? NSColor.white : NSColor.black).cgColor
                }
            }
        }
        CATransaction.commit()

        PencilProbeMacTimeline.shared.noteAppReceived(tag: tag)

        received += 1
        windowReceived += 1
        if tag != 0 { tagged += 1; windowTagged += 1 }
        if !loggedFirst {
            loggedFirst = true
            Log.info("pencil probe canvas: first event, eventSourceUserData tag \(tag != 0 ? "arrived (\(tag))" : "did NOT arrive")")
        }
        let now = Date()
        let windowStart = lastLog ?? now
        lastLog = windowStart
        let elapsed = now.timeIntervalSince(windowStart)
        if elapsed >= 5 {
            Log.info("pencil probe canvas: events \(windowReceived) tagged \(windowTagged) in \(String(format: "%.1f", elapsed)) s (total \(received))")
            windowReceived = 0
            windowTagged = 0
            lastLog = now
        }
    }

    /// A static desktop-like picture: title bar, grey sidebar of list rows with
    /// small coloured squares, and dense paragraphs of black text at a few
    /// sizes. Deterministic; no noise. Drawn y-up (CoreGraphics default).
    private static func renderTextBackground(size: CGSize, scale: CGFloat) -> CGImage? {
        let w = Int(size.width * scale), h = Int(size.height * scale)
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue
                                    | CGBitmapInfo.byteOrder32Little.rawValue) else { return nil }
        ctx.scaleBy(x: scale, y: scale)
        ctx.setFillColor(NSColor.white.cgColor)
        ctx.fill(CGRect(origin: .zero, size: size))

        let titleHeight: CGFloat = 38
        let sidebarWidth = min(260, size.width * 0.2)
        // Title bar.
        ctx.setFillColor(NSColor(white: 0.9, alpha: 1).cgColor)
        ctx.fill(CGRect(x: 0, y: size.height - titleHeight, width: size.width, height: titleHeight))
        ctx.setFillColor(NSColor(white: 0.7, alpha: 1).cgColor)
        ctx.fill(CGRect(x: 0, y: size.height - titleHeight, width: size.width, height: 1))
        for (i, c) in [NSColor.systemRed, .systemYellow, .systemGreen].enumerated() {
            ctx.setFillColor(c.cgColor)
            ctx.fillEllipse(in: CGRect(x: 14 + CGFloat(i) * 22, y: size.height - titleHeight / 2 - 6, width: 12, height: 12))
        }
        // Sidebar.
        ctx.setFillColor(NSColor(white: 0.93, alpha: 1).cgColor)
        ctx.fill(CGRect(x: 0, y: 0, width: sidebarWidth, height: size.height - titleHeight))
        ctx.setFillColor(NSColor(white: 0.75, alpha: 1).cgColor)
        ctx.fill(CGRect(x: sidebarWidth, y: 0, width: 1, height: size.height - titleHeight))

        func draw(_ text: String, font: NSFont, color: NSColor = .black, in rect: CGRect) {
            let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
            let framesetter = CTFramesetterCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes))
            let path = CGPath(rect: rect, transform: nil)
            CTFrameDraw(CTFramesetterCreateFrame(framesetter, CFRangeMake(0, 0), path, nil), ctx)
        }
        let squares: [NSColor] = [.systemBlue, .systemOrange, .systemGreen, .systemPurple, .systemPink, .systemTeal]
        let rowHeight: CGFloat = 30
        var row = 0
        var y = size.height - titleHeight - 16 - rowHeight
        while y > 0 {
            ctx.setFillColor(squares[row % squares.count].cgColor)
            ctx.fill(CGRect(x: 16, y: y + 8, width: 14, height: 14))
            draw("Folder \(row + 1): notes, drafts and reports",
                 font: .systemFont(ofSize: 13), in: CGRect(x: 40, y: y + 2, width: sidebarWidth - 50, height: 20))
            y -= rowHeight
            row += 1
        }

        // Dense paragraphs in the main area, three type sizes in turn.
        let sentence = "The quick brown fox jumps over the lazy dog while the committee reviews quarterly figures, "
            + "schedules follow-up meetings, and files the minutes; latency, throughput and jitter were measured "
            + "across 1,024 samples (see appendix B, table 7). "
        let sizes: [CGFloat] = [11, 13, 16]
        let left = sidebarWidth + 24
        let columnWidth = size.width - left - 24
        var top = size.height - titleHeight - 20
        var block = 0
        while top > 40 {
            let fontSize = sizes[block % sizes.count]
            let heading = "Section \(block + 1)"
            draw(heading, font: .boldSystemFont(ofSize: fontSize + 5),
                 in: CGRect(x: left, y: top - fontSize - 10, width: columnWidth, height: fontSize + 10))
            top -= fontSize + 14
            let paragraphHeight = (fontSize + 4) * 5
            draw(String(repeating: sentence, count: 6), font: .systemFont(ofSize: fontSize),
                 in: CGRect(x: left, y: top - paragraphHeight, width: columnWidth, height: paragraphHeight))
            top -= paragraphHeight + 18
            block += 1
        }
        return ctx.makeImage()
    }
}
