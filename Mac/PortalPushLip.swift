// The look of a push through the input portal (PROTOCOL.md 6.8). As the
// pointer reaches an open edge of the virtual display, a small drop of glass
// shows out of that edge beside it: there is something beyond. Pushing
// against the edge fills the drop until it takes in the pointer; it settles
// back when the hand lets go, and when the pointer goes through, the edge
// draws it in and the glass drains after it. Coming back, the glass forms
// where the pointer lands and lets go of it.
//
// It is drawn on the virtual display itself, so the stream carries it to
// the receiver like everything else there: nothing to add to the protocol,
// and it works with every receiver that offers the portal. The glass is the
// system's (macOS 26); before that, a plain lip shows the push instead.

import AppKit
import QuartzCore

/// A spring with Apple's two knobs: `response` (seconds) and `damping`
/// (1 settles without overshoot, less overshoots).
struct LipSpring {
    var value = 0.0
    var velocity = 0.0
    var response: Double
    var damping: Double

    mutating func step(to target: Double, dt: Double) {
        let stiffness = pow(2 * .pi / response, 2)
        let friction = 4 * .pi * damping / response
        let steps = 4
        let h = dt / Double(steps)
        for _ in 0..<steps {
            velocity += (-stiffness * (value - target) - friction * velocity) * h
            value += velocity * h
        }
    }

    func settled(at target: Double) -> Bool {
        abs(value - target) < 0.002 && abs(velocity) < 0.01
    }

    /// Resting at `value`, with the same knobs.
    func resting(at value: Double) -> LipSpring {
        LipSpring(value: value, response: response, damping: damping)
    }
}

/// One way to draw the push: the glass drop, or the lip before macOS 26.
/// Main thread only.
protocol PortalLipLook: AnyObject {
    /// How far into the display the strip it draws in reaches, in points.
    var thickness: CGFloat { get }
    var view: NSView { get }
    /// The strip now runs along `edge` and is `size` big.
    func place(on edge: PortalWire.Edge, size: CGSize)
    func wentThrough(at now: TimeInterval)
    /// The pointer came back through the edge; its state follows.
    func cameBack(at now: TimeInterval)
    /// Draws one frame for `state` (nil: the pointer is not near an open
    /// edge). False once nothing moves any more.
    func step(_ state: PortalEdgeDetector.PushState?, now: TimeInterval, dt: Double,
              reduceMotion: Bool) -> Bool
}

/// Where the drop is drawn: a strip of window on the virtual display. A
/// protocol so the lip's comings and goings are unit tested without one.
/// Main thread only.
protocol PortalLipSurface: AnyObject {
    func show(_ view: NSView, frame: NSRect)
    func hide()
    /// Gone for good: the session ended.
    func close()
}

final class PortalPushLip {
    // The tap thread posts here; the main thread draws.
    private let lock = NSLock()
    private var latest: (state: PortalEdgeDetector.PushState, display: CGDirectDisplayID)?
    private var posts = 0
    private var running = false
    private var closed = false

    // Main thread only.
    private let makeLook: () -> PortalLipLook
    private var made: PortalLipLook?
    private let surface: PortalLipSurface
    private let screenFrame: (CGDirectDisplayID) -> NSRect?
    private var screens: NSObjectProtocol?
    private var timer: Timer?
    private var lastStep: TimeInterval = 0
    private var placed: (edge: PortalWire.Edge, display: CGDirectDisplayID)?

    /// The look and the surface are made on first use, on the main thread.
    init(look: @escaping () -> PortalLipLook = PortalPushLip.systemLook,
         surface: PortalLipSurface = PortalLipPanel(),
         screenFrame: @escaping (CGDirectDisplayID) -> NSRect? = PortalPushLip.frame(of:)) {
        makeLook = look
        self.surface = surface
        self.screenFrame = screenFrame
    }

    static func systemLook() -> PortalLipLook {
        if #available(macOS 26, *) { return PortalGlassLook() }
        return PortalBellLook()
    }

    static func frame(of display: CGDirectDisplayID) -> NSRect? {
        NSScreen.screens.first(where: {
            ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID) == display
        })?.frame
    }

    private var look: PortalLipLook {
        if let made { return made }
        let look = makeLook()
        made = look
        return look
    }

    /// Drawing now (for tests).
    var isDrawing: Bool { timer != nil }

    /// The pointer near an open edge after a move, or nil once it is not.
    /// Called on the tap thread; returns at once.
    func post(_ state: PortalEdgeDetector.PushState?, display: CGDirectDisplayID) {
        lock.lock()
        guard !closed else { lock.unlock(); return }
        latest = state.map { ($0, display) }
        posts += 1
        // Also for a nil: a drop that has come to rest is still on screen.
        let start = !running
        running = true
        lock.unlock()
        if start { DispatchQueue.main.async { self.start() } }
    }

    /// The pointer went through. Called on the tap thread.
    func wentThrough() {
        lock.lock()
        guard !closed else { lock.unlock(); return }
        latest = nil
        posts += 1
        let start = !running
        running = true
        lock.unlock()
        DispatchQueue.main.async {
            if start { self.start() }
            if self.placed != nil { self.look.wentThrough(at: ProcessInfo.processInfo.systemUptime) }
        }
    }

    /// The pointer came back through the edge it is now near (posted just
    /// before). Called on the tap thread.
    func cameBack() {
        lock.lock()
        guard !closed else { lock.unlock(); return }
        posts += 1
        let start = !running
        running = true
        lock.unlock()
        DispatchQueue.main.async {
            if start { self.start() }
            self.look.cameBack(at: ProcessInfo.processInfo.systemUptime)
        }
    }

    /// The session ended: the drop goes at once, and nothing is drawn
    /// after. Any thread.
    func close() {
        lock.lock()
        closed = true
        latest = nil
        lock.unlock()
        // Holds the lip until it is done, so its views go on the main thread.
        DispatchQueue.main.async { [self] in
            timer?.invalidate()
            timer = nil
            if let screens { NotificationCenter.default.removeObserver(screens) }
            screens = nil
            placed = nil
            surface.close()
            made = nil
        }
    }

    // MARK: - Drawing

    private func start() {
        guard timer == nil else { return }
        lastStep = ProcessInfo.processInfo.systemUptime
        // A display resized or moved in place keeps its ID: put the strip
        // where the display is now, also while the drop rests.
        if screens == nil {
            screens = NotificationCenter.default.addObserver(
                forName: NSApplication.didChangeScreenParametersNotification, object: nil,
                queue: .main) { [weak self] _ in self?.screensChanged() }
        }
        // A timer rather than a display link: it runs the same on a
        // virtual display, and only while there is something to show.
        let timer = Timer(timeInterval: 1.0 / 120, repeats: true) { [weak self] timer in
            guard let self else { timer.invalidate(); return }
            self.step()
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private func screensChanged() {
        guard placed != nil else { return }
        placed = nil
        lock.lock()
        let start = !running && !closed
        if start { running = true; posts += 1 }
        lock.unlock()
        if start { self.start() }
    }

    private func step() {
        let now = ProcessInfo.processInfo.systemUptime
        let dt = min(now - lastStep, 1.0 / 30)
        lastStep = now
        lock.lock()
        let current = latest, seen = posts
        lock.unlock()

        if let current, placed?.edge != current.state.edge || placed?.display != current.display {
            place(on: current.state.edge, display: current.display)
        }
        guard placed != nil else { pause(hide: true, seen: seen); return }
        let moving = look.step(current?.state, now: now, dt: dt,
                               reduceMotion: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
        if !moving { pause(hide: current == nil, seen: seen) }
    }

    /// Nothing is moving: stop drawing (every frame drawn here is a frame
    /// the stream encodes), unless a post came in meanwhile. Gone from the
    /// edge, the strip goes too.
    private func pause(hide: Bool, seen: Int) {
        lock.lock()
        let posted = posts != seen
        if !posted { running = false }
        lock.unlock()
        guard !posted else { return }
        timer?.invalidate()
        timer = nil
        if hide {
            surface.hide()
            placed = nil
        }
    }

    /// A strip along the edge, on the virtual display, above everything
    /// there (menus and full-screen apps included) and never in the way of
    /// the pointer. Not placed while the display is gone.
    private func place(on edge: PortalWire.Edge, display: CGDirectDisplayID) {
        guard let f = screenFrame(display) else {
            surface.hide()
            placed = nil
            return
        }
        let strip = look.thickness
        let frame: NSRect
        switch edge {
        case .top: frame = NSRect(x: f.minX, y: f.maxY - strip, width: f.width, height: strip)
        case .bottom: frame = NSRect(x: f.minX, y: f.minY, width: f.width, height: strip)
        case .left: frame = NSRect(x: f.minX, y: f.minY, width: strip, height: f.height)
        case .right: frame = NSRect(x: f.maxX - strip, y: f.minY, width: strip, height: f.height)
        }
        look.place(on: edge, size: frame.size)
        surface.show(look.view, frame: frame)
        placed = (edge, display)
    }
}

/// The surface in the app: a click-through panel above everything on the
/// virtual display.
final class PortalLipPanel: PortalLipSurface {
    private var panel: NSPanel?

    func show(_ view: NSView, frame: NSRect) {
        let panel = self.panel ?? make(view)
        panel.setFrame(frame, display: false)
        panel.orderFrontRegardless()
    }

    func hide() {
        panel?.orderOut(nil)
    }

    func close() {
        panel?.orderOut(nil)
        panel?.contentView = nil
        panel = nil
    }

    private func make(_ view: NSView) -> NSPanel {
        let panel = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
                            backing: .buffered, defer: false)
        panel.level = .screenSaver
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        panel.ignoresMouseEvents = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.contentView = view
        self.panel = panel
        return panel
    }
}

// MARK: - The glass drop (macOS 26)

/// The drop in edge space: u along the edge in points (from its left or top
/// end), v into the display. Pure, so its shapes are unit tested.
struct PortalDrop: Equatable {
    /// A dome out of the edge: a circle centered `domeCenter` along the
    /// edge, `domeRadius` big, sunk `domeSunk` of its radius beyond it.
    var domeCenter: CGFloat = 0
    var domeRadius: CGFloat = 0
    var domeSunk: CGFloat = 0.55
    /// A circle under the pointer's tip while it pushes.
    var bead = CGPoint.zero
    var beadRadius: CGFloat = 0
    /// Glass closer together than this runs together.
    var spacing: CGFloat = 0
    var opacity: CGFloat = 1

    /// The dome with the pointer on the edge, and what a full push adds:
    /// near the edge it stays a nub, out of the way of the menu bar; the
    /// push is what fills it and reaches for the pointer.
    static let restRadius: CGFloat = 11
    static let pushRadius: CGFloat = 29
    static let beadRadius: CGFloat = 12

    var isEmpty: Bool { domeRadius < 0.5 && beadRadius < 0.5 }

    private static func smoothstep(_ a: CGFloat, _ b: CGFloat, _ x: CGFloat) -> CGFloat {
        let t = min(max((x - a) / (b - a), 0), 1)
        return t * t * (3 - 2 * t)
    }

    /// The pointer near the edge: how near and how far its push has come
    /// (0...1, a little more while a spring overshoots), where along the
    /// edge the dome is, and the pointer's tip in edge space.
    static func near(_ nearness: Double, push: Double, domeAt center: CGFloat, tip: CGPoint?,
                     on edge: PortalWire.Edge) -> PortalDrop {
        let n = CGFloat(min(max(nearness, 0), 1.15)), p = CGFloat(min(max(push, 0), 1.1))
        // Near grows it evenly to a nub; the push is steep, so a throw
        // that overshoots for a moment hardly fills it.
        let rest = n, pushed = p * p
        var drop = PortalDrop(domeCenter: center, domeRadius: restRadius * rest + pushRadius * pushed,
                              domeSunk: 0.55 - 0.2 * min(pushed, 1))
        let r = beadRadius * pushed
        if let tip, r > 0.5 {
            let offset = beadOffset(on: edge)
            drop.bead = CGPoint(x: tip.x + offset.dx, y: tip.y + offset.dy)
            drop.beadRadius = r
        }
        drop.spacing = 12 + 14 * min(pushed, 1)
        return drop
    }

    /// Coming back, `t` seconds after: as much push as the drop shows while
    /// it forms where the pointer lands and then lets it go.
    static func arrival(at t: TimeInterval) -> Double {
        if t < 0 || t >= 0.35 { return 0 }
        if t < 0.08 { return 0.9 * (1 - pow(1 - t / 0.08, 3)) }
        return 0.9 * (1 - Double(smoothstep(0.08, 0.35, CGFloat(t))))
    }

    /// The pointer went through, `t` (0...1) of the way: the edge draws the
    /// bead in and the dome drains after it towards the same spot.
    static func drawnIn(from drop: PortalDrop, at t: Double, reduceMotion: Bool) -> PortalDrop {
        let t = CGFloat(min(max(t, 0), 1))
        var d = drop
        if reduceMotion {
            d.opacity = 1 - t
            return d
        }
        let sink = pow(min(t / 0.35, 1), 3), drain = smoothstep(0.08, 1, t)
        if drop.beadRadius > 0 {
            let r = drop.beadRadius * (1 - 0.4 * sink)
            d.bead.y = drop.bead.y + (-r - 3 - drop.bead.y) * sink
            d.beadRadius = r
            d.domeCenter = drop.domeCenter + (drop.bead.x - drop.domeCenter) * smoothstep(0, 0.5, t)
        }
        d.domeRadius = drop.domeRadius * (1 - drain)
        d.spacing = drop.spacing * (1 - drain)
        d.opacity = 1 - smoothstep(0.85, 1, t)
        return d
    }

    /// Where the bead sits from the pointer's tip: under the arrow, whose
    /// body hangs down and to the right of the tip.
    static func beadOffset(on edge: PortalWire.Edge) -> CGVector {
        switch edge {
        case .top: CGVector(dx: 2, dy: 3)
        case .bottom: CGVector(dx: 2, dy: -3)
        case .left: CGVector(dx: 3, dy: 2)
        case .right: CGVector(dx: 3, dy: -2)
        }
    }

    /// The dome, the bead and a strip just beyond the edge, in a strip of
    /// `size` along `edge`, in its own coordinates (y up). Empty where there
    /// is nothing. The strip barely shows: the glass runs the dome into it,
    /// so the dome flows out of the edge instead of sitting on it.
    func frames(on edge: PortalWire.Edge, in size: CGSize) -> (dome: CGRect, bead: CGRect, edge: CGRect) {
        let horizontal = edge == .top || edge == .bottom
        func rect(_ u: CGFloat, _ v: CGFloat, along: CGFloat, across: CGFloat) -> CGRect {
            let c: CGPoint
            switch edge {
            case .top: c = CGPoint(x: u, y: size.height - v)
            case .bottom: c = CGPoint(x: u, y: v)
            case .left: c = CGPoint(x: v, y: size.height - u)
            case .right: c = CGPoint(x: size.width - v, y: size.height - u)
            }
            let w = horizontal ? along : across, h = horizontal ? across : along
            return CGRect(x: c.x - w / 2, y: c.y - h / 2, width: w, height: h)
        }
        guard domeRadius >= 0.5 else {
            let bead = beadRadius < 0.5 ? CGRect.zero
                : rect(bead.x, bead.y, along: 2 * beadRadius, across: 2 * beadRadius)
            return (.zero, bead, .zero)
        }
        let dome = rect(domeCenter, -domeSunk * domeRadius, along: 2 * domeRadius, across: 2 * domeRadius)
        // Half a point inside: glass wholly off the display is left out of
        // the merge.
        let strip = rect(domeCenter, -4.5, along: 2.4 * domeRadius + 16, across: 10)
        let bead = beadRadius < 0.5 ? CGRect.zero
            : rect(bead.x, bead.y, along: 2 * beadRadius, across: 2 * beadRadius)
        return (dome, bead, strip)
    }
}

/// The drop in the system's glass: a dome out of the edge and, while the
/// hand pushes, a bead under the pointer, which the glass runs together.
@available(macOS 26, *)
final class PortalGlassLook: PortalLipLook {
    /// Room for the full dome and the glass around it.
    let thickness: CGFloat = 64
    let view: NSView
    static let drawInDuration: TimeInterval = 0.36

    private let container = NSGlassEffectContainerView()
    private let dome = NSGlassEffectView()
    private let bead = NSGlassEffectView()
    private let strip = NSGlassEffectView()
    private var edge = PortalWire.Edge.top
    private var size = CGSize.zero
    private var near = LipSpring(response: 0.13, damping: 0.62)
    private var push = LipSpring(response: 0.07, damping: 0.75)
    /// Where along the edge the dome is, in points.
    private var center = LipSpring(response: 0.08, damping: 0.9)
    private var centerSet = false
    private var tip: CGPoint?
    private var shown = PortalDrop()
    private var drawIn: (start: TimeInterval, from: PortalDrop)?
    private var arriving = false
    private var arrived: TimeInterval?

    init() {
        let content = NSView()
        for glass in [strip, dome, bead] {
            glass.style = .regular
            glass.isHidden = true
            content.addSubview(glass)
        }
        container.contentView = content
        view = container
    }

    func place(on edge: PortalWire.Edge, size: CGSize) {
        self.edge = edge
        self.size = size
        container.frame = CGRect(origin: .zero, size: size)
        centerSet = false
        tip = nil
    }

    func wentThrough(at now: TimeInterval) {
        arriving = false
        arrived = nil
        drawIn = shown.isEmpty ? nil : (now, shown)
    }

    func cameBack(at now: TimeInterval) {
        drawIn = nil
        arriving = true
    }

    func step(_ state: PortalEdgeDetector.PushState?, now: TimeInterval, dt: Double,
              reduceMotion: Bool) -> Bool {
        near.damping = reduceMotion ? 1 : 0.62
        push.damping = reduceMotion ? 1 : 0.75
        if let drawIn {
            let t = (now - drawIn.start) / Self.drawInDuration
            if t < 1 {
                show(.drawnIn(from: drawIn.from, at: t, reduceMotion: reduceMotion))
                return true
            }
            self.drawIn = nil
            near = near.resting(at: 0)
            push = push.resting(at: 0)
            tip = nil
        }

        var nearTarget = 0.0, pushTarget = 0.0, centerTarget = center.value, pushing = false
        if let state {
            let length = edge == .top || edge == .bottom ? size.width : size.height
            let tip = CGPoint(x: CGFloat(state.along) * length, y: CGFloat(state.distance))
            self.tip = tip
            if arriving {
                // Coming back: the glass forms where the pointer lands.
                near = near.resting(at: 0)
                push = push.resting(at: 0)
                centerSet = false
                arriving = false
                arrived = reduceMotion ? nil : now
            }
            if !centerSet {
                center = center.resting(at: Double(tip.x))
                centerSet = true
            }
            nearTarget = state.nearness
            pushTarget = state.progress(at: now)
            centerTarget = Double(tip.x)
            // Until the hand has let go, its progress can still drop
            // without a new event.
            pushing = state.pushing && now - state.last <= PortalEdgeDetector.letGo
        } else {
            // Gone before the drop formed: no arrival on the next visit.
            arriving = false
        }
        if let arrived {
            pushTarget = max(pushTarget, PortalDrop.arrival(at: now - arrived))
            if now - arrived < 0.35 { pushing = true } else { self.arrived = nil }
        }
        // Gone from the edge, the drop shrinks where the pointer was.
        near.step(to: nearTarget, dt: dt)
        push.step(to: pushTarget, dt: dt)
        center.step(to: centerTarget, dt: dt)
        let still = !pushing && near.settled(at: nearTarget) && push.settled(at: pushTarget)
            && abs(center.value - centerTarget) < 0.05 && abs(center.velocity) < 0.5
        if still {
            near = near.resting(at: nearTarget)
            push = push.resting(at: pushTarget)
            center = center.resting(at: centerTarget)
        }
        show(.near(near.value, push: push.value, domeAt: CGFloat(center.value), tip: tip, on: edge))
        return !still
    }

    private func show(_ drop: PortalDrop) {
        shown = drop
        let frames = drop.frames(on: edge, in: size)
        container.spacing = drop.spacing
        container.alphaValue = drop.opacity
        set(dome, to: frames.dome)
        set(bead, to: frames.bead)
        set(strip, to: frames.edge)
    }

    private func set(_ glass: NSGlassEffectView, to frame: CGRect) {
        glass.isHidden = frame.isEmpty
        guard !frame.isEmpty else { return }
        glass.frame = frame
        glass.cornerRadius = min(frame.width, frame.height) / 2
    }
}

// MARK: - The lip (before macOS 26)

/// The push as a plain lip: a bell along the edge, white with a hairline.
final class PortalBellLook: PortalLipLook {
    /// How far the lip reaches into the display at a full push, and how
    /// wide it is then, in points of the virtual display.
    static let depth: CGFloat = 12
    static let width: CGFloat = 150
    /// On the edge without pushing, as a share of a full push. Nearer
    /// grows towards it, the push from it.
    static let nearShare = 0.35
    static let popDuration: TimeInterval = 0.22
    /// How much of the lip a pop starts from and an arrival ends at.
    static let popShare = 0.6

    let thickness = PortalBellLook.depth * 4
    let view: NSView
    private let shape = CAShapeLayer()
    private var edge = PortalWire.Edge.top
    private var size = CGSize.zero
    // Quick enough to keep up with a push that takes 0.1 s.
    private var amount = LipSpring(response: 0.1, damping: 0.8)
    private var along = LipSpring(response: 0.08, damping: 1)
    private var alongSet = false
    private var pop: (start: TimeInterval, amount: Double, along: Double)?
    private var arrival: TimeInterval?

    /// How much of the lip to show: nearness first, then the push.
    static func target(for state: PortalEdgeDetector.PushState, at now: TimeInterval) -> Double {
        let push = state.progress(at: now)
        return push > 0 ? nearShare + (1 - nearShare) * push
                        : nearShare * state.nearness
    }

    init() {
        let view = NSView()
        view.wantsLayer = true
        // White with a hairline and a soft shadow: it reads on a dark
        // wallpaper and on a white window alike.
        shape.fillColor = NSColor(white: 1, alpha: 0.94).cgColor
        shape.strokeColor = NSColor(white: 0, alpha: 0.2).cgColor
        shape.lineWidth = 0.5
        shape.shadowColor = NSColor.black.cgColor
        shape.shadowRadius = 3
        shape.actions = ["path": NSNull(), "opacity": NSNull(), "shadowOpacity": NSNull()]
        view.layer?.addSublayer(shape)
        self.view = view
    }

    func place(on edge: PortalWire.Edge, size: CGSize) {
        self.edge = edge
        self.size = size
        shape.frame = CGRect(origin: .zero, size: size)
        // The shadow falls into the display, away from the edge.
        switch edge {
        case .top: shape.shadowOffset = CGSize(width: 0, height: -1)
        case .bottom: shape.shadowOffset = CGSize(width: 0, height: 1)
        case .left: shape.shadowOffset = CGSize(width: 1, height: 0)
        case .right: shape.shadowOffset = CGSize(width: -1, height: 0)
        }
        alongSet = false
    }

    func wentThrough(at now: TimeInterval) {
        arrival = nil
        pop = (now, max(amount.value, Self.popShare), along.value)
    }

    func cameBack(at now: TimeInterval) {
        pop = nil
        arrival = now
    }

    func step(_ state: PortalEdgeDetector.PushState?, now: TimeInterval, dt: Double,
              reduceMotion: Bool) -> Bool {
        amount.damping = reduceMotion ? 1 : 0.8

        if let pop {
            let t = min((now - pop.start) / Self.popDuration, 1)
            let eased = 1 - pow(1 - t, 3)
            let grow = reduceMotion ? 0 : eased
            draw(amount: pop.amount * (1 + 0.6 * grow), widthScale: 1 + 0.5 * grow,
                 along: pop.along, opacity: 1 - eased)
            guard t >= 1 else { return true }
            self.pop = nil
            amount = amount.resting(at: 0)
        }

        if let state, !alongSet {
            along = along.resting(at: state.along)
            alongSet = true
        }

        if let arrival {
            // The pop in reverse: wide and faint, drawing in to the lip,
            // which the spring then takes to how near the pointer is.
            let t = min((now - arrival) / Self.popDuration, 1)
            let eased = 1 - pow(1 - t, 3)
            let grow = reduceMotion ? 0 : 1 - eased
            draw(amount: Self.popShare * (1 + 0.6 * grow), widthScale: 1 + 0.5 * grow,
                 along: along.value, opacity: eased)
            guard t >= 1 else { return true }
            self.arrival = nil
            amount = amount.resting(at: Self.popShare)
        }

        var target = 0.0, alongTarget = along.value, pushing = false
        if let state {
            target = Self.target(for: state, at: now)
            alongTarget = state.along
            // Until the hand has let go, its progress can still drop
            // without a new event.
            pushing = state.pushing && now - state.last <= PortalEdgeDetector.letGo
        }
        amount.step(to: target, dt: dt)
        along.step(to: alongTarget, dt: dt)
        let still = !pushing && amount.settled(at: target)
            && abs(along.value - alongTarget) < 0.0005 && abs(along.velocity) < 0.01
        if still {
            amount = amount.resting(at: target)
            along = along.resting(at: alongTarget)
        }
        draw(amount: max(amount.value, 0), widthScale: 0.55 + 0.45 * min(max(amount.value, 0), 1.2),
             along: along.value, opacity: 1)
        return !still
    }

    /// The lip as a bell along the edge: `amount` of a full push deep,
    /// centered `along` the edge (0...1).
    private func draw(amount: Double, widthScale: Double, along: Double, opacity: Double) {
        let horizontal = edge == .top || edge == .bottom
        let length = horizontal ? size.width : size.height
        let depth = Self.depth * CGFloat(amount)
        let half = Self.width * CGFloat(widthScale) / 2
        let center = CGFloat(along) * length
        // Edge space: u along the edge (from its left or top end), v into
        // the display. Mapped onto the strip's own coordinates (y up).
        func point(_ u: CGFloat, _ v: CGFloat) -> CGPoint {
            switch edge {
            case .top: return CGPoint(x: u, y: size.height - v)
            case .bottom: return CGPoint(x: u, y: v)
            case .left: return CGPoint(x: v, y: size.height - u)
            case .right: return CGPoint(x: size.width - v, y: size.height - u)
            }
        }
        let path = CGMutablePath()
        if depth > 0.05 {
            path.move(to: point(center - half, -2))
            path.addCurve(to: point(center, depth), control1: point(center - half / 2, -2),
                          control2: point(center - half / 2, depth))
            path.addCurve(to: point(center + half, -2), control1: point(center + half / 2, depth),
                          control2: point(center + half / 2, -2))
            path.closeSubpath()
        }
        shape.path = path
        shape.opacity = Float(opacity)
        shape.shadowOpacity = Float(0.3 * min(amount, 1) * opacity)
    }
}
